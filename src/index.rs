//! Поиск по содержимому: текст исходников/заметок и постранично — PDF.
//! Индекс живёт в памяти и строится в фоне после сканирования проектов.

use std::path::{Path, PathBuf};

/// Документ индекса: файл целиком или одна страница PDF
pub struct Doc {
    pub path: PathBuf,
    /// Название проекта — для подписи в результатах
    pub project: String,
    /// Номер страницы PDF (с нуля); None — текстовый файл
    pub page: Option<usize>,
    pub text: String,
    lower: String,
}

impl Doc {
    pub fn new(path: PathBuf, project: String, page: Option<usize>, text: String) -> Self {
        let lower = text.to_lowercase();
        Self { path, project, page, text, lower }
    }
    pub fn size(&self) -> usize {
        self.text.len() + self.lower.len()
    }
}

/// Найденное совпадение
pub struct Hit {
    pub doc: usize,
    /// Строка (с 1) для текстовых файлов — чтобы открыть редактор сразу на ней
    pub line: Option<usize>,
    pub snippet: String,
}

const TEXT_EXT: &[&str] = &[
    "c", "h", "cpp", "hpp", "cc", "hh", "ino", "s", "asm", "ld", "py", "rs", "go", "js", "ts", "md", "txt", "csv", "json",
    "yaml", "yml", "toml", "ini", "cfg", "conf", "cmake", "xml", "html", "css", "sh", "bat", "ps1", "kicad_sym", "log",
];
const TEXT_NAMES: &[&str] = &["sdkconfig", "sdkconfig.defaults", "makefile", "cmakelists.txt", "kconfig", "kconfig.projbuild", "readme"];
const SKIP: &[&str] = &[
    ".git", "build", "target", "node_modules", "managed_components", ".pio", ".vscode", ".idea", "__pycache__", "__macosx",
    ".dart_tool", ".metadata",
];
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
    if TEXT_NAMES.contains(&low.as_str()) {
        return true;
    }
    low.rsplit_once('.').map(|(_, e)| TEXT_EXT.contains(&e)).unwrap_or(false)
}

/// Все текстовые файлы проекта (до 6 уровней, не больше `cap`)
pub fn text_files(root: &Path, cap: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            if out.len() >= cap {
                return out;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                let low = name.to_lowercase();
                if depth < 6 && !SKIP.contains(&low.as_str()) && !low.ends_with("-backups") && !low.starts_with('.') {
                    stack.push((e.path(), depth + 1));
                }
            } else if (is_text_file(&name) && e.metadata().map(|m| m.len() <= MAX_FILE).unwrap_or(false))
                || (is_office(&name) && e.metadata().map(|m| m.len() <= MAX_OFFICE).unwrap_or(false))
            {
                out.push(e.path());
            }
        }
    }
    out
}

/// Прочитать текстовый файл; бинарный (с нулевыми байтами) пропускаем.
/// Не-UTF-8 (например, cp1251 из старых проектов) читаем «как получится».
pub fn read_text(p: &Path) -> Option<String> {
    if p.file_name().map(|n| is_office(&n.to_string_lossy())).unwrap_or(false) {
        return crate::office::extract_text(p);
    }
    let bytes = std::fs::read(p).ok()?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Безопасная граница символа не дальше `i`
fn floor_char(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn snippet(doc: &Doc, pos: usize, len: usize) -> String {
    // если перевод в нижний регистр не поменял длину — берём оригинальный текст (с заглавными)
    let src = if doc.text.len() == doc.lower.len() { &doc.text } else { &doc.lower };
    let a = floor_char(src, pos.saturating_sub(50));
    let b = floor_char(src, pos + len + 70);
    let mut s: String = src[a..b].split_whitespace().collect::<Vec<_>>().join(" ");
    if a > 0 {
        s.insert(0, '…');
    }
    if b < src.len() {
        s.push('…');
    }
    s
}

/// Документы, где есть все слова запроса. Слова короче 2 символов игнорируются.
pub fn search(docs: &[Doc], query: &str, limit: usize) -> Vec<Hit> {
    let q = query.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().filter(|w| w.chars().count() >= 2).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (i, d) in docs.iter().enumerate() {
        if !words.iter().all(|w| d.lower.contains(w)) {
            continue;
        }
        let Some(pos) = d.lower.find(words[0]) else { continue };
        let line = d.page.is_none().then(|| d.lower[..pos].matches('\n').count() + 1);
        out.push(Hit { doc: i, line, snippet: snippet(d, pos, words[0].len()) });
        if out.len() >= limit {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_all_words_with_line_and_snippet() {
        let docs = vec![
            Doc::new("a.c".into(), "p".into(), None, "#include <stdio.h>\n\nvoid lora_init() {\n  SX1278_begin(433E6);\n}\n".into()),
            Doc::new("b.pdf".into(), "p".into(), Some(11), "The SX1278 transceiver features the LoRa modem".into()),
            Doc::new("c.md".into(), "p".into(), None, "Плата Aquabox: ESP32 и датчик потока".into()),
        ];
        let h = search(&docs, "sx1278", 10);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].line, Some(4));
        assert!(h[0].snippet.contains("SX1278_begin"), "{}", h[0].snippet);
        assert_eq!(h[1].line, None);
        assert_eq!(search(&docs, "lora sx1278", 10).len(), 2);
        assert_eq!(search(&docs, "aquabox датчик", 10).len(), 1, "кириллица без учёта регистра");
        assert!(search(&docs, "x", 10).is_empty(), "слишком короткий запрос");
        assert!(search(&docs, "stm32", 10).is_empty());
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
        let h = search(&docs, "искомое", 5);
        assert_eq!(h.len(), 1);
        assert!(h[0].snippet.contains("ИСКОМОЕ"));
    }
}
