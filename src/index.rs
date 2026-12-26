//! Поиск по содержимому: текст исходников/заметок и постранично — PDF.
//! Индекс живёт в памяти и строится в фоне после сканирования проектов.

use crate::preview::PdfEngine;
use crate::project::Project;
use crate::search::Key;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::SystemTime;

/// По этим двум числам видно, менялся ли файл
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stamp {
    pub at: Option<SystemTime>,
    pub size: u64,
}

/// Документ индекса: файл целиком или одна страница PDF
pub struct Doc {
    pub path: PathBuf,
    /// Название проекта — для подписи в результатах
    pub project: String,
    /// Номер страницы PDF (с нуля); None — текстовый файл
    pub page: Option<usize>,
    pub at: Option<SystemTime>,
    pub text: String,
    /// имя файла для поиска
    pub key: Key,
    lower: String,
}

impl Doc {
    pub fn new(path: PathBuf, project: String, page: Option<usize>, text: String) -> Self {
        let lower = text.to_lowercase();
        let key = Key::new(&path.file_name().unwrap_or_default().to_string_lossy());
        Self { path, project, page, at: None, text, key, lower }
    }
    pub fn size(&self) -> usize {
        self.text.len() + self.lower.len()
    }
}

/// Ограничение памяти под индекс: текст и его копия в нижнем регистре
const MAX_MEM: usize = 300 * 1024 * 1024;

enum Msg {
    /// прочитанные файлы: отметки всех просмотренных и документы тех, где есть текст
    Read(Vec<(PathBuf, Stamp)>, Vec<Doc>),
    /// обошли всё: остальные файлы удалены или переименованы
    Alive(HashSet<PathBuf>),
}

/// Индекс содержимого. После каждого сканирования перечитываются только новые и изменённые файлы.
#[derive(Default)]
pub struct Index {
    pub docs: Vec<Doc>,
    /// растёт при каждом изменении — по нему видно, что результаты поиска устарели
    pub gen: u64,
    known: HashMap<PathBuf, Stamp>,
    mem: usize,
    rx: Option<Receiver<Msg>>,
    /// PDF, текст которых ещё извлекается: файл → (проект, отметка)
    pdf_wait: HashMap<PathBuf, (String, Stamp)>,
    pdf_known: HashMap<PathBuf, Stamp>,
}

impl Index {
    /// Сверить индекс с диском (в фоне); `wake` будит окно, когда есть что забрать
    pub fn refresh(&mut self, projects: &[Project], pdf: Option<&PdfEngine>, wake: impl Fn() + Send + 'static) {
        // PDF — в поток PDFium (он же рисует просмотр, но просмотр у него в приоритете)
        if let Some(pdf) = pdf {
            let mut alive = HashSet::new();
            for p in projects {
                for f in p.files.iter().filter(|f| f.kind == "PDF") {
                    let stamp = Stamp { at: f.at, size: f.size };
                    if alive.insert(f.path.clone()) && self.pdf_known.get(&f.path) != Some(&stamp) && !crate::safe::is_online_only(&f.path) {
                        self.pdf_known.insert(f.path.clone(), stamp);
                        self.pdf_wait.insert(f.path.clone(), (p.title(), stamp));
                        pdf.extract(f.path.clone());
                    }
                }
            }
            self.pdf_known.retain(|p, _| alive.contains(p));
            self.pdf_wait.retain(|p, _| alive.contains(p));
            self.forget(|d| d.page.is_some() && !alive.contains(&d.path));
        }
        // текст, исходники, Word и таблицы — отдельным потоком, пачками
        // папка с проектами внутри отвечает только за свои файлы: остальное прочитают сами проекты
        let roots: Vec<(PathBuf, String, bool)> = projects.iter().map(|p| (p.path.clone(), p.title(), !p.holds_projects)).collect();
        let known = self.known.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || read_changed(roots, known, tx, wake));
        self.rx = Some(rx); // прежний поток, если он ещё работал, остановится на следующей отправке
    }

    /// Забрать прочитанное. true — работа ещё идёт
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let mut got = Vec::new();
        let mut end = false;
        loop {
            match rx.try_recv() {
                Ok(m) => got.push(m),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    end = true;
                    break;
                }
            }
        }
        if end {
            self.rx = None;
        }
        for m in got {
            match m {
                Msg::Read(stamps, docs) => {
                    let fresh: HashSet<PathBuf> = stamps.iter().map(|s| s.0.clone()).collect();
                    self.forget(|d| d.page.is_none() && fresh.contains(&d.path));
                    self.known.extend(stamps);
                    self.add(docs);
                }
                Msg::Alive(alive) => {
                    self.known.retain(|p, _| alive.contains(p));
                    self.forget(|d| d.page.is_none() && !alive.contains(&d.path));
                }
            }
        }
        self.rx.is_some()
    }

    /// Пришёл текст страниц PDF
    pub fn pdf_text(&mut self, path: PathBuf, pages: Vec<String>) {
        let Some((project, stamp)) = self.pdf_wait.remove(&path) else { return };
        self.forget(|d| d.page.is_some() && d.path == path);
        let docs = pages
            .into_iter()
            .enumerate()
            .filter(|(_, t)| !t.trim().is_empty())
            .map(|(i, t)| Doc { at: stamp.at, ..Doc::new(path.clone(), project.clone(), Some(i), t) })
            .collect();
        self.add(docs);
    }

    /// Сколько ещё читать: (идёт ли чтение текста, сколько PDF в очереди)
    pub fn left(&self) -> (bool, usize) {
        (self.rx.is_some(), self.pdf_wait.len())
    }

    fn add(&mut self, docs: Vec<Doc>) {
        for d in docs {
            if self.mem > MAX_MEM {
                break;
            }
            self.mem += d.size();
            self.docs.push(d);
        }
        self.gen += 1;
    }

    fn forget(&mut self, gone: impl Fn(&Doc) -> bool) {
        let n = self.docs.len();
        let mut mem = self.mem;
        self.docs.retain(|d| {
            let out = gone(d);
            if out {
                mem -= d.size().min(mem);
            }
            !out
        });
        self.mem = mem;
        if self.docs.len() != n {
            self.gen += 1;
        }
    }
}

fn read_changed(roots: Vec<(PathBuf, String, bool)>, known: HashMap<PathBuf, Stamp>, tx: Sender<Msg>, wake: impl Fn()) {
    let mut alive = HashSet::new();
    for (root, name, deep) in roots {
        let (mut stamps, mut docs, mut bytes) = (Vec::new(), Vec::new(), 0usize);
        for (f, stamp) in text_files(&root, 3000, deep) {
            if !alive.insert(f.clone()) || known.get(&f) == Some(&stamp) {
                continue;
            }
            if let Some(t) = read_text(&f) {
                bytes += t.len();
                docs.push(Doc { at: stamp.at, ..Doc::new(f.clone(), name.clone(), None, t) });
            }
            stamps.push((f, stamp));
            if stamps.len() >= 200 || bytes > 8 * 1024 * 1024 {
                bytes = 0;
                if tx.send(Msg::Read(std::mem::take(&mut stamps), std::mem::take(&mut docs))).is_err() {
                    return; // начали новое индексирование — этот поток больше не нужен
                }
            }
        }
        if !stamps.is_empty() && tx.send(Msg::Read(stamps, docs)).is_err() {
            return;
        }
        wake();
    }
    let _ = tx.send(Msg::Alive(alive));
    wake();
}

/// Найденное совпадение
pub struct Hit {
    pub doc: usize,
    /// Строка (с 1) для текстовых файлов — чтобы открыть редактор сразу на ней
    pub line: Option<usize>,
    pub snippet: String,
}

/// Текст, кроме исходников (их знает `code`)
const TEXT_EXT: &[&str] = &[
    "ino", "ld", "md", "markdown", "rst", "txt", "csv", "json", "yaml", "yml", "toml", "ini", "cfg", "conf", "cmake", "xml", "gradle", "properties", "graphql",
    "proto", "tf", "kicad_sym", "log",
];
const TEXT_NAMES: &[&str] = &["sdkconfig", "sdkconfig.defaults", "makefile", "kconfig", "kconfig.projbuild", "readme", "dockerfile", "gemfile", "license"];
/// Списки, которые ведут сами программы: в поиске по тексту они только мешают
const SERVICE: &[&str] = &[crate::project::META_FILE, "package-lock.json", "npm-shrinkwrap.json", "pnpm-lock.yaml", "packages.lock.json"];
pub const MAX_FILE: u64 = 2 * 1024 * 1024;
/// Word и таблицы — ищем внутри них тоже (они сжатые, поэтому лимит больше)
const OFFICE_EXT: &[&str] = &["docx", "xlsx", "xlsm", "xls", "ods"];
const MAX_OFFICE: u64 = 15 * 1024 * 1024;

pub fn is_office(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    !low.starts_with("~$") && low.rsplit_once('.').map(|(_, e)| OFFICE_EXT.contains(&e)).unwrap_or(false)
}

pub fn is_text_file(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    TEXT_NAMES.contains(&low.as_str()) || crate::code::language(&low).is_some() || low.rsplit_once('.').is_some_and(|(_, e)| TEXT_EXT.contains(&e))
}

/// Все текстовые файлы проекта (до 10 уровней, не больше `cap`): сначала верхние папки, «старое» — в конце.
/// Иначе документация скачанного SDK займёт все места раньше своей же прошивки. `deep` — вместе с вложенными папками
pub fn text_files(root: &Path, cap: usize, deep: bool) -> Vec<(PathBuf, Stamp)> {
    let mut out = Vec::new();
    let mut todo = VecDeque::from([(root.to_path_buf(), 0usize)]);
    let mut old: VecDeque<(PathBuf, usize)> = VecDeque::new();
    while let Some((d, depth)) = todo.pop_front().or_else(|| old.pop_front()) {
        let Some(l) = crate::project::Listing::read(&d) else { continue };
        for f in l.files {
            if out.len() >= cap {
                return out;
            }
            // файл только в облаке: читать — значит скачать. Он найдётся по имени, а по содержимому — когда окажется на диске
            if !f.cloud && !SERVICE.contains(&f.name.as_str()) && ((is_text_file(&f.name) && f.size <= MAX_FILE) || (is_office(&f.name) && f.size <= MAX_OFFICE)) {
                out.push((f.path, Stamp { at: f.modified, size: f.size }));
            }
        }
        for (name, path) in l.dirs.into_iter().filter(|_| deep && depth < 10) {
            if crate::project::old_dir(&name) { &mut old } else { &mut todo }.push_back((path, depth + 1));
        }
    }
    out
}

/// Прочитать текстовый файл; бинарный (с нулевыми байтами) пропускаем.
pub fn read_text(p: &Path) -> Option<String> {
    if p.file_name().map(|n| is_office(&n.to_string_lossy())).unwrap_or(false) {
        return crate::office::extract_text(p);
    }
    let bytes = std::fs::read(p).ok()?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return None;
    }
    Some(crate::office::decode(&bytes).0)
}

/// Безопасная граница символа не дальше `i`
fn floor_char(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Кусок текста с найденным словом. Начинается рядом с ним: панель узкая, и длинное начало вытеснило бы само слово за край
fn snippet(doc: &Doc, pos: usize, len: usize) -> String {
    // если перевод в нижний регистр не поменял длину — берём оригинальный текст (с заглавными)
    let src = if doc.text.len() == doc.lower.len() { &doc.text } else { &doc.lower };
    let pos = floor_char(src, pos);
    let line = src[..pos].rfind('\n').map_or(0, |i| i + 1);
    let line = pos - src[line..pos].trim_start().len(); // без отступа
    // до начала строки далеко — начинаем с ближайшего целого слова
    let far = src[line..pos].char_indices().rev().nth(24).map(|(i, _)| line + i);
    let a = far.map_or(line, |a| src[a..pos].char_indices().find(|(_, c)| c.is_whitespace()).map_or(a, |(i, c)| a + i + c.len_utf8()));
    let end = floor_char(src, pos + len + 100);
    // исходник и таблица — одной строкой, а в обычном тексте мысль продолжается на следующей
    let ext = doc.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let prose = doc.page.is_some() || matches!(ext.as_str(), "md" | "markdown" | "rst" | "txt" | "docx");
    let b = src[pos..end].find('\n').filter(|_| !prose).map_or(end, |i| pos + i);
    let mut s: String = src[a..b].split_whitespace().collect::<Vec<_>>().join(" ");
    if far.is_some() {
        s.insert(0, '…');
    }
    if b == end && end < src.len() {
        s.push('…');
    }
    s
}

/// Документы, где есть все слова запроса, — свежие сверху. Слова короче 2 символов игнорируются.
pub fn search(docs: &[Doc], query: &str, limit: usize, keep: impl Fn(&Doc) -> bool) -> Vec<Hit> {
    let q = query.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().filter(|w| w.chars().count() >= 2).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<usize> = (0..docs.len()).filter(|i| keep(&docs[*i]) && words.iter().all(|w| docs[*i].lower.contains(w))).collect();
    found.sort_by_key(|i| std::cmp::Reverse(docs[*i].at)); // порядок равных сохраняется
    found
        .into_iter()
        .take(limit)
        .filter_map(|i| {
            let d = &docs[i];
            let pos = d.lower.find(words[0])?;
            let line = d.page.is_none().then(|| d.lower[..pos].matches('\n').count() + 1);
            Some(Hit { doc: i, line, snippet: snippet(d, pos, words[0].len()) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_all_words_with_line_and_snippet() {
        let docs = vec![
            Doc::new("a.c".into(), "p".into(), None, "#include <stdio.h>\n\nvoid lora_init() {\n  SX1278_begin(433E6);\n}\n".into()),
            Doc::new("b.pdf".into(), "p".into(), Some(11), "The SX1278 transceiver features the LoRa modem".into()),
            Doc::new("c.md".into(), "p".into(), None, "Плата Robot: ESP32 и датчик потока".into()),
        ];
        let h = search(&docs, "sx1278", 10, |_| true);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].line, Some(4));
        assert!(h[0].snippet.contains("SX1278_begin"), "{}", h[0].snippet);
        assert_eq!(h[1].line, None);
        assert_eq!(search(&docs, "lora sx1278", 10, |_| true).len(), 2);
        assert_eq!(search(&docs, "robot датчик", 10, |_| true).len(), 1, "кириллица без учёта регистра");
        assert!(search(&docs, "x", 10, |_| true).is_empty(), "слишком короткий запрос");
        assert!(search(&docs, "stm32", 10, |_| true).is_empty());
    }

    /// В узкой панели видны первые слова куска: там и должно быть найденное, а не то, что стояло до него
    #[test]
    fn found_word_is_at_the_start_of_the_snippet() {
        let one = |file: &str, text: &str, q: &str| {
            let h = search(&[Doc::new(file.into(), "p".into(), None, text.into())], q, 5, |_| true);
            h[0].snippet.clone()
        };
        let code = "from fastapi import APIRouter\n\nrouter = APIRouter()\n\n\ndef total_price(items):\n    \"\"\"Сумма корзины со скидкой\"\"\"\n    return 0\n";
        assert_eq!(one("cart.py", code, "total_price"), "def total_price(items):", "исходник — своей строкой");
        assert_eq!(one("cart.py", code, "скидкой"), "\"\"\"Сумма корзины со скидкой\"\"\"", "отступ не считается");
        let long = "Договор поставки заключён между сторонами, и цена товара указана в приложении.\nСрок — месяц.";
        assert_eq!(one("dogovor.txt", long, "цена"), "…между сторонами, и цена товара указана в приложении. Срок — месяц.", "с целого слова и дальше, чем одна строка");
        let packed = "x=1;".repeat(400) + "needle" + &"y=2;".repeat(400);
        let s = one("bundle.js", &packed, "needle");
        assert!(s.starts_with('…') && s.ends_with('…') && s.find("needle").unwrap() < 40 && s.len() < 160, "сжатый файл в одну строку: {s}");
    }

    /// Файлы, которые лежат только в облаке, поиск не читает: иначе OneDrive скачал бы их все
    #[cfg(windows)]
    #[test]
    fn cloud_only_files_are_left_alone() {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE};
        let root = std::env::temp_dir().join(format!("verstak_cloud_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        for n in ["here.txt", "cloud.txt", "sub/deep.txt"] {
            std::fs::write(root.join(n), "текст").unwrap();
        }
        // SAFETY: атрибут ставим своему временному файлу
        let set = |a| unsafe { SetFileAttributesW(&HSTRING::from(root.join("cloud.txt").as_os_str()), a) }.unwrap();
        let names = |deep| {
            let mut v: Vec<String> = text_files(&root, 50, deep).iter().map(|f| f.0.file_name().unwrap().to_string_lossy().to_string()).collect();
            v.sort();
            v
        };
        set(FILE_ATTRIBUTE_OFFLINE);
        assert!(crate::safe::is_online_only(&root.join("cloud.txt")) && !crate::safe::is_online_only(&root.join("here.txt")));
        assert_eq!(names(true), ["deep.txt", "here.txt"]);
        set(FILE_ATTRIBUTE_NORMAL);
        assert_eq!(names(true), ["cloud.txt", "deep.txt", "here.txt"], "скачали — читаем");
        assert_eq!(names(false), ["cloud.txt", "here.txt"], "папка с проектами отвечает только за свои файлы");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rereads_only_changed_files_and_reaches_own_sources_first() {
        let root = std::env::temp_dir().join(format!("verstak_index_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let put = |rel: &str, text: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            p
        };
        for i in 0..60 {
            put(&format!("dev/a_sdk/include/deep/h{i}.h"), "vendor");
        }
        put("dev/sdkconfig", "x");
        put("dev/package-lock.json", "{\"react\": 1}");
        put("dev/.verstak.toml", "name = \"dev\"");
        let main = put("dev/src/main.c", "void lora_init() {}");
        // предел меньше, чем заголовков SDK: своё должно попасть в индекс всё равно
        assert!(text_files(&root.join("dev"), 20, true).iter().any(|f| f.0 == main));

        let projects = crate::project::scan(&root, 4);
        let mut ix = Index::default();
        let run = |ix: &mut Index| {
            ix.refresh(&projects, None, || {});
            while ix.poll() {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        run(&mut ix);
        assert_eq!(ix.docs.len(), 62, "служебные списки не читаем");
        let gen = ix.gen;
        run(&mut ix);
        assert_eq!(ix.gen, gen, "ничего не менялось — ничего не перечитали");
        std::fs::write(&main, "void sx1278_begin() {} // правка").unwrap();
        std::fs::remove_file(root.join("dev/a_sdk/include/deep/h1.h")).unwrap();
        run(&mut ix);
        assert_eq!(ix.docs.len(), 61);
        assert_eq!(search(&ix.docs, "sx1278", 5, |_| true).len(), 1);
        assert!(search(&ix.docs, "lora_init", 5, |_| true).is_empty(), "старого текста больше нет");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn text_file_detection() {
        assert!(is_text_file("main.c"));
        assert!(is_text_file("CMakeLists.txt"));
        assert!(is_text_file("sdkconfig"));
        assert!(!is_text_file("firmware.bin"));
        assert!(!is_text_file("board.kicad_pcb"));
        assert!(is_office("BOM.xlsx") && is_office("Паспорт.DOCX"));
        assert!(!is_office("~$Паспорт.docx"), "временный файл Word");
    }

    #[test]
    fn snippet_never_splits_utf8() {
        let long = "датчик ".repeat(40) + "ИСКОМОЕ" + &" потока".repeat(40);
        let docs = vec![Doc::new("x.md".into(), "p".into(), None, long)];
        let h = search(&docs, "искомое", 5, |_| true);
        assert_eq!(h.len(), 1);
        assert!(h[0].snippet.contains("ИСКОМОЕ"));
    }
}
