//! Проекты: поиск на диске, определение типа, метаданные (.verstak.toml), создание из шаблона.

use crate::templates::Template;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const META_FILE: &str = ".verstak.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    None,
    Active,
    Waiting,
    Archive,
}

impl Status {
    pub const ALL: [Status; 4] = [Status::None, Status::Active, Status::Waiting, Status::Archive];
    pub fn label(self) -> &'static str {
        match self {
            Status::None => "Без статуса",
            Status::Active => "В работе",
            Status::Waiting => "Ждёт",
            Status::Archive => "Архив",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub name: String,
    pub status: Status,
    pub client: String,
    pub mcu: String,
    pub deadline: String,
    pub template: String,
    pub created: String,
}

/// Заметный файл внутри проекта (модель, PDF, макет Corel и т.д.)
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: PathBuf,
    /// Путь относительно папки проекта
    pub rel: String,
    pub kind: &'static str,
    pub size: u64,
}

/// Тип файла по расширению; None — файл не показываем в списке
pub fn file_kind(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "stl" | "3mf" | "step" | "stp" | "m3d" | "a3d" | "obj" | "f3d" | "iges" | "igs" | "fcstd" => "3D",
        "pdf" => "PDF",
        "cdr" => "Corel",
        "gbr" | "gtl" | "gbl" | "gto" | "gbo" | "gts" | "gbs" | "gko" | "gm1" | "drl" => "Gerber",
        "kicad_pro" | "kicad_sch" | "kicad_pcb" => "KiCad",
        "lay6" => "Sprint Layout",
        "docx" | "doc" | "xlsx" | "xlsm" | "xlsb" | "xls" | "pptx" | "csv" | "odt" | "ods" | "rtf" => "Docs",
        "dwg" | "dxf" => "DWG",
        "png" | "jpg" | "jpeg" | "svg" | "bmp" | "webp" | "heic" => "Фото",
        "bin" | "hex" | "elf" => "Прошивка",
        _ => return None,
    })
}

#[derive(Debug, Clone)]
pub struct Project {
    pub path: PathBuf,
    /// Путь относительно корня, через " / "
    pub rel: String,
    /// Первая папка под корнем (01_Aquabox и т.п.)
    pub group: String,
    pub name: String,
    pub kinds: Vec<&'static str>,
    pub meta: Meta,
    pub has_meta: bool,
    pub modified: Option<SystemTime>,
    /// Файл проекта KiCad, если есть (для кнопки «KiCad»)
    pub kicad_pro: Option<PathBuf>,
    /// Модели, PDF, Corel, Gerber, документы… (до 300 штук)
    pub files: Vec<FileEntry>,
}

/// Папки, внутрь которых не заходим никогда
const SKIP_DIRS: &[&str] = &[
    ".git", "build", "target", "node_modules", "managed_components", ".pio", ".vscode",
    ".idea", "__pycache__", ".metadata", "__MACOSX", ".dart_tool",
];

/// Определяет, что за проект лежит в папке (по характерным файлам).
pub fn detect_kinds(dir: &Path) -> (Vec<&'static str>, Option<PathBuf>) {
    let mut kinds = Vec::new();
    let mut kicad = None;
    let Ok(rd) = std::fs::read_dir(dir) else { return (kinds, kicad) };
    let mut names: Vec<(String, PathBuf, bool)> = Vec::new();
    for e in rd.flatten() {
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        names.push((e.file_name().to_string_lossy().to_lowercase(), e.path(), is_dir));
    }
    let has = |n: &str| names.iter().any(|(x, _, _)| x == n);
    let ext = |e: &str| names.iter().any(|(x, _, d)| !d && x.ends_with(e));

    // sdkconfig часто не хранят в git — тогда узнаём ESP-IDF по корневому CMakeLists.txt
    let idf_cmake = || {
        names
            .iter()
            .find(|(x, _, d)| !d && x == "cmakelists.txt")
            .and_then(|(_, p, _)| std::fs::read_to_string(p).ok())
            .is_some_and(|t| t.contains("IDF_PATH") && t.contains("project.cmake"))
    };
    if has("sdkconfig") || has("sdkconfig.defaults") || has("idf_component.yml") || idf_cmake() {
        kinds.push("ESP-IDF");
    }
    if has("platformio.ini") {
        kinds.push("PlatformIO");
    }
    if ext(".ino") {
        kinds.push("Arduino");
    }
    if ext(".ioc") {
        kinds.push("STM32Cube");
    }
    if let Some((_, p, _)) = names.iter().find(|(x, _, d)| !d && x.ends_with(".kicad_pro")) {
        kinds.push("KiCad");
        kicad = Some(p.clone());
    }
    if ext(".lay6") {
        kinds.push("Sprint Layout");
    }
    if ext(".pdsprj") {
        kinds.push("Proteus");
    }
    if has("cargo.toml") {
        kinds.push("Rust");
    }
    if has("pubspec.yaml") {
        kinds.push("Flutter");
    }
    if has("makefile") && kinds.is_empty() {
        kinds.push("Make");
    }
    // папки с моделями, PDF, макетами и т.п. — тоже «проекты» (коллекции файлов)
    let mut file_kinds: Vec<&'static str> = Vec::new();
    for (n, _, d) in &names {
        if *d {
            continue;
        }
        if let Some(k) = file_kind(n) {
            // KiCad/Sprint уже учтены выше; один .bin или картинка ещё не делают папку проектом
            if !kinds.contains(&k) && !file_kinds.contains(&k) {
                file_kinds.push(k);
            }
        }
    }
    let code = !kinds.is_empty();
    for k in file_kinds {
        let weak = matches!(k, "Фото" | "Прошивка");
        if !weak || code {
            kinds.push(k);
        }
    }
    if kinds.is_empty() {
        // только картинки: считаем коллекцией, если их хотя бы 3 (папка с фото, QR-кодами)
        let images = names.iter().filter(|(n, _, d)| !d && file_kind(n) == Some("Фото")).count();
        if images >= 3 {
            kinds.push("Фото");
        }
    }
    if has(".git") {
        kinds.push("git");
    }
    (kinds, kicad)
}

pub fn read_meta(dir: &Path) -> Option<Meta> {
    let s = std::fs::read_to_string(dir.join(META_FILE)).ok()?;
    toml::from_str(&s).ok()
}

pub fn write_meta(dir: &Path, meta: &Meta) -> Result<(), String> {
    let s = toml::to_string_pretty(meta).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(META_FILE), s).map_err(|e| e.to_string())
}

/// Самая свежая дата изменения внутри папки (с ограничением, чтобы не читать весь диск).
fn newest_mtime(dir: &Path) -> Option<SystemTime> {
    let mut best: Option<SystemTime> = None;
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 3000 {
                return best;
            }
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if depth < 3 && !SKIP_DIRS.contains(&n.as_str()) {
                    stack.push((e.path(), depth + 1));
                }
            } else if let Ok(t) = md.modified() {
                if best.is_none_or(|b| t > b) {
                    best = Some(t);
                }
            }
        }
    }
    best
}

/// Заметные файлы внутри проекта (до 3 уровней, не больше 300).
fn collect_files(dir: &Path) -> Vec<FileEntry> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 5000 || out.len() >= 300 {
                break;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                let low = name.to_lowercase();
                if depth < 3 && !SKIP_DIRS.contains(&low.as_str()) && !low.ends_with("-backups") {
                    stack.push((e.path(), depth + 1));
                }
                continue;
            }
            if let Some(kind) = file_kind(&name) {
                let p = e.path();
                let rel = p
                    .strip_prefix(dir)
                    .map(|r| r.to_string_lossy().replace(['\\', '/'], " / "))
                    .unwrap_or_else(|_| name.clone());
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                out.push(FileEntry { path: p, rel, kind, size });
            }
        }
    }
    // сначала по типу (модели, PDF, Corel…), внутри — по имени
    let order = ["3D", "PDF", "Corel", "KiCad", "Gerber", "Sprint Layout", "DWG", "Docs", "Прошивка", "Фото"];
    out.sort_by(|a, b| {
        let ia = order.iter().position(|k| *k == a.kind).unwrap_or(99);
        let ib = order.iter().position(|k| *k == b.kind).unwrap_or(99);
        ia.cmp(&ib).then_with(|| a.rel.to_lowercase().cmp(&b.rel.to_lowercase()))
    });
    out
}

/// Ищет проекты под корнем. Папка считается проектом, если в ней есть .verstak.toml
/// или характерные файлы (ESP-IDF, KiCad, ...). Внутрь найденного проекта не спускаемся.
pub fn scan(root: &Path, max_depth: usize) -> Vec<Project> {
    let mut out = Vec::new();
    walk(root, root, 0, max_depth, &mut out);
    out.sort_by_key(|p| std::cmp::Reverse(p.modified));
    out
}

fn walk(root: &Path, dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<Project>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut subdirs: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| e.path())
        .collect();
    subdirs.sort();
    for d in subdirs {
        let n = d.file_name().unwrap_or_default().to_string_lossy().to_string();
        // _Installers, _to_review и т.п. — служебные, проекты в них не ищем
        if SKIP_DIRS.contains(&n.to_lowercase().as_str()) || n.starts_with('.') || n.starts_with('_') {
            continue;
        }
        let meta = read_meta(&d);
        let (kinds, kicad_pro) = detect_kinds(&d);
        // проект = есть наш файл метаданных или любой характерный признак (включая .git)
        if meta.is_some() || !kinds.is_empty() {
            out.push(make_project(root, &d, meta, kinds, kicad_pro));
        } else if depth + 1 < max_depth {
            walk(root, &d, depth + 1, max_depth, out);
        }
    }
}

fn make_project(
    root: &Path,
    dir: &Path,
    meta: Option<Meta>,
    kinds: Vec<&'static str>,
    kicad_pro: Option<PathBuf>,
) -> Project {
    let rel_path = dir.strip_prefix(root).unwrap_or(dir);
    let parts: Vec<String> = rel_path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    let group = if parts.len() > 1 { parts[0].clone() } else { "(корень)".into() };
    let folder = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
    let has_meta = meta.is_some();
    let meta = meta.unwrap_or_default();
    let name = if meta.name.is_empty() { folder } else { meta.name.clone() };
    Project {
        path: dir.to_path_buf(),
        rel: parts.join(" / "),
        group,
        name,
        kinds,
        meta,
        has_meta,
        modified: newest_mtime(dir),
        kicad_pro,
        files: collect_files(dir),
    }
}

/// Группы (папки первого уровня) — для бокового списка, даже пустые.
pub fn list_groups(root: &Path) -> Vec<String> {
    let mut g: Vec<String> = std::fs::read_dir(root)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| !n.starts_with('.'))
                .collect()
        })
        .unwrap_or_default();
    g.sort();
    g
}

// ---------------------------------------------------------------- создание

#[derive(Debug, Clone, Default)]
pub struct NewProject {
    pub name: String,
    pub group: String,
    pub client: String,
    pub mcu: String,
    pub deadline: String,
    pub description: String,
    pub date_prefix: bool,
}

/// Имя папки: «2026-12_Имя_проекта», без символов, запрещённых в Windows.
pub fn folder_name(np: &NewProject, today: &str) -> String {
    let mut s: String = np
        .name
        .trim()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_whitespace() => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    let s = s.trim_matches(|c| c == '_' || c == '.').to_string();
    if np.date_prefix {
        format!("{}_{}", &today[..7], s)
    } else {
        s
    }
}

/// Безопасное имя для файлов внутри (KiCad, CMake project): только латиница/цифры/_-.
pub fn slug(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_ascii_lowercase() } else { '_' })
        .collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    let s = s.trim_matches('_').to_string();
    if s.is_empty() { "project".into() } else { s }
}

fn fill(text: &str, vars: &[(&str, &str)]) -> String {
    let mut s = text.to_string();
    for (k, v) in vars {
        s = s.replace(&format!("{{{{{k}}}}}"), v);
    }
    // TOML '''...''' начинается с перевода строки — убираем ведущие пустые строки
    s.trim_start_matches(['\n', '\r']).to_string()
}

/// Путь, который получится у нового проекта (для предпросмотра и проверки).
pub fn target_path(root: &Path, np: &NewProject, today: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    if !np.group.trim().is_empty() {
        p = p.join(np.group.trim());
    }
    p.join(folder_name(np, today))
}

/// Создаёт проект. Никогда не трогает существующую папку.
pub fn create(
    root: &Path,
    np: &NewProject,
    tpl: &Template,
    git_init: bool,
    today: &str,
) -> Result<PathBuf, String> {
    if np.name.trim().is_empty() {
        return Err("Введите название проекта".into());
    }
    let folder = folder_name(np, today);
    if folder.is_empty() {
        return Err("Название состоит только из недопустимых символов".into());
    }
    let dir = target_path(root, np, today);
    if dir.exists() {
        return Err(format!("Папка уже существует: {}", dir.display()));
    }
    let slug = slug(&np.name);
    let name = np.name.trim();
    let dash = |s: &str| if s.trim().is_empty() { "—".to_string() } else { s.trim().to_string() };
    let client = dash(&np.client);
    let mcu = dash(&np.mcu);
    let deadline = dash(&np.deadline);
    let vars: Vec<(&str, &str)> = vec![
        ("name", name),
        ("slug", &slug),
        ("client", &client),
        ("mcu", &mcu),
        ("deadline", &deadline),
        ("date", today),
        ("description", np.description.trim()),
        ("template", &tpl.name),
    ];

    std::fs::create_dir_all(&dir).map_err(|e| format!("Не удалось создать папку: {e}"))?;
    let result = (|| -> Result<(), String> {
        for d in &tpl.dirs {
            let d = fill(d, &vars);
            std::fs::create_dir_all(dir.join(&d)).map_err(|e| format!("{d}: {e}"))?;
        }
        for f in &tpl.files {
            let rel = fill(&f.path, &vars);
            let p = dir.join(&rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{rel}: {e}"))?;
            }
            std::fs::write(&p, fill(&f.content, &vars)).map_err(|e| format!("{rel}: {e}"))?;
        }
        if !tpl.readme.trim().is_empty() {
            std::fs::write(dir.join("README.md"), fill(&tpl.readme, &vars))
                .map_err(|e| format!("README.md: {e}"))?;
        }
        if !tpl.gitignore.trim().is_empty() {
            std::fs::write(dir.join(".gitignore"), fill(&tpl.gitignore, &vars))
                .map_err(|e| format!(".gitignore: {e}"))?;
        }
        let meta = Meta {
            name: name.to_string(),
            status: Status::Active,
            client: np.client.trim().to_string(),
            mcu: np.mcu.trim().to_string(),
            deadline: np.deadline.trim().to_string(),
            template: tpl.id.clone(),
            created: today.to_string(),
        };
        write_meta(&dir, &meta)?;
        Ok(())
    })();
    if let Err(e) = result {
        return Err(format!("Проект создан частично в {}: {e}", dir.display()));
    }
    if git_init {
        // git может не стоять — это не ошибка создания проекта
        let _ = crate::actions::run_hidden("git", &["init", "-q"], &dir);
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("verstak_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn folder_and_slug() {
        let np = NewProject { name: "  Кулер: школа №5 / v2 ".into(), date_prefix: true, ..Default::default() };
        assert_eq!(folder_name(&np, "2026-12-14"), "2026-12_Кулер_школа_№5_v2");
        assert_eq!(slug("Aquabox Cooler v2"), "aquabox_cooler_v2");
        assert_eq!(slug("Кулер"), "project");
    }

    #[test]
    fn create_from_every_template_and_scan() {
        let root = tmp("create");
        let (tpls, errs) = crate::templates::load_all(&root.join("no_such_dir"));
        assert!(!errs.is_empty()); // папки нет -> встроенные
        for (i, t) in tpls.iter().enumerate() {
            let np = NewProject {
                name: format!("Test Proj {i}"),
                group: "01_Aquabox".into(),
                client: "Aquabox".into(),
                mcu: "ESP32-S3".into(),
                date_prefix: true,
                ..Default::default()
            };
            let dir = create(&root, &np, t, false, "2026-12-14").unwrap();
            assert!(dir.join(META_FILE).exists(), "{}", t.id);
            assert!(dir.join("README.md").exists(), "{}", t.id);
            let readme = std::fs::read_to_string(dir.join("README.md")).unwrap();
            assert!(!readme.contains("{{"), "{}: unfilled placeholder", t.id);
            assert!(!readme.starts_with('\n'));
            // повторное создание не должно трогать существующую папку
            assert!(create(&root, &np, t, false, "2026-12-14").is_err());
        }
        let esp = root.join("01_Aquabox/2026-12_Test_Proj_0");
        assert!(esp.join("firmware/main/main.c").exists());
        assert!(esp.join("hardware/test_proj_0.kicad_pro").exists());
        let cm = std::fs::read_to_string(esp.join("firmware/CMakeLists.txt")).unwrap();
        assert!(cm.contains("project(test_proj_0)"));

        // «чужие» проекты без .verstak.toml
        let idf = root.join("02_Other/smartsocket");
        std::fs::create_dir_all(idf.join("build/deep")).unwrap();
        std::fs::write(idf.join("sdkconfig"), "x").unwrap();
        std::fs::write(idf.join("CMakeLists.txt"), "x").unwrap();
        let kicad = root.join("01_Aquabox/hardware/kicad_pcb_v1");
        std::fs::create_dir_all(&kicad).unwrap();
        std::fs::write(kicad.join("aquabox_pcb.kicad_pro"), "{}").unwrap();
        std::fs::create_dir_all(root.join("_to_review/junk")).unwrap();
        std::fs::write(root.join("_to_review/junk/a.pdf"), "x").unwrap();
        let models = root.join("06_3D_Print/models");
        std::fs::create_dir_all(models.join("sub")).unwrap();
        std::fs::write(models.join("cup.stl"), "x").unwrap();
        std::fs::write(models.join("sub/part.STEP"), "x").unwrap();
        let corel = root.join("01_Aquabox/print_design/stickers");
        std::fs::create_dir_all(&corel).unwrap();
        std::fs::write(corel.join("qr.cdr"), "x").unwrap();
        std::fs::write(corel.join("price.pdf"), "x").unwrap();
        let pics = root.join("01_Aquabox/qr_codes");
        std::fs::create_dir_all(&pics).unwrap();
        for i in 0..2 { std::fs::write(pics.join(format!("{i}.png")), "x").unwrap(); }

        // склонированный с GitHub проект ESP-IDF: sdkconfig в .gitignore, остался только CMakeLists.txt
        let cloned = root.join("03_Clone/meteo");
        std::fs::create_dir_all(&cloned).unwrap();
        std::fs::write(cloned.join("CMakeLists.txt"), "cmake_minimum_required(VERSION 3.16)\ninclude($ENV{IDF_PATH}/tools/cmake/project.cmake)\nproject(meteo)\n").unwrap();

        let found = scan(&root, 4);
        let names: Vec<_> = found.iter().map(|p| p.rel.clone()).collect();
        let m = found.iter().find(|p| p.rel.ends_with("meteo")).expect("ESP-IDF без sdkconfig");
        assert_eq!(m.kinds, vec!["ESP-IDF"]);
        assert!(names.iter().any(|n| n == "02_Other / smartsocket"), "{names:?}");
        assert!(names.iter().any(|n| n == "01_Aquabox / hardware / kicad_pcb_v1"), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("junk")), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("firmware")), "не спускаемся внутрь проекта: {names:?}");
        let s = found.iter().find(|p| p.rel.ends_with("smartsocket")).unwrap();
        assert_eq!(s.kinds, vec!["ESP-IDF"]);
        assert_eq!(s.group, "02_Other");
        let k = found.iter().find(|p| p.rel.ends_with("kicad_pcb_v1")).unwrap();
        assert!(k.kicad_pro.is_some());
        let m = found.iter().find(|p| p.rel == "06_3D_Print / models").expect("models");
        assert_eq!(m.kinds, vec!["3D"]);
        assert_eq!(m.files.len(), 2, "{:?}", m.files);
        let c = found.iter().find(|p| p.rel.ends_with("stickers")).expect("corel");
        assert!(c.kinds.contains(&"Corel") && c.kinds.contains(&"PDF"));
        assert_eq!(c.files[0].kind, "PDF");
        assert!(!names.iter().any(|n| n.contains("qr_codes")), "2 картинки — ещё не коллекция: {names:?}");
        let e = found.iter().find(|p| p.has_meta && p.meta.template == "esp32-device").unwrap();
        assert!(e.files.iter().any(|f| f.kind == "KiCad"));
        assert_eq!(e.meta.status, Status::Active);
        assert_eq!(e.name, "Test Proj 0");

        std::fs::remove_dir_all(&root).unwrap();
    }
}
