//! Полка: временное место для файлов (ссылки на файлы, сами файлы не копируются),
//! буфер обмена с историей и сниппеты.

use crate::work::{Work, Works};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

fn app_file(name: &str) -> PathBuf {
    crate::config::app_dir().join(name)
}

fn load_toml<T: for<'de> Deserialize<'de> + Default>(name: &str) -> T {
    std::fs::read_to_string(app_file(name)).ok().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default()
}

fn save_toml<T: Serialize + serde::de::DeserializeOwned>(name: &str, v: &T) {
    let _ = std::fs::create_dir_all(crate::config::app_dir());
    let _ = crate::safe::save_toml(&app_file(name), v, "");
}

// ------------------------------------------------------------------ полка

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Shelf {
    #[serde(default)]
    pub items: Vec<PathBuf>,
}

impl Shelf {
    pub fn load() -> Self {
        let mut s: Self = load_toml("shelf.toml");
        s.items.retain(|p| p.exists()); // файл могли удалить или переместить снаружи
        s
    }
    pub fn save(&self) {
        save_toml("shelf.toml", self);
    }
    /// Добавить пути (без дублей). Возвращает, сколько добавилось.
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> usize {
        let mut n = 0;
        for p in paths {
            if !self.items.contains(&p) {
                self.items.push(p);
                n += 1;
            }
        }
        self.save();
        n
    }
    pub fn remove(&mut self, p: &Path) {
        self.items.retain(|x| x != p);
        self.save();
    }
    pub fn clear(&mut self) {
        self.items.clear();
        self.save();
    }
}

/// Куда внутри проекта положить файл такого типа (первая подходящая папка, иначе корень проекта).
/// Папка подходит по слову в названии: «photos», «Фото», «03_Фото платы»
pub fn target_dir(project: &Path, file: &Path) -> PathBuf {
    let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let words: &[&str] = match crate::project::file_kind(&name) {
        Some("PDF") => &["datasheets", "даташиты", "источники", "литература", "docs", "документы", "документация", "материалы"],
        Some("Фото") => &["photos", "фото", "images", "картинки", "рисунки", "материалы", "docs"],
        Some("3D") => &["3d", "models", "модели", "cad", "hardware"],
        Some("G-code") => &["gcode", "print", "печать", "печати", "export"],
        Some("DWG") => &["drawings", "чертежи", "cad", "docs"],
        Some("Gerber") => &["gerber", "releases", "hardware"],
        Some("Docs") => &["docs", "документы", "документация", "материалы", "bom"],
        Some("Макет") => &["design", "исходники", "docs"],
        Some("Видео") => &["видео", "video", "videos", "footage", "исходники", "материалы"],
        Some("Звук") => &["звук", "музыка", "audio", "music", "sounds", "материалы"],
        Some("Прошивка") => &["releases", "firmware", "прошивка", "прошивки"],
        _ => &["docs", "документы", "материалы"],
    };
    let mut dirs: Vec<(String, PathBuf)> = std::fs::read_dir(project)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
        .filter(|(n, _)| crate::project::part_dir(n) || crate::project::stage_dir(n) || n.to_lowercase() == "print_design")
        .map(|(n, p)| (crate::search::norm(&n), p))
        .collect();
    dirs.sort_by_key(|(n, _)| n.len()); // «docs» раньше, чем «docs export»
    let fits = |w: &&str| dirs.iter().find(|(n, _)| n.split(' ').any(|x| x == *w)).map(|d| d.1.clone());
    words.iter().find_map(|w| fits(&w)).unwrap_or_else(|| project.to_path_buf())
}

/// Свободное имя в папке: «файл.pdf», «файл (2).pdf», …
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    (2..)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|p| !p.exists())
        .expect("бесконечный итератор")
}

/// Переместить (или скопировать) файл в проект. Ничего не перезаписывает.
/// Если переместить нельзя (другой диск), файл копируется, а исходник остаётся на месте.
pub fn put_into_project(file: &Path, project: &Path, copy: bool) -> Result<(PathBuf, bool), String> {
    let dir = target_dir(project, file);
    let name = file.file_name().ok_or("у файла нет имени")?.to_string_lossy().to_string();
    let dst = free_path(&dir, &name);
    if file.is_dir() {
        if copy {
            return Err("папки можно только перемещать".into());
        }
        std::fs::rename(file, &dst).map_err(|e| format!("{}: {e}", file.display()))?;
        return Ok((dst, true));
    }
    if !copy && std::fs::rename(file, &dst).is_ok() {
        return Ok((dst, true));
    }
    std::fs::copy(file, &dst).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok((dst, false))
}

// ------------------------------------------------------------------ сниппеты

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snippet {
    pub key: String,
    pub text: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Snippets {
    #[serde(default)]
    pub items: Vec<Snippet>,
}

fn snippets(all: &[(&str, &str)]) -> Snippets {
    Snippets { items: all.iter().map(|(k, t)| Snippet { key: k.to_string(), text: t.to_string() }).collect() }
}

impl Default for Snippets {
    fn default() -> Self {
        Self::examples(Works::default())
    }
}

impl Snippets {
    /// Примеры для нового человека: по ним понятно, что сюда складывать
    fn examples(works: Works) -> Self {
        const ALL: &[(Option<Work>, &str, &str)] = &[
            (None, ";почта", "имя@example.com"),
            (Some(Work::Code), ";git", "git add -A && git commit -m \"\""),
            (Some(Work::Models), ";печать", "PETG, слой 0.2 мм, заполнение 30 %, без поддержек"),
            (Some(Work::Boards), ";прошить", "pio run -t upload -t monitor"),
            (Some(Work::Docs), ";отчёт", "Здравствуйте! Отправляю отчёт, файл во вложении."),
            (Some(Work::Design), ";макет", "Здравствуйте! Макет готов: PDF для печати и исходник во вложении."),
            (Some(Work::Orders), ";готово", "Здравствуйте! Заказ готов, файлы во вложении. Если что-то поправить — напишите."),
        ];
        let own: Vec<(&str, &str)> = ALL.iter().filter(|(w, _, _)| w.is_none_or(|w| works.on(w))).map(|(_, k, t)| (*k, *t)).collect();
        snippets(&own)
    }
    /// Своих заготовок ещё нет — примеры показываем подходящие
    pub fn suit(&mut self, works: Works) {
        if !app_file("snippets.toml").exists() {
            *self = Self::examples(works);
        }
    }
    pub fn load() -> Self {
        if app_file("snippets.toml").exists() {
            load_toml("snippets.toml")
        } else {
            Self::default()
        }
    }
    pub fn save(&self) {
        save_toml("snippets.toml", self);
    }
    /// Раньше примеры были другими, и ими могли пользоваться, ничего не меняя: тогда в файле их нет. Записываем
    pub fn keep_first() {
        if !app_file("snippets.toml").exists() {
            snippets(&[
                (";flash", "idf.py -p COM5 flash monitor"),
                (";build", "idf.py build"),
                (";clean", "idf.py fullclean"),
                (";menu", "idf.py menuconfig"),
                (";at", "AT+GMR"),
            ])
            .save();
        }
    }
}

// ------------------------------------------------------------------ история буфера

pub const CLIP_MAX: usize = 80;
/// Слишком длинное (лог, файл целиком) в историю не берём
pub const CLIP_MAX_LEN: usize = 20_000;

#[derive(Debug, Clone)]
pub struct ClipItem {
    pub text: String,
    pub at: chrono::DateTime<chrono::Local>,
}

/// Новый текст из буфера: в начало списка, без дублей.
/// Возвращает true, если история изменилась.
pub fn clip_push(items: &mut Vec<ClipItem>, text: &str) -> bool {
    let t = text.trim_end_matches(['\r', '\n']);
    if t.trim().is_empty() || t.len() > CLIP_MAX_LEN {
        return false;
    }
    if items.first().map(|i| i.text == t).unwrap_or(false) {
        return false;
    }
    items.retain(|i| i.text != t);
    items.insert(0, ClipItem { text: t.to_string(), at: chrono::Local::now() });
    items.truncate(CLIP_MAX);
    true
}

/// Однострочный предпросмотр текста для списка
pub fn one_line(s: &str, max: usize) -> String {
    let flat: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > max {
        format!("{}…", flat.chars().take(max).collect::<String>())
    } else {
        flat
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("verstak_shelf_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn picks_folder_by_type_and_never_overwrites() {
        let root = tmp("move");
        let proj = root.join("proj");
        std::fs::create_dir_all(proj.join("datasheets")).unwrap();
        std::fs::create_dir_all(proj.join("photos")).unwrap();
        let dl = root.join("Downloads");
        std::fs::create_dir_all(&dl).unwrap();
        std::fs::write(dl.join("esp32.pdf"), "a").unwrap();
        std::fs::write(proj.join("datasheets/esp32.pdf"), "old").unwrap();
        std::fs::write(dl.join("board.jpg"), "b").unwrap();
        std::fs::write(dl.join("notes.xyz"), "c").unwrap();

        let (p, moved) = put_into_project(&dl.join("esp32.pdf"), &proj, false).unwrap();
        assert!(moved);
        assert_eq!(p, proj.join("datasheets/esp32 (2).pdf"));
        assert_eq!(std::fs::read_to_string(proj.join("datasheets/esp32.pdf")).unwrap(), "old");
        assert!(!dl.join("esp32.pdf").exists());

        let (p, moved) = put_into_project(&dl.join("board.jpg"), &proj, true).unwrap();
        assert!(!moved);
        assert_eq!(p, proj.join("photos/board.jpg"));
        assert!(dl.join("board.jpg").exists(), "копия не трогает исходник");

        // нет папки docs — в корень проекта
        let (p, _) = put_into_project(&dl.join("notes.xyz"), &proj, false).unwrap();
        assert_eq!(p, proj.join("notes.xyz"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn folders_may_have_any_names() {
        let root = tmp("names");
        for d in ["01_Фото", "3D модели", "Документы", "docs export", "Фото робота", "bom"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let to = |f: &str| target_dir(&root, Path::new(f)).file_name().unwrap().to_string_lossy().to_string();
        assert_eq!(to("a.jpg"), "01_Фото", "«Фото робота» — уже не просто полка");
        assert_eq!(to("a.stl"), "3D модели");
        assert_eq!(to("a.docx"), "docs export");
        assert_eq!(to("a.pdf"), "docs export");
        assert_eq!(target_dir(&root, Path::new("a.gbr")), root, "подходящей папки нет — в корень");
        // папки наших шаблонов: учебная работа, макет, документы
        for (dirs, file, want) in [
            (["Источники", "Рисунки", "Сдано"], "статья.pdf", "Источники"),
            (["Источники", "Рисунки", "Сдано"], "схема.png", "Рисунки"),
            (["Исходники", "Картинки", "Готово"], "лого.cdr", "Исходники"),
            (["Исходники", "Картинки", "Готово"], "фото.jpg", "Картинки"),
            (["Материалы", "Черновики", "Готово"], "таблица.xlsx", "Материалы"),
            (["src", "tests", "docs"], "тз.pdf", "docs"),
            (["Исходники", "Музыка", "Готово"], "кадр.mp4", "Исходники"),
            (["Исходники", "Музыка", "Готово"], "тема.mp3", "Музыка"),
        ] {
            let p = root.join(format!("{want} {file}"));
            for d in dirs {
                std::fs::create_dir_all(p.join(d)).unwrap();
            }
            assert_eq!(target_dir(&p, Path::new(file)), p.join(want), "{file}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn clipboard_history_dedups() {
        let mut v = Vec::new();
        assert!(clip_push(&mut v, "AA:BB:CC\n"));
        assert!(!clip_push(&mut v, "AA:BB:CC"), "тот же текст подряд не дублируется");
        assert!(clip_push(&mut v, "idf.py build"));
        assert!(clip_push(&mut v, "AA:BB:CC"));
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].text, "AA:BB:CC");
        assert!(!clip_push(&mut v, "   "));
        assert!(!clip_push(&mut v, &"x".repeat(CLIP_MAX_LEN + 1)));
        for i in 0..200 {
            clip_push(&mut v, &format!("t{i}"));
        }
        assert_eq!(v.len(), CLIP_MAX);
        assert_eq!(one_line("a\n  b\tc", 10), "a b c");
        assert_eq!(one_line("абвгдежзик", 3), "абв…");
    }
}
