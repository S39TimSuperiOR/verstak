//! Проекты: поиск на диске, определение типа, метаданные (.verstak.toml), создание из шаблона.

use crate::code::{self, CODE};
use crate::search::Key;
use crate::templates::Template;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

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

/// Заметный файл внутри проекта (модель, PDF, макет и т.д.)
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: PathBuf,
    /// Путь относительно папки проекта
    pub rel: String,
    pub kind: &'static str,
    pub size: u64,
    /// Когда файл появился здесь или изменился — что позже
    pub at: Option<SystemTime>,
    /// Лежит в «старой» папке (`_старое`, archive, backup): в «Свежем» не показываем, в поиске — ниже
    pub old: bool,
    /// Выгрузка отстала: модель с этим именем поправили позже
    pub behind: bool,
    created: Option<SystemTime>,
    /// Имя, папки внутри проекта и всё окружение (проект, папки, тип), подготовленные к поиску
    pub key: Key,
    pub dirs: Key,
    pub ctx: Key,
}

impl FileEntry {
    pub fn name(&self) -> &str {
        self.rel.rsplit(" / ").next().unwrap_or(&self.rel)
    }
}

/// Тип файла по расширению; None — файл не показываем в списке
pub fn file_kind(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "stl" | "3mf" | "step" | "stp" | "obj" | "iges" | "igs" | "amf" | "ply" | "glb" | "gltf" | "fbx" | "3ds" | "dae" | "x_t" | "x_b" | "sat"
        // КОМПАС, Fusion, FreeCAD, Blender, OpenSCAD, SolidWorks, Inventor, Solid Edge, Creo и NX, CATIA, Rhino, SketchUp, T-FLEX
        | "m3d" | "a3d" | "f3d" | "f3z" | "fcstd" | "blend" | "scad" | "sldprt" | "sldasm" | "ipt" | "iam" | "par" | "psm" | "prt"
        | "catpart" | "catproduct" | "3dm" | "skp" | "grb" => "3D",
        "gcode" | "bgcode" | "gco" | "nc" | "tap" | "ngc" | "ufp" | "ctb" | "goo" | "sl1" | "lbrn" | "lbrn2" => "G-code",
        "pdf" => "PDF",
        // скрипты компоновщика GCC (armelf.xd), а не макеты Adobe XD
        "xd" if ["armelf", "elf32", "elf64"].iter().any(|s| name.to_ascii_lowercase().starts_with(s)) => return None,
        // CorelDRAW, Illustrator, Photoshop, InDesign, Affinity, GIMP, Krita, Procreate, Figma, Sketch, Adobe XD
        "cdr" | "ai" | "eps" | "psd" | "psb" | "indd" | "idml" | "afdesign" | "afphoto" | "afpub" | "af" | "xcf" | "kra" | "procreate" | "fig" | "sketch" | "xd" => "Макет",
        "gbr" | "gtl" | "gbl" | "gto" | "gbo" | "gts" | "gbs" | "gko" | "gm1" | "drl" => "Gerber",
        "kicad_pro" | "kicad_sch" | "kicad_pcb" => "KiCad",
        "lay6" | "lay" => "Sprint Layout",
        // Altium, EAGLE, DipTrace, EasyEDA, Fritzing, sPlan, Proteus, Multisim
        "prjpcb" | "schdoc" | "pcbdoc" | "brd" | "sch" | "dip" | "dch" | "epro" | "fzz" | "spl7" | "spl8" | "pdsprj" | "ms14" => "Плата",
        "docx" | "doc" | "docm" | "xlsx" | "xlsm" | "xlsb" | "xls" | "pptx" | "ppt" | "csv" | "odt" | "ods" | "odp" | "rtf" | "djvu" | "epub"
        | "vsd" | "vsdx" => "Docs",
        "dwg" | "dxf" | "cdw" | "frw" | "spw" | "slddrw" | "idw" | "dft" | "catdrawing" => "DWG",
        "png" | "jpg" | "jpeg" | "svg" | "bmp" | "webp" | "heic" | "gif" | "tif" | "tiff" | "avif"
        // снимки с камеры без обработки
        | "cr2" | "cr3" | "nef" | "arw" | "dng" | "raf" | "orf" | "rw2" => "Фото",
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "wmv" | "m2ts" => "Видео",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "aif" | "aiff" | "opus" => "Звук",
        // Premiere, After Effects, DaVinci Resolve, Vegas, Kdenlive, Camtasia
        "prproj" | "aep" | "drp" | "veg" | "kdenlive" | "camproj" => "Монтаж",
        // FL Studio, Ableton, Cubase, Reaper, Audacity, Pro Tools, MuseScore, Guitar Pro, Sibelius
        "flp" | "als" | "cpr" | "rpp" | "aup3" | "ptx" | "mscz" | "gp5" | "sib" | "mid" => "Музыка",
        "bin" | "hex" | "elf" | "uf2" | "dfu" => "Прошивка",
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "xz" => "Архив",
        _ => return None,
    })
}

/// Заметка обычным текстом. Служебные (README, LICENSE, requirements.txt…) — не заметки
fn is_note(low: &str) -> bool {
    const SERVICE: &[&str] = &[
        "readme", "license", "licence", "licenses", "copying", "copyright", "changelog", "changes", "history", "contributing", "authors", "contributors",
        "credits", "notice", "notices", "security", "code_of_conduct", "requirements", "manifest", "robots", "humans", "install", "version", "eula", "log",
        "third_party_notices", "thirdpartynotices",
    ];
    let Some((stem, ext)) = low.rsplit_once('.') else { return false };
    let first = stem.split(['.', '-', ' ']).next().unwrap_or(stem);
    matches!(ext, "txt" | "md" | "markdown") && !SERVICE.contains(&first) && !SERVICE.contains(&stem)
}

/// Тип для значка и подписи, когда проекта вокруг нет: и заметки, и исходники
pub fn kind_of_file(name: &str) -> &'static str {
    let low = name.to_lowercase();
    match file_kind(name) {
        Some(k) => k,
        None if low.ends_with(".txt") || low.ends_with(".md") || low.ends_with(".markdown") => "Docs",
        None if code::language(&low).is_some() => CODE,
        None => "Файл",
    }
}

/// Порядок типов: по нему идут файлы в списке и метки проекта
const KIND_ORDER: &[&str] =
    &["3D", "G-code", "PDF", "Макет", "KiCad", "Плата", "Gerber", "Sprint Layout", "DWG", "Docs", "Монтаж", "Музыка", "Видео", "Звук", "Прошивка", "Архив", "Фото", CODE];

/// Файлы, по которым узнаём проект с кодом или платой: имя целиком или «*.расширение».
/// «Код» — язык тогда определяем по самим исходникам
const MARKS: &[(&str, &str)] = &[
    ("platformio.ini", "PlatformIO"),
    ("*.ino", "Arduino"),
    ("*.ioc", "STM32Cube"),
    ("*.lay6", "Sprint Layout"),
    ("*.pdsprj", "Proteus"),
    ("cargo.toml", "Rust"),
    ("pubspec.yaml", "Flutter"),
    ("*.uproject", "Unreal"),
    ("project.godot", "Godot"),
    ("pyproject.toml", "Python"),
    ("requirements.txt", "Python"),
    ("setup.py", "Python"),
    ("pipfile", "Python"),
    ("tsconfig.json", "TypeScript"),
    ("go.mod", "Go"),
    ("composer.json", "PHP"),
    ("gemfile", "Ruby"),
    ("package.swift", "Swift"),
    ("*.csproj", "C#"),
    ("*.dproj", "Pascal"),
    ("*.lpi", "Pascal"),
    // Node, Java и Kotlin, Visual Studio, Keil, IAR, Zephyr, ПЛИС, LabVIEW
    ("package.json", CODE),
    ("pom.xml", CODE),
    ("build.gradle", CODE),
    ("build.gradle.kts", CODE),
    ("*.sln", CODE),
    ("*.slnx", CODE),
    ("*.uvprojx", CODE),
    ("*.uvproj", CODE),
    ("*.eww", CODE),
    ("west.yml", CODE),
    ("*.qpf", CODE),
    ("*.xpr", CODE),
    ("*.lvproj", CODE),
];

/// Файл такого типа сам по себе ещё не делает папку проектом
fn weak_kind(k: &str) -> bool {
    is_media(k) || matches!(k, "Прошивка" | "Архив")
}

/// Снимки и записи: один файл ещё ничего не значит, а от трёх — это уже то, чем занята папка
pub fn is_media(k: &str) -> bool {
    matches!(k, "Фото" | "Видео" | "Звук")
}

#[derive(Debug, Clone)]
pub struct Project {
    pub path: PathBuf,
    /// Путь относительно корня, через " / "
    pub rel: String,
    /// Первая папка под корнем («01_Заказы» и т. п.); пусто — проект лежит прямо в корне
    pub group: String,
    pub name: String,
    pub kinds: Vec<&'static str>,
    pub meta: Meta,
    pub has_meta: bool,
    /// Последнее событие в проекте: файл изменился или появился
    pub modified: Option<SystemTime>,
    /// Файл проекта KiCad, если есть (для кнопки «KiCad»)
    pub kicad_pro: Option<PathBuf>,
    pub readme: Option<PathBuf>,
    /// Модели, PDF, макеты, Gerber, документы…
    pub files: Vec<Arc<FileEntry>>,
    /// Исходники, которые меняли последними: свежие — первыми
    pub code: Vec<Arc<FileEntry>>,
    /// Сколько исходников всего
    pub sources: usize,
    /// Есть свой признак проекта: метаданные, .git, файл сборки, а не просто файлы
    marked: bool,
    pub key: Key,
    pub ctx: Key,
    /// Папка, по которой его отличить от проектов с тем же названием; пусто — название одно такое
    twin: String,
    /// Папка с другими проектами внутри: сама показана только ради файлов, лежащих прямо в ней
    pub holds_projects: bool,
    /// час создания файлов → самое позднее время (нужно только до `settle_times`)
    births: HashMap<u64, SystemTime>,
}

impl Project {
    /// Название для списков: «прошивка · версия 2», если таких «прошивок» несколько
    pub fn title(&self) -> String {
        if self.twin.is_empty() { self.name.clone() } else { format!("{} · {}", self.name, self.twin) }
    }
    /// И файлы, и исходники
    pub fn all(&self) -> impl Iterator<Item = &Arc<FileEntry>> {
        self.files.iter().chain(&self.code)
    }
    /// Сколько файлов показывать в подписи «Файлы · 12»
    pub fn count(&self) -> usize {
        self.files.len() + self.sources
    }
}

/// Папки, внутрь которых не заходим никогда
const SKIP_DIRS: &[&str] = &[
    "build", "target", "node_modules", "bower_components", "managed_components", "venv", "site-packages", "__pycache__", "__pypackages__",
    "deriveddata", "__macosx", "system volume information",
];

pub fn skip_dir(name: &str) -> bool {
    let low = name.to_lowercase();
    // «$RECYCLE.BIN» — Корзина: папкой проектов могут выбрать и целый диск
    low.starts_with(['.', '$']) || SKIP_DIRS.contains(&low.as_str()) || low.ends_with("-backups") || low.ends_with(".egg-info") || low.starts_with("cmake-build")
}

/// Лежит ли `rel` в папке, которую создала сборка. Имя «bin» или «dist» ещё ничего не значит — смотрим, что рядом
pub fn built(root: &Path, rel: &Path) -> bool {
    let mut dir = root.to_path_buf();
    for c in rel.components() {
        let name = c.as_os_str().to_string_lossy();
        if code::maybe_output(&name) && Listing::read(&dir).is_some_and(|l| !l.dirs.iter().any(|d| d.0 == name) && dir.join(&*name).is_dir()) {
            return true;
        }
        dir.push(c);
    }
    false
}

/// Чужие библиотеки и собранное — строками для .gitignore: это скачают или соберут заново, на GitHub ему не место
pub fn made_dirs(root: &Path) -> BTreeSet<String> {
    // «build» и «target» бывают и своими папками: считаем их сборкой, только если рядом есть что собирать
    const BUILDERS: &[&str] = &[
        "cmakelists.txt", "makefile", "package.json", "cargo.toml", "build.gradle", "build.gradle.kts", "pom.xml", "setup.py", "pyproject.toml", "platformio.ini", "pubspec.yaml",
    ];
    let (mut made, mut own) = (Vec::new(), HashSet::new());
    let mut todo = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = todo.pop() {
        let (Some(l), Ok(all)) = (Listing::read(&dir), std::fs::read_dir(&dir)) else { continue };
        for e in all.flatten().filter(|e| e.path().is_dir()) {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().to_lowercase());
            let hidden = !l.dirs.iter().any(|d| d.1 == path);
            let rebuilt = match name.as_str() {
                "build" | "target" => BUILDERS.iter().any(|m| l.has(m)),
                _ => hidden && !name.starts_with(['.', '$']) && !name.ends_with("_files") || path.join("pyvenv.cfg").is_file() || path.join("conda-meta").is_dir(),
            };
            if rebuilt {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                made.push((name, e.file_name().to_string_lossy().to_string(), rel));
            } else if !name.starts_with('.') {
                own.insert(name);
                if !hidden && depth < MAX_DEPTH {
                    todo.push((path, depth + 1));
                }
            }
        }
    }
    // своей папки с таким именем нет — хватит одной строки на весь проект
    made.into_iter().map(|(low, name, rel)| if own.contains(&low) { format!("/{rel}/") } else { format!("{name}/") }).collect()
}

/// `_старое`, archive_v2, backup… — то, что отложили
pub fn old_dir(name: &str) -> bool {
    name.starts_with('_')
        || crate::search::norm(name).split(' ').next().is_some_and(|w| {
            matches!(w, "archive" | "archives" | "backup" | "backups" | "old" | "staroe" | "starye" | "arhiv" | "архив" | "старое" | "старые" | "бэкап")
        })
}

/// Полки внутри одного проекта: модели в cad, выгрузка в export… Сами по себе проектом не бывают.
/// Здесь слова, из которых складываются их названия: «3D модели», «01_Чертежи», «Файлы для печати»
const PART_WORDS: &[&str] = &[
    "cad", "export", "exports", "stl", "step", "stp", "3mf", "dxf", "gcode", "3d", "model", "models", "parts", "kompas", "blender", "render",
    "renders", "drawing", "drawings", "fabrication", "print", "prints", "pechat", "mechanical", "hardware", "firmware", "software", "src",
    "source", "code", "gerber", "gerbers", "bom", "pcb", "schematic", "schematics", "kicad", "altium", "proteus", "datasheet", "datasheets",
    "doc", "docs", "documents", "documentation", "photo", "photos", "image", "images", "pictures", "design", "release", "releases", "assets",
    "files", "чертежи", "модели", "детали", "экспорт", "печать", "печати", "для", "документы", "документация", "даташиты", "фото", "картинки",
    "рендеры", "прошивка", "прошивки", "код", "исходники", "плата", "платы", "схема", "схемы", "файлы", "источники", "литература",
    "рисунки", "references", "figures",
];
/// А это части одной работы, только пока файлы лежат прямо в них: «Готово / Иванов» и «Готово / Петров» — уже разные заказы
const STAGE_WORDS: &[&str] = &[
    "материалы", "приложения", "черновики", "черновик", "готово", "готовое", "сдано", "данные", "сканы", "видео", "звук", "музыка",
    "монтаж", "materials", "drafts", "scans", "final", "video", "videos", "footage", "audio", "music", "sounds", "raw", "jpg", "jpeg", "png",
    "кадры", "отбор", "обработка", "ретушь", "аудио", "графика", "текстуры", "textures", "stems", "samples",
];

pub fn part_dir(name: &str) -> bool {
    made_of(name, PART_WORDS)
}

pub fn stage_dir(name: &str) -> bool {
    made_of(name, STAGE_WORDS)
}

fn made_of(name: &str, list: &[&str]) -> bool {
    let name = crate::search::norm(name);
    let mut words = name.split(' ').skip_while(|w| w.chars().all(|c| c.is_ascii_digit())).peekable();
    words.peek().is_some() && words.all(|w| list.contains(&w))
}

/// Одна папка, прочитанная за один проход: свои файлы и папки, без того, что создала сборка
pub struct Listing {
    dir: PathBuf,
    pub files: Vec<Item>,
    pub dirs: Vec<(String, PathBuf)>,
    git: bool,
    /// рядом `Assets` и `ProjectSettings`
    unity: bool,
}

pub struct Item {
    pub name: String,
    low: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
    created: Option<SystemTime>,
    /// лежит только в облаке: внутрь не заглядываем, это скачало бы файл
    pub cloud: bool,
}

impl Listing {
    pub fn read(dir: &Path) -> Option<Self> {
        let mut l = Listing { dir: dir.to_path_buf(), files: Vec::new(), dirs: Vec::new(), git: false, unity: false };
        for e in std::fs::read_dir(dir).ok()?.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            // на Windows сведения о файле приходят вместе со списком — отдельного обращения к диску нет
            let Ok(md) = e.metadata() else { continue };
            if name.eq_ignore_ascii_case(".git") {
                l.git = true; // у подмодуля .git — файл
            } else if md.is_dir() {
                if !skip_dir(&name) {
                    l.dirs.push((name, e.path()));
                }
            } else {
                l.files.push(Item {
                    low: name.to_lowercase(),
                    name,
                    path: e.path(),
                    size: md.len(),
                    modified: md.modified().ok(),
                    created: md.created().ok(),
                    cloud: crate::safe::online_only(&md),
                });
            }
        }
        // окружение Python или Conda, кэш: внутри только чужое, как бы папка ни называлась
        if l.has("pyvenv.cfg") || l.has("cachedir.tag") || l.has_dir("conda-meta") {
            l.files.clear();
            l.dirs.clear();
            return Some(l);
        }
        l.unity = l.has_dir("assets") && l.has_dir("projectsettings");
        let near = |mark: &str| match mark.strip_prefix('*') {
            Some(ext) => l.files.iter().any(|f| f.low.ends_with(ext)),
            None => l.has(mark) || l.has_dir(mark),
        };
        let built: Vec<bool> = l.dirs.iter().map(|d| code::output(&d.0, near)).collect();
        let mut built = built.into_iter();
        l.dirs.retain(|_| !built.next().unwrap_or(false));
        l.dirs.sort();
        Some(l)
    }

    fn has(&self, name: &str) -> bool {
        self.files.iter().any(|f| f.low == name)
    }

    fn has_dir(&self, name: &str) -> bool {
        self.dirs.iter().any(|d| d.0.eq_ignore_ascii_case(name))
    }
}

impl Item {
    fn kind(&self) -> Option<&'static str> {
        let k = file_kind(&self.low)?;
        if !self.cloud && stranger(&self.low, &self.path) {
            return None;
        }
        // «~$паспорт.docx» — временный файл Word
        (!self.low.starts_with("~$")).then_some(k)
    }

    fn language(&self) -> Option<&'static str> {
        code::language(&self.low)
    }
}

/// Расширение то же, а файл другой: .obj компилятора — не модель, .fig из MATLAB — график, а не макет, .nc — бывает и данными NetCDF
fn stranger(low: &str, p: &Path) -> bool {
    use std::io::Read;
    let Some(ext) = low.rsplit_once('.').map(|x| x.1).filter(|e| ["obj", "fig", "nc"].contains(e)) else { return false };
    let mut head = [0u8; 16];
    let n = std::fs::File::open(p).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    let head = &head[..n];
    match ext {
        "obj" => head.is_empty() || head[0] == 0x80 || head.iter().any(|b| !matches!(b, 9 | 10 | 13 | 0x20..=0x7E | 0x80..)),
        "fig" => head.starts_with(b"MATLAB"),
        _ => head.starts_with(b"CDF") || head.starts_with(b"\x89HDF"),
    }
}

/// Чем занят проект, судя по характерным файлам в папке (код и платы)
fn code_kinds(l: &Listing) -> (Vec<&'static str>, Option<PathBuf>) {
    let mut kinds = Vec::new();
    // sdkconfig часто не хранят в git — тогда узнаём ESP-IDF по корневому CMakeLists.txt
    let idf_cmake = || {
        l.files
            .iter()
            .find(|f| f.low == "cmakelists.txt" && !f.cloud)
            .and_then(|f| std::fs::read_to_string(&f.path).ok())
            .is_some_and(|t| t.contains("IDF_PATH") && t.contains("project.cmake"))
    };
    if l.has("sdkconfig") || l.has("sdkconfig.defaults") || l.has("idf_component.yml") || idf_cmake() {
        kinds.push("ESP-IDF");
    }
    let kicad = l.files.iter().find(|f| f.low.ends_with(".kicad_pro")).map(|f| f.path.clone());
    if kicad.is_some() {
        kinds.push("KiCad");
    }
    if l.unity {
        kinds.push("Unity");
    }
    for (mark, kind) in MARKS {
        let found = match mark.strip_prefix('*') {
            Some(ext) => l.files.iter().any(|f| f.low.ends_with(ext)),
            None => l.has(mark),
        };
        if found && !kinds.contains(kind) {
            kinds.push(kind);
        }
    }
    if l.unity {
        kinds.retain(|k| *k != "C#"); // файл .csproj Unity создаёт сама
    }
    (kinds, kicad)
}

/// Что лежит прямо в папке: (типы, проект KiCad, есть ли код/плата/git, а не просто файлы)
fn detect(l: &Listing) -> (Vec<&'static str>, Option<PathBuf>, bool) {
    let (mut kinds, kicad) = code_kinds(l);
    if l.has("makefile") && kinds.is_empty() {
        kinds.push("Make");
    }
    let code = !kinds.is_empty();
    // папки с моделями, PDF, макетами и т.п. — тоже «проекты» (коллекции файлов)
    let mut media: BTreeMap<&'static str, usize> = BTreeMap::new();
    for k in l.files.iter().filter_map(Item::kind) {
        if is_media(k) {
            *media.entry(k).or_default() += 1;
        }
        if !kinds.contains(&k) && (code || !weak_kind(k)) {
            kinds.push(k);
        }
    }
    if kinds.is_empty() && l.files.iter().any(|f| f.language().is_some()) {
        kinds.push(CODE);
    }
    let (notes, shots) = (l.files.iter().filter(|f| is_note(&f.low)).count(), media.values().sum::<usize>());
    if kinds.is_empty() && shots >= 3 && shots > notes {
        kinds.extend(media.iter().max_by_key(|m| *m.1).map(|m| *m.0)); // папка с фото, роликами или записями
    }
    if kinds.is_empty() && notes > 0 {
        kinds.push("Docs"); // конспекты и заметки в .txt и .md
    }
    if l.git {
        kinds.push("git");
    }
    (kinds, kicad, code || l.git)
}

pub fn read_meta(dir: &Path) -> Option<Meta> {
    let s = std::fs::read_to_string(dir.join(META_FILE)).ok()?;
    toml::from_str(&s).ok()
}

pub fn write_meta(dir: &Path, meta: &Meta) -> Result<(), String> {
    crate::safe::save_toml(&dir.join(META_FILE), meta, "")
}

/// Ищет проекты под корнем. Папка считается проектом, если в ней есть .verstak.toml или характерные
/// файлы (ESP-IDF, KiCad, модели…), либо если они разложены по её папкам cad/, export/, hardware/…
/// Внутрь найденного проекта не спускаемся.
pub fn scan(root: &Path, max_depth: usize) -> Vec<Project> {
    let mut out = Vec::new();
    if let Some(l) = Listing::read(root) {
        walk(root, &l, 0, max_depth, &mut out);
        // файлы прямо в папке проектов — отдельной строкой, как и файлы прямо в папке группы
        if l.files.iter().any(|f| f.language().is_some() || f.kind().is_some_and(|k| !weak_kind(k))) {
            let (kinds, kicad, _) = detect(&l);
            let mut p = make_project(root, l, None, kinds, kicad, false);
            p.holds_projects = true;
            out.push(p);
        }
    }
    settle_times(&mut out);
    tell_apart(&mut out);
    out.sort_by_key(|p| std::cmp::Reverse(p.modified));
    out
}

/// Одинаковые названия (версии прошивки в соседних папках, копия проекта) в списке не различить — добавляем папку
fn tell_apart(all: &mut [Project]) {
    let mut same: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, p) in all.iter().enumerate() {
        same.entry(p.name.to_lowercase()).or_default().push(i);
    }
    for ids in same.into_values().filter(|v| v.len() > 1) {
        // путь до проекта; его собственная папка нужна, только если названа иначе
        let paths: Vec<Vec<String>> = ids
            .iter()
            .map(|&i| {
                let mut dirs: Vec<String> = all[i].rel.split(" / ").map(String::from).collect();
                if dirs.len() > 1 && dirs.last() == Some(&all[i].name) {
                    dirs.pop();
                }
                dirs
            })
            .collect();
        let short = paths.iter().map(|p| p.last()).collect::<HashSet<_>>().len() == paths.len();
        for (dirs, i) in paths.iter().zip(ids) {
            all[i].twin = if short { dirs.last().cloned().unwrap_or_default() } else { dirs.join(" / ") };
        }
    }
}

fn walk(root: &Path, dir: &Listing, depth: usize, max_depth: usize, out: &mut Vec<Project>) {
    for (name, path) in &dir.dirs {
        // _Installers, _to_review и т.п. — служебные, проекты в них не ищем
        if name.starts_with('_') {
            continue;
        }
        let Some(l) = Listing::read(path) else { continue };
        let meta = if l.has(META_FILE) { read_meta(path) } else { None };
        let (kinds, kicad, code) = detect(&l);
        let deeper = depth + 1 < max_depth;
        // проект = есть наш файл метаданных или любой характерный признак (включая .git).
        // Папку-группу (первый уровень) случайно брошенный в неё файл проектом не делает
        if meta.is_some() || code || (!kinds.is_empty() && (depth > 0 || !deeper)) {
            let marked = meta.is_some() || code;
            out.push(Project { marked, ..make_project(root, l, meta, kinds, kicad, true) });
            continue;
        }
        if !deeper {
            // проекты ищем до этой глубины, но файлы лежат и глубже: «Работа / 2026 / Заказчик / Корпус / чертежи»
            if !l.dirs.is_empty() {
                let p = make_project(root, l, None, kinds, kicad, true);
                if !p.kinds.is_empty() {
                    out.push(p);
                }
            }
            continue;
        }
        let mut inner = Vec::new();
        walk(root, &l, depth + 1, max_depth, &mut inner);
        let numbered = depth == 0 && name.starts_with(|c: char| c.is_ascii_digit());
        // верхняя из папок, в которых лежит проект
        let first = |p: &Project| p.path.strip_prefix(path).ok().and_then(|r| Some(r.components().next()?.as_os_str().to_string_lossy().to_string())).unwrap_or_default();
        // внутри только части одного целого: «Источники» и «Рисунки» у курсовой, src и tests у программы
        let part = |p: &Project| {
            let dir = first(p);
            !p.has_meta && (code::part(&dir) || part_dir(&dir) || stage_dir(&dir) && p.path.parent() == Some(path.as_path()))
        };
        let parts = !inner.is_empty() && inner.iter().all(part);
        // исходники прямо в папке или в её src, а рядом нет других проектов: это одна программа, хоть файла проекта в ней и нет
        let codes = |p: &Project| p.kinds.first().is_some_and(|k| code::is(k));
        let program = kinds.contains(&CODE) || inner.iter().any(|p| codes(p) && code::heart(&first(p)));
        if !numbered && (parts || program && inner.iter().all(|p| !p.marked && (codes(p) || part(p)))) {
            out.push(make_project(root, l, None, kinds, kicad, true));
            continue;
        }
        if !kinds.is_empty() {
            // файлы прямо в папке группы: показываем их отдельной строкой, а проекты группы — как обычно
            let whole = inner.is_empty();
            let mut p = make_project(root, l, None, kinds, kicad, whole);
            p.holds_projects = !whole;
            out.push(p);
            out.append(&mut inner);
            continue;
        }
        // cad/ и export/ рядом — это полки одного проекта, а не два проекта «cad» и «export»
        let shelf = |p: &Project| part_dir(&first(p));
        let own = |p: &Project| p.has_meta || p.kinds.iter().any(|k| matches!(*k, "KiCad" | "Proteus" | "git") || code::is_tool(k));
        if !numbered && inner.iter().any(shelf) && inner.iter().all(|p| shelf(p) && !p.has_meta || !own(p)) {
            out.push(make_project(root, l, None, kinds, kicad, true));
        } else {
            // картинки и звуки из assets рядом с проектами — общие материалы, а не ещё один проект
            let shared = |p: &Project| {
                !p.marked && p.path.parent() == Some(path.as_path()) && code::part(&first(p)) && p.kinds.iter().all(|k| is_media(k) || *k == "Музыка")
            };
            if !inner.iter().all(shared) {
                inner.retain(|p| !shared(p));
            }
            out.append(&mut inner);
        }
    }
}

const MAX_DEPTH: usize = 5;
/// Исходники лежат и глубже: app/src/main/java/ru/имя/приложение/ui
const CODE_DEPTH: usize = 9;
/// Сколько файлов держать в списке одного проекта и сколько записей каталога читать
const MAX_FILES: usize = 3000;
const MAX_SEEN: usize = 20_000;
/// Сколько последних исходников помнить: остальные находит поиск
const MAX_CODE: usize = 300;

fn hour(t: SystemTime) -> u64 {
    t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() / 3600).unwrap_or(0)
}

fn later(a: &mut Option<SystemTime>, b: Option<SystemTime>) {
    if b > *a {
        *a = b;
    }
}

/// Папки файла внутри проекта: «export / печать / рамка.stl» → «export / печать»
fn dirs_key(rel: &str) -> Key {
    Key::new(rel.rsplit_once(" / ").map_or("", |r| r.0))
}

/// `deep` — вместе с вложенными папками
fn make_project(root: &Path, l: Listing, meta: Option<Meta>, mut kinds: Vec<&'static str>, mut kicad_pro: Option<PathBuf>, deep: bool) -> Project {
    let dir = l.dir.clone();
    let parts: Vec<String> = dir
        .strip_prefix(root)
        .unwrap_or(&dir)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    // папка первого уровня: если внутри неё есть проекты, она сама — группа
    let group = if parts.len() > 1 || !deep { parts.first().cloned().unwrap_or_default() } else { String::new() };
    let folder = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().to_string()); // у «D:\» имени нет
    let has_meta = meta.is_some();
    let meta = meta.unwrap_or_default();
    let name = if meta.name.is_empty() { folder.clone() } else { meta.name.clone() };
    let rel = parts.join(" / ");
    let about = format!("{rel} {name} {} {}", meta.client, meta.mcu);
    let mut p = Project {
        key: Key::new(&if name == folder { name.clone() } else { format!("{name} {folder}") }),
        ctx: Key::default(),
        path: dir.clone(),
        rel,
        group,
        name,
        kinds: Vec::new(),
        meta,
        has_meta,
        modified: None,
        kicad_pro: None,
        readme: l.files.iter().find(|f| f.low == "readme.md").map(|f| f.path.clone()),
        files: Vec::new(),
        code: Vec::new(),
        sources: 0,
        marked: false,
        twin: String::new(),
        holds_projects: false,
        births: HashMap::new(),
    };

    // сначала обычные папки, «старое» — в конце: если упрёмся в предел, потеряется именно оно
    let mut todo = VecDeque::from([(l, 0usize, false)]);
    let mut later_dirs: Vec<(PathBuf, usize)> = Vec::new();
    let mut seen = 0usize;
    let mut media: HashMap<&'static str, usize> = HashMap::new();
    let mut langs: HashMap<&'static str, usize> = HashMap::new();
    let mut sources: Vec<Item> = Vec::new();
    let mut notes: Vec<(Item, bool)> = Vec::new();
    let entry = |f: Item, kind: &'static str, extra: &str, old: bool| {
        let rel = f.path.strip_prefix(&dir).map(|r| r.to_string_lossy().replace(['\\', '/'], " / ")).unwrap_or_else(|_| f.name.clone());
        Arc::new(FileEntry {
            key: Key::new(&f.name),
            dirs: dirs_key(&rel),
            ctx: Key::new(&format!("{about} {rel} {kind} {extra}")),
            path: f.path,
            rel,
            kind,
            size: f.size,
            at: f.modified,
            old,
            behind: false,
            created: f.created,
        })
    };
    loop {
        let Some((l, depth, old)) = todo.pop_front() else {
            let Some((d, depth)) = later_dirs.pop() else { break };
            if let Some(l) = Listing::read(&d) {
                todo.push_back((l, depth, true));
            }
            continue;
        };
        seen += l.files.len() + l.dirs.len();
        if (1..=3).contains(&depth) && !old {
            let (k, pro) = code_kinds(&l);
            for k in k {
                if !kinds.contains(&k) {
                    kinds.push(k);
                }
            }
            kicad_pro = kicad_pro.or(pro);
        }
        for f in l.files {
            let lang = f.language();
            if !old {
                if let Some(lang) = lang {
                    *langs.entry(lang).or_default() += 1;
                }
                later(&mut p.modified, f.modified);
                if let Some(c) = f.created {
                    let b = p.births.entry(hour(c)).or_insert(c);
                    *b = (*b).max(c);
                }
            }
            if lang.is_some() {
                if !old {
                    sources.push(f);
                }
                continue;
            }
            if p.files.len() >= MAX_FILES || depth > MAX_DEPTH {
                continue;
            }
            let Some(kind) = f.kind() else {
                if is_note(&f.low) {
                    notes.push((f, old));
                }
                continue;
            };
            if !old {
                let same = media.entry(kind).or_default();
                *same += 1;
                if !kinds.contains(&kind) && (!weak_kind(kind) || is_media(kind) && *same >= 3) {
                    kinds.push(kind);
                }
            }
            p.files.push(entry(f, kind, "", old));
        }
        // глубже пятого уровня — только в проектах с кодом
        let max = if langs.is_empty() && !kinds.iter().any(|k| code::is(k)) { MAX_DEPTH } else { CODE_DEPTH };
        if deep && depth < max && seen < MAX_SEEN {
            for (name, d) in l.dirs {
                if old || old_dir(&name) {
                    later_dirs.push((d, depth + 1));
                } else if let Some(l) = Listing::read(&d) {
                    todo.push_back((l, depth + 1, false));
                }
            }
        }
    }
    // чем ещё занят проект: страница или скрипт рядом с моделями сборкой кода его не делают.
    // А главная страница со стилями — уже сайт, даже если рядом макет или прайс в PDF
    let site = sources.iter().any(|f| matches!(f.low.as_str(), "index.html" | "index.htm")) && sources.iter().any(|f| f.low.ends_with(".css"));
    let strong = !site && kinds.iter().any(|k| !weak_kind(k) && !code::is(k) && *k != "git");
    let lang = code::main_language(&langs, strong);
    if kinds.contains(&"Make") && lang.is_some() {
        kinds.retain(|k| *k != "Make"); // язык понятнее, чем название сборщика
    }
    if kinds.iter().any(|k| code::is_tool(k)) {
        // среда известна: ESP-IDF, Arduino… Скрипты на другом языке при ней — вспомогательные
        kinds.retain(|k| !code::is(k) || code::is_tool(k));
    } else if !kinds.iter().any(|k| code::is(k) && *k != CODE) {
        match (kinds.iter().position(|k| *k == CODE), lang) {
            (Some(i), Some(l)) => kinds[i] = l,
            (None, Some(l)) => kinds.push(l),
            _ => {}
        }
    } else {
        kinds.retain(|k| *k != CODE);
    }
    // конспекты и заметки: в проекте с кодом .txt и .md — его служебные файлы
    if !kinds.iter().any(|k| code::is(k)) {
        if notes.iter().any(|n| !n.1) && !kinds.contains(&"Docs") {
            kinds.push("Docs");
        }
        p.files.extend(notes.into_iter().map(|(f, old)| entry(f, "Docs", "", old)));
    }
    p.sources = sources.len();
    sources.sort_by_key(|f| std::cmp::Reverse(f.modified));
    sources.truncate(MAX_CODE);
    p.code = sources
        .into_iter()
        .map(|f| {
            let lang = f.language().unwrap_or(CODE);
            entry(f, CODE, lang, false)
        })
        .collect();
    let models = crate::kompas::Models::of(p.files.iter().filter(|f| !f.old).map(|f| f.path.as_path()));
    for f in p.files.iter_mut().filter(|f| !f.old && crate::slicer::accepts(&f.path) && models.newer(&f.path).is_some()) {
        Arc::make_mut(f).behind = true;
    }
    // сначала по типу (модели, PDF, макеты…), внутри — по имени
    let ord = |k: &str| KIND_ORDER.iter().position(|x| *x == k).unwrap_or(99);
    p.files.sort_by_cached_key(|f| (f.old, ord(f.kind), f.rel.to_lowercase()));
    // первым — то, чем проект занят: плата с даташитами это плата, а не папка с документами,
    // обложка у ролика и логотип у программы — ещё не макет
    let extra = kinds.contains(&"Монтаж") || kinds.iter().any(|k| code::is(k)) && p.sources >= media.get("Макет").copied().unwrap_or(0);
    kinds.sort_by_key(|k| weak_kind(k) || matches!(*k, "PDF" | "Docs" | "DWG" | "git") || *k == "Макет" && extra);
    p.ctx = Key::new(&format!("{about} {}", kinds.join(" ")));
    p.kinds = kinds;
    p.kicad_pro = kicad_pro;
    p
}

/// Когда файл «появился»: копия из другой папки хранит старую дату изменения, зато дата создания — новая.
/// Но после переноса на новый диск «новыми» становятся все файлы сразу — такую дату создания не берём.
fn settle_times(projects: &mut [Project]) {
    let mut hours: BTreeMap<u64, HashSet<usize>> = BTreeMap::new();
    for (i, p) in projects.iter().enumerate() {
        for h in p.births.keys() {
            hours.entry(*h).or_default().insert(i);
        }
    }
    let many = (projects.len() * 2 / 5).max(5);
    let bulk = bulk_hours(&hours, many);
    let limit = SystemTime::now() + Duration::from_secs(300);
    for p in projects {
        let sane = |t: Option<SystemTime>| t.filter(|t| *t <= limit); // «файлы из будущего» не держим наверху
        let born = |t: Option<SystemTime>| sane(t).filter(|t| !bulk.contains(&hour(*t)));
        p.modified = sane(p.modified).max(p.births.values().map(|t| born(Some(*t))).max().flatten());
        for f in p.files.iter_mut().chain(&mut p.code).map(Arc::make_mut) {
            f.at = sane(f.at).max(born(f.created));
        }
        p.births = HashMap::new();
    }
}

/// Перенесённое хранит старые даты, но здесь оно появилось только что. `moves` — что и когда перенесли, пока Верстак работал
pub fn apply_moves(projects: &mut [Project], moves: &HashMap<PathBuf, SystemTime>) {
    for (path, at) in moves {
        // перенесли или переименовали целую группу — это ещё не новость о каждом её проекте
        if projects.iter().filter(|p| p.path.starts_with(path)).count() > 3 {
            continue;
        }
        for p in projects.iter_mut() {
            if !p.path.starts_with(path) && !path.starts_with(&p.path) {
                continue;
            }
            for f in p.files.iter_mut().chain(&mut p.code).filter(|f| !f.old && f.path.starts_with(path)) {
                later(&mut Arc::make_mut(f).at, Some(*at));
                later(&mut p.modified, Some(*at));
            }
        }
    }
    projects.sort_by_key(|p| std::cmp::Reverse(p.modified));
}

/// Часы массового переноса: подряд идущие часы, за которые появились файлы сразу в `many` проектах
fn bulk_hours(hours: &BTreeMap<u64, HashSet<usize>>, many: usize) -> HashSet<u64> {
    let mut out = HashSet::new();
    let mut run: Vec<u64> = Vec::new();
    let mut who: HashSet<usize> = HashSet::new();
    for (h, set) in hours {
        if run.last().is_some_and(|l| l + 1 != *h) {
            if who.len() >= many {
                out.extend(run.iter());
            }
            run.clear();
            who.clear();
        }
        run.push(*h);
        who.extend(set);
    }
    if who.len() >= many {
        out.extend(run);
    }
    out
}

/// Файлы вне папки проектов: «Загрузки», «Рабочий стол» — сами файлы и папки на один уровень вглубь
pub fn scan_place(dir: &Path, name: &str, skip: &Path) -> Option<Project> {
    let mut l = Listing::read(dir)?;
    let sub: Vec<PathBuf> = l.dirs.drain(..).map(|(_, p)| p).filter(|p| !skip.starts_with(p)).take(200).collect();
    let mut p = make_project(dir.parent().unwrap_or(dir), l, None, Vec::new(), None, false);
    for l in sub.iter().filter_map(|d| Listing::read(d)) {
        let mut inner = make_project(dir, l, None, Vec::new(), None, false);
        let folder = inner.name.clone();
        for f in inner.files.iter_mut().map(Arc::make_mut) {
            f.rel = format!("{folder} / {}", f.rel);
        }
        p.files.append(&mut inner.files);
    }
    (p.code, p.sources) = (Vec::new(), 0); // скачанный чужой код — не то, с чем работают
    p.name = name.to_string();
    p.rel = name.to_string();
    p.group = String::new();
    // разом скопированные старые загрузки — не новые
    let mut hours: BTreeMap<u64, HashSet<usize>> = BTreeMap::new();
    for (i, f) in p.files.iter().enumerate() {
        if let Some(c) = f.created {
            hours.entry(hour(c)).or_default().insert(i);
        }
    }
    let bulk = bulk_hours(&hours, 100);
    for f in p.files.iter_mut().map(Arc::make_mut) {
        f.at = f.at.max(f.created.filter(|t| !bulk.contains(&hour(*t))));
        f.dirs = dirs_key(&f.rel);
        f.ctx = Key::new(&format!("{name} {} {}", f.rel, f.kind));
    }
    Some(p)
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

/// Без строк таблицы, для которых ничего не вписали: «Клиент —» у своего проекта ни к чему
fn without_empty(text: &str, np: &NewProject) -> String {
    let blank = [("client", &np.client), ("mcu", &np.mcu), ("deadline", &np.deadline)].into_iter().filter(|(_, v)| v.trim().is_empty());
    let marks: Vec<String> = blank.map(|(k, _)| format!("{{{{{k}}}}}")).collect();
    let empty = |l: &str| l.starts_with('|') && marks.iter().any(|m| l.contains(m));
    text.lines().filter(|l| !empty(l)).map(|l| format!("{l}\n")).collect()
}

/// Папка, которую редактор откроет вместе с исходником: верхняя, где начинается код (package.json, platformio.ini…),
/// а если таких файлов нет — весь проект, когда он о коде
pub fn code_root(p: &Project, file: &Path) -> Option<PathBuf> {
    let starts = |d: &Path| Listing::read(d).is_some_and(|l| code_kinds(&l).0.iter().any(|k| code::is(k)));
    let mut dir = p.path.clone();
    let rel = file.parent()?.strip_prefix(&p.path).ok()?;
    for c in std::iter::once(Path::new("").as_os_str()).chain(rel.iter()) {
        if !c.is_empty() {
            dir.push(c);
        }
        if starts(&dir) {
            return Some(dir);
        }
    }
    p.kinds.first().is_some_and(|k| code::is(k)).then(|| p.path.clone())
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
            std::fs::write(dir.join("README.md"), fill(&without_empty(&tpl.readme, np), &vars))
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
        let _ = crate::git::git(&dir, &["init", "-q"], None);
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
        assert_eq!(slug("Robot Cooler v2"), "robot_cooler_v2");
        assert_eq!(slug("Кулер"), "project");
    }

    fn put(root: &Path, rel: &str) -> PathBuf {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "x").unwrap();
        p
    }

    fn rels(v: &[Project]) -> Vec<String> {
        let mut r: Vec<String> = v.iter().map(|p| p.rel.clone()).collect();
        r.sort();
        r
    }

    #[test]
    fn board_with_datasheets_is_a_board() {
        let root = tmp("main_kind");
        for f in ["BOM/bom.csv", "datasheets/esp32.pdf", "hardware/controller.kicad_pro", ".verstak.toml"] {
            put(&root, &format!("01_El/controller/{f}"));
        }
        assert_eq!(scan(&root, 4)[0].kinds, ["KiCad", "Docs", "PDF"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn shelves_of_one_project_are_not_projects() {
        let root = tmp("shelves");
        // как сохраняет КОМПАС: модель в cad/, выгрузка в export/, в корне проекта — ничего
        put(&root, "06_3D_Print/counter_case/cad/case.m3d");
        put(&root, "06_3D_Print/counter_case/export/case.stl");
        put(&root, "06_3D_Print/counter_case/export/pechat/lid.stl");
        put(&root, "06_3D_Print/counter_case/_staroe/case_old.stl");
        // папка-сборник: внутри разные проекты, она сама — не проект
        put(&root, "01_Robot/firmware/v6/sdkconfig");
        put(&root, "01_Robot/firmware/v7/sdkconfig");
        put(&root, "01_Robot/hardware/board/board.kicad_pro");
        let v = scan(&root, 4);
        assert_eq!(rels(&v), ["01_Robot / firmware / v6", "01_Robot / firmware / v7", "01_Robot / hardware / board", "06_3D_Print / counter_case"]);
        let p = v.iter().find(|p| p.name == "counter_case").unwrap();
        assert_eq!(p.kinds, ["3D"], "тип виден, хотя модели лежат в подпапках");
        assert_eq!(p.files.len(), 4);
        assert!(p.files.last().unwrap().old, "_staroe — в конце списка");
        assert_eq!(p.files.iter().find(|f| f.name() == "lid.stl").unwrap().rel, "export / pechat / lid.stl");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn loose_file_does_not_swallow_the_group() {
        let root = tmp("loose");
        put(&root, "06_3D_Print/cup/cup.stl");
        put(&root, "06_3D_Print/box/box.m3d");
        put(&root, "06_3D_Print/quick.stl");
        let v = scan(&root, 4);
        assert_eq!(rels(&v), ["06_3D_Print", "06_3D_Print / box", "06_3D_Print / cup"]);
        let g = v.iter().find(|p| p.rel == "06_3D_Print").unwrap();
        assert_eq!(g.files.len(), 1, "только то, что лежит прямо в папке группы");
        assert_eq!(g.group, "06_3D_Print");
        // статус (а с ним .verstak.toml) превратил бы группу в один большой проект
        assert!(v.iter().all(|p| p.holds_projects == (p.rel == "06_3D_Print")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn old_files_never_crowd_out_new_ones() {
        let root = tmp("crowd");
        for i in 0..400 {
            put(&root, &format!("11_Robot/robot/_staroe/part_{i}.m3d"));
        }
        put(&root, "11_Robot/robot/export/pechat/bracket.stl");
        put(&root, "11_Robot/robot/firmware/main.obj"); // без «v …» это не модель
        std::fs::write(root.join("11_Robot/robot/firmware/main.obj"), b"\x7fELF\x01\x01").unwrap();
        let v = scan(&root, 4);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].files.len(), 401);
        assert_eq!(v[0].files[0].name(), "bracket.stl");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn copied_files_are_new_but_a_mass_move_is_not() {
        use std::os::windows::fs::FileTimesExt;
        let root = tmp("times");
        let now = SystemTime::now();
        let day = Duration::from_secs(86_400);
        let stamp = |p: &Path, modified: SystemTime, created: SystemTime| {
            let f = std::fs::File::options().write(true).open(p).unwrap();
            f.set_times(std::fs::FileTimes::new().set_modified(modified).set_created(created)).unwrap();
        };
        // перенос диска три дня назад: у всех проектов одна дата создания
        for i in 0..8 {
            stamp(&put(&root, &format!("01_Group/p{i}/a.stl")), now - day * (100 + i), now - day * 3);
        }
        // сегодня скопировали старую модель в один из проектов
        stamp(&put(&root, "01_Group/p5/export/b.stl"), now - day * 200, now - Duration::from_secs(60));
        let v = scan(&root, 4);
        assert_eq!(v[0].name, "p5", "проект с только что добавленным файлом — первый");
        assert_eq!(v[1].name, "p0", "остальные — по дате изменения, перенос не в счёт");
        let at = |p: &Project, n: &str| p.files.iter().find(|f| f.name() == n).unwrap().at.unwrap();
        assert!(now.duration_since(at(&v[0], "b.stl")).unwrap() < day);
        assert!(now.duration_since(at(&v[0], "a.stl")).unwrap() > day * 100);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Перенесённая старая деталь — свежая, а перенос целой группы список не перетряхивает
    #[test]
    fn moved_files_are_fresh() {
        use std::os::windows::fs::FileTimesExt;
        let root = tmp("moves");
        let month = SystemTime::now() - Duration::from_secs(30 * 86_400);
        for rel in ["06_Печать/чаша/export/чаша.stl", "06_Печать/чаша/чаша.m3d", "06_Печать/рамка/рамка.stl", "06_Печать/ступица/ступица.stl", "06_Печать/рычаг/рычаг.stl"] {
            let f = root.join(rel);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, "x").unwrap();
            let times = std::fs::FileTimes::new().set_modified(month).set_created(month);
            std::fs::File::options().write(true).open(&f).unwrap().set_times(times).unwrap();
        }
        let now = SystemTime::now();
        let fresh = |moved: &str| -> Vec<String> {
            let mut all = scan(&root, 4);
            apply_moves(&mut all, &HashMap::from([(root.join(moved), now)]));
            let mut out: Vec<String> = all.iter().flat_map(|p| p.files.iter().filter(|f| f.at == Some(now)).map(|f| f.name().to_string())).collect();
            assert_eq!(all[0].modified == Some(now), !out.is_empty(), "проект с новым файлом — первый");
            out.sort();
            out
        };
        assert_eq!(fresh("06_Печать/чаша/export/чаша.stl"), ["чаша.stl"]);
        assert_eq!(fresh("06_Печать/чаша"), ["чаша.m3d", "чаша.stl"]);
        assert!(fresh("06_Печать").is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Так раскладывают папки другие люди: русские названия, другие программы, большая глубина, файлы без папки
    #[test]
    fn other_peoples_folders() {
        let root = tmp("others");
        for rel in [
            "Робот/3D модели/ramka.stl",
            "Робот/01_Прошивка/main.ino",
            "Робот/Схемы/plata.pdf",
            "Усилитель/Altium/amp.PrjPcb",
            "Усилитель/Файлы для печати/korpus.ipt",
            "Скрипты/parser/main.py",
            "Сайт/package.json",
            "Работа/2026/Заказчик/Корпус/чертежи/list.dwg",
            "detal.sldprt",
            "arhiv.zip",
        ] {
            put(&root, rel);
        }
        let v = scan(&root, 4);
        let p = |rel: &str| v.iter().find(|p| p.rel == rel).unwrap_or_else(|| panic!("нет «{rel}»: {:?}", rels(&v)));
        assert_eq!(rels(&v), ["", "Работа / 2026 / Заказчик / Корпус", "Робот", "Сайт", "Скрипты / parser", "Усилитель"]);
        assert_eq!(p("Робот").kinds, ["Arduino", "3D", "PDF"], "папки проекта — не отдельные проекты");
        assert!(p("Усилитель").files.len() == 2 && p("Усилитель").kinds.contains(&"Плата"));
        assert_eq!(p("Скрипты / parser").kinds, ["Python"]);
        assert_eq!(p("Работа / 2026 / Заказчик / Корпус").files.len(), 1, "глубокие папки не теряются");
        let loose = p("");
        assert!(loose.holds_projects && loose.files.len() == 2 && !loose.name.is_empty(), "файлы прямо в папке проектов");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn shelf_names_by_words() {
        for yes in ["cad", "Export", "3D модели", "01_Чертежи", "Файлы для печати", "STL files", "Gerber"] {
            assert!(part_dir(yes), "{yes}");
        }
        for no in ["Робот", "Модель 2", "Плата усилителя", "2026", "kicad_pcb_v2", "2 сем"] {
            assert!(!part_dir(no), "{no}");
        }
        for skip in ["$RECYCLE.BIN", "System Volume Information", ".git", "Build", "робот-backups"] {
            assert!(skip_dir(skip), "{skip}");
        }
        assert!(!skip_dir("Робот $100"));
    }

    #[test]
    fn same_names_are_told_apart() {
        let root = tmp("twins");
        for rel in ["01_Meteo/firmware/v2/probe/main.stl", "01_Meteo/firmware/v3/probe/main.stl", "02_A/plata/export/a.stl", "03_B/plata/export/a.stl", "02_A/odna/a.stl"] {
            put(&root, rel);
        }
        let mut v: Vec<String> = scan(&root, 4).iter().map(|p| p.title()).collect();
        v.sort();
        assert_eq!(v, ["odna", "plata · 02_A", "plata · 03_B", "probe · v2", "probe · v3"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Папку «Загрузки» могли сделать целым диском — у неё нет ни имени, ни папки над ней
    #[test]
    fn drive_root_is_a_place_too() {
        let l = Listing { dir: PathBuf::from("Q:\\"), files: Vec::new(), dirs: Vec::new(), git: false, unity: false };
        assert_eq!(make_project(Path::new("Q:\\"), l, None, Vec::new(), None, false).group, "");
    }

    #[test]
    fn create_from_every_template_and_scan() {
        let root = tmp("create");
        let (tpls, errs) = crate::templates::load_all(&root.join("no_such_dir"));
        assert!(!errs.is_empty()); // папки нет -> встроенные
        for (i, t) in tpls.iter().enumerate() {
            let np = NewProject {
                name: format!("Test Proj {i}"),
                group: "01_Robot".into(),
                client: "Robot".into(),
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
        let of = |id: &str| tpls.iter().position(|t| t.id == id).unwrap();
        let n = of("esp32-device");
        let esp = root.join(format!("01_Robot/2026-12_Test_Proj_{n}"));
        assert!(esp.join("firmware/main/main.c").exists());
        assert!(esp.join(format!("hardware/test_proj_{n}.kicad_pro")).exists());
        let cm = std::fs::read_to_string(esp.join("firmware/CMakeLists.txt")).unwrap();
        assert!(cm.contains(&format!("project(test_proj_{n})")));
        // Arduino IDE открывает только скетч, который лежит в папке с тем же именем
        let n = of("arduino");
        assert!(root.join(format!("01_Robot/2026-12_Test_Proj_{n}/test_proj_{n}/test_proj_{n}.ino")).exists());
        // ничего не вписали — пустых строк «Клиент» и «Срок» в README нет
        let np = NewProject { name: "Свой".into(), ..Default::default() };
        let own = create(&root, &np, &tpls[of("device")], false, "2026-12-14").unwrap();
        let readme = std::fs::read_to_string(own.join("README.md")).unwrap();
        assert!(!readme.contains("Клиент") && !readme.contains("—  |") && readme.contains("| Создан | 2026-12-14 |"), "{readme}");

        // «чужие» проекты без .verstak.toml
        let idf = root.join("02_Other/weather_station");
        std::fs::create_dir_all(idf.join("build/deep")).unwrap();
        std::fs::write(idf.join("sdkconfig"), "x").unwrap();
        std::fs::write(idf.join("CMakeLists.txt"), "x").unwrap();
        let kicad = root.join("01_Robot/hardware/kicad_pcb_v1");
        std::fs::create_dir_all(&kicad).unwrap();
        std::fs::write(kicad.join("robot_pcb.kicad_pro"), "{}").unwrap();
        std::fs::create_dir_all(root.join("_to_review/junk")).unwrap();
        std::fs::write(root.join("_to_review/junk/a.pdf"), "x").unwrap();
        let models = root.join("06_3D_Print/models");
        std::fs::create_dir_all(models.join("sub")).unwrap();
        std::fs::write(models.join("cup.stl"), "x").unwrap();
        std::fs::write(models.join("sub/part.STEP"), "x").unwrap();
        let corel = root.join("01_Robot/print_design/stickers");
        std::fs::create_dir_all(&corel).unwrap();
        std::fs::write(corel.join("qr.cdr"), "x").unwrap();
        std::fs::write(corel.join("price.pdf"), "x").unwrap();
        let pics = root.join("01_Robot/qr_codes");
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
        assert!(names.iter().any(|n| n == "02_Other / weather_station"), "{names:?}");
        assert!(names.iter().any(|n| n == "01_Robot / hardware / kicad_pcb_v1"), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("junk")), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("firmware")), "не спускаемся внутрь проекта: {names:?}");
        let s = found.iter().find(|p| p.rel.ends_with("weather_station")).unwrap();
        assert_eq!(s.kinds, vec!["ESP-IDF"]);
        assert_eq!(s.group, "02_Other");
        let k = found.iter().find(|p| p.rel.ends_with("kicad_pcb_v1")).unwrap();
        assert!(k.kicad_pro.is_some());
        let m = found.iter().find(|p| p.rel == "06_3D_Print / models").expect("models");
        assert_eq!(m.kinds, vec!["3D"]);
        assert_eq!(m.files.len(), 2, "{:?}", m.files);
        let c = found.iter().find(|p| p.rel.ends_with("stickers")).expect("corel");
        assert!(c.kinds.contains(&"Макет") && c.kinds.contains(&"PDF"));
        assert_eq!(c.files[0].kind, "PDF");
        assert!(!names.iter().any(|n| n.contains("qr_codes")), "2 картинки — ещё не коллекция: {names:?}");
        let e = found.iter().find(|p| p.has_meta && p.meta.template == "esp32-device").unwrap();
        assert!(e.files.iter().any(|f| f.kind == "KiCad"));
        assert_eq!(e.meta.status, Status::Active);
        assert!(e.name.starts_with("Test Proj "));
        let kinds = |id: &str| found.iter().find(|p| p.meta.template == id).unwrap().kinds.clone();
        assert_eq!((kinds("python"), kinds("website"), kinds("arduino")), (vec!["Python"], vec!["Сайт"], vec!["Arduino"]));

        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Тот, кто только пишет код: языки, сборка и чужие библиотеки, глубокие папки
    #[test]
    fn coders_folders() {
        let root = tmp("coder");
        for rel in [
            "shop/requirements.txt",
            "shop/app/cart.py",
            "shop/venv/pyvenv.cfg",
            "shop/venv/Lib/site-packages/numpy/doc/ufunc.pdf",
            "shop/env/pyvenv.cfg", // окружение с другим именем
            "shop/env/Lib/site-packages/pip/logo.png",
            "landing/package.json",
            "landing/src/App.tsx",
            "landing/src/main.tsx",
            "landing/src/style.css",
            "landing/dist/assets/logo.png",
            "landing/node_modules/react/index.js",
            "landing/public/logo.svg",
            "zametki/zametki.sln",
            "zametki/zametki/zametki.csproj",
            "zametki/zametki/Form1.cs",
            "zametki/zametki/bin/Release/net8.0/ref/icon.png",
            "zametki/zametki/obj/project.assets.json",
            "igra/Assets/Scripts/Player.cs",
            "igra/Assets/Models/ship.fbx",
            "igra/ProjectSettings/ProjectVersion.txt",
            "igra/Library/PackageCache/x/doc.pdf",
            "bank/build.gradle",
            "bank/app/src/main/java/ru/ivanov/bank/ui/screens/Login.java",
            "stranica/index.html",
            "stranica/css/style.css",
            "raschet/src/main.py",
            "raschet/tests/test_main.py",
            "raschet/data/table.xlsx",
            "analiz/analiz.ipynb",
            "analiz/data/2026/table.xlsx",
            "calc/kalkulyator/lib/main.dart",
            "Мелочи/parser/main.py",
            "Мелочи/bot/bot.py",
            "bot.py",
        ] {
            put(&root, rel);
        }
        let v = scan(&root, 4);
        let p = |rel: &str| v.iter().find(|p| p.rel == rel).unwrap_or_else(|| panic!("нет «{rel}»: {:?}", rels(&v)));
        assert_eq!(rels(&v), ["", "analiz", "bank", "calc / kalkulyator", "igra", "landing", "raschet", "shop", "stranica", "zametki", "Мелочи / bot", "Мелочи / parser"]);
        assert_eq!(p("shop").kinds, ["Python"]);
        assert_eq!(p("landing").kinds[0], "TypeScript");
        assert_eq!(p("zametki").kinds, ["C#"]);
        assert_eq!(p("igra").kinds[0], "Unity");
        assert_eq!(p("bank").kinds, ["Java"]);
        assert_eq!(p("stranica").kinds, ["Сайт"]);
        let files = |rel: &str| p(rel).files.iter().map(|f| f.rel.clone()).collect::<Vec<_>>();
        assert_eq!(files("shop"), Vec::<String>::new(), "чужие библиотеки — не файлы проекта");
        assert_eq!(files("landing"), ["public / logo.svg"], "собранное — тоже");
        assert_eq!(files("zametki"), Vec::<String>::new());
        assert_eq!(files("igra"), ["Assets / Models / ship.fbx"]);
        let code = |rel: &str| p(rel).code.iter().map(|f| f.name().to_string()).collect::<Vec<_>>();
        assert_eq!(code("shop"), ["cart.py"]);
        assert_eq!((code("bank"), p("landing").sources), (vec!["Login.java".to_string()], 3), "исходники лежат глубоко");
        assert_eq!(p("landing").count(), 4);

        // что редактор откроет вместе с файлом
        let with = |rel: &str, file: &str| code_root(p(rel), &root.join(rel).join(file)).map(|d| d.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"));
        assert_eq!(with("landing", "src/App.tsx").as_deref(), Some("landing"));
        assert_eq!(with("stranica", "css/style.css").as_deref(), Some("stranica"), "проект без особых файлов — целиком");
        put(&root, "robot/cad/arm.stl");
        put(&root, "robot/firmware/platformio.ini");
        put(&root, "robot/firmware/src/main.cpp");
        put(&root, "chashka/export/chashka.stl");
        put(&root, "chashka/export/raschet.py");
        let v = scan(&root, 4);
        let with = |rel: &str, file: &str| code_root(v.iter().find(|p| p.rel == rel).unwrap(), &root.join(rel).join(file)).map(|d| d.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"));
        assert_eq!(with("robot", "firmware/src/main.cpp").as_deref(), Some("robot/firmware"), "прошивка — своя папка внутри устройства");
        assert_eq!(with("chashka", "export/raschet.py"), None, "скрипт рядом с моделью — просто файл");
        put(&root, "robot/firmware/requirements.txt");
        put(&root, "calc2/Makefile");
        put(&root, "calc2/main.c");
        let v = scan(&root, 4);
        let kinds = |rel: &str| v.iter().find(|p| p.rel == rel).unwrap().kinds.clone();
        assert_eq!(kinds("robot"), ["3D", "PlatformIO"], "скрипт при прошивке — не ещё один язык проекта");
        assert_eq!(kinds("calc2"), ["C / C++"]);
        // чего не должно быть на GitHub
        let made = |rel: &str| made_dirs(&root.join(rel)).into_iter().collect::<Vec<_>>();
        assert_eq!(made("landing"), ["dist/", "node_modules/"]);
        assert_eq!(made("shop"), ["env/", "venv/"], "окружение узнаём под любым именем");
        put(&root, "zametki/tools/bin/build.cmd");
        put(&root, "zametki/tools/build/readme.txt");
        assert_eq!(made("zametki"), ["/zametki/bin/", "obj/"], "своя папка bin остаётся, как и build без сборки");
        // правки сборки обновлять список не должны
        assert!(built(&root, Path::new("landing/dist/index.html")) && built(&root, Path::new("zametki/zametki/obj/x.json")));
        assert!(!built(&root, Path::new("landing/src/App.tsx")) && !built(&root, Path::new("chashka/export/chashka.stl")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Видео, музыка и макеты: ролик с его папками — один проект, а горстка роликов — просто папка с видео
    #[test]
    fn films_and_music() {
        let root = tmp("media");
        for rel in [
            "Ролик/Исходники/001.mp4", "Ролик/Монтаж/ролик.prproj", "Ролик/Музыка/тема.mp3", "Ролик/Готово/ролик.mp4", "Песня/песня.flp", "Песня/бас.wav",
            "Дача/1.mov", "Дача/2.mov", "Дача/3.jpg", "Один/видео.mp4", "Сайт/макет.fig",
            "03_Шкатулка/assets/a.mid", "03_Шкатулка/assets/b.mp3", "03_Шкатулка/shkatulka/shkatulka.stl", "04_Звуки/assets/a.mid", "Открытки/images/1.jpg",
            "Открытки/images/2.jpg", "Открытки/images/3.jpg",
        ] {
            put(&root, rel);
        }
        let v = scan(&root, 4);
        // общие материалы рядом с проектами — не проект, но единственное содержимое папки не теряется
        assert_eq!(rels(&v), ["03_Шкатулка / shkatulka", "04_Звуки / assets", "Дача", "Открытки", "Песня", "Ролик", "Сайт"]);
        assert_eq!((file_kind("Экраны.xd"), file_kind("armelf.xd")), (Some("Макет"), None));
        let p = |rel: &str| v.iter().find(|p| p.rel == rel).unwrap();
        assert_eq!((p("Ролик").kinds[0], p("Ролик").files.len()), ("Монтаж", 4));
        assert_eq!((p("Песня").kinds[0], p("Дача").kinds[0], p("Сайт").kinds[0]), ("Музыка", "Видео", "Макет"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Метка проекта — его главное дело, а не первый попавшийся файл
    #[test]
    fn the_main_thing_comes_first() {
        let root = tmp("main");
        for rel in [
            "Свадьба/RAW/001.cr3", "Свадьба/RAW/002.cr3", "Свадьба/RAW/003.cr3", "Свадьба/Готово/001.jpg",
            "Обзор/obzor.prproj", "Обзор/cover.psd", "Обзор/footage/1.mp4",
            "Кофейня/index.html", "Кофейня/style.css", "Кофейня/maket.fig", "Школа/index.html", "Школа/css/style.css", "Школа/прайс.pdf",
            "Бот/bot.py", "Бот/logo.psd", "Логотип/logo.ai", "Логотип/знак.ai", "Логотип/export.jsx",
            "Корпус/korpus.stl", "Корпус/index.html", "Отчёт/отчёт.pdf", "Отчёт/index.html",
            "Подкаст/1.mp3", "Подкаст/2.mp3", "Подкаст/3.mp3", "Подкаст/план.txt",
        ] {
            put(&root, rel);
        }
        let v = scan(&root, 4);
        assert_eq!(rels(&v), ["Бот", "Корпус", "Кофейня", "Логотип", "Обзор", "Отчёт", "Подкаст", "Свадьба", "Школа"], "съёмка с RAW и готовыми снимками — одна работа");
        let first = |rel: &str| v.iter().find(|p| p.rel == rel).unwrap().kinds[0];
        assert_eq!((first("Свадьба"), first("Обзор"), first("Кофейня"), first("Школа")), ("Фото", "Монтаж", "Сайт", "Сайт"));
        assert_eq!((first("Бот"), first("Логотип"), first("Корпус"), first("Отчёт")), ("Python", "Макет", "3D", "PDF"));
        assert_eq!(first("Подкаст"), "Звук", "план выпуска не делает записи документами");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Одно расширение у разных программ: судим по началу файла
    #[test]
    fn same_extension_different_files() {
        let root = tmp("strangers");
        for (rel, text) in [
            ("Расчёт/raschet.m", "x = 1;"), ("Расчёт/график.fig", "MATLAB 5.0 MAT-file"), ("Климат/analiz.py", "x"), ("Климат/данные.nc", "CDF\u{1}"),
            ("Лаба/lab.asm", "x"), ("Лаба/lab.obj", "\u{1}\u{2}"), ("Экран/экран.fig", "fig-kiwi"), ("Табличка/табличка.nc", "G21 G90"), ("Кубик/кубик.obj", "v 0 0 0"),
        ] {
            std::fs::write(put(&root, rel), text).unwrap();
        }
        let v = scan(&root, 4);
        let kinds = |rel: &str| v.iter().find(|p| p.rel == rel).unwrap().kinds.join(" ");
        assert_eq!((kinds("Расчёт"), kinds("Климат"), kinds("Лаба")), ("MATLAB".into(), "Python".into(), "Ассемблер".into()));
        assert_eq!((kinds("Экран"), kinds("Табличка"), kinds("Кубик")), ("Макет".into(), "G-code".into(), "3D".into()));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Конспекты и заметки обычным текстом — тоже проект, но в проекте с кодом .txt и .md — его служебные файлы
    #[test]
    fn plain_text_notes() {
        let root = tmp("notes");
        for rel in ["Конспекты/лекция 1.txt", "Конспекты/лекция 2.md", "bot/main.py", "bot/заметка.txt", "pusto/README.md", "pusto/LICENSE.txt", "Диплом/диплом.docx", "Диплом/план.txt", "Курсовая/курсовая.docx", "Курсовая/Источники/статья.pdf", "Курсовая/Черновики/старый план.docx", "Заказы/Готово/Иванов/счёт.pdf", "Заказы/Готово/Петров/счёт.pdf"] {
            put(&root, rel);
        }
        let v = scan(&root, 4);
        // источники и черновики — часть курсовой, а «Готово» с заказами внутри — просто папка
        assert_eq!(rels(&v), ["bot", "Диплом", "Заказы / Готово / Иванов", "Заказы / Готово / Петров", "Конспекты", "Курсовая"]);
        let p = |rel: &str| v.iter().find(|p| p.rel == rel).unwrap();
        assert_eq!((p("Конспекты").kinds.clone(), p("Конспекты").files.len()), (vec!["Docs"], 2));
        assert_eq!((p("bot").kinds.clone(), p("bot").files.len()), (vec!["Python"], 0));
        assert_eq!(p("Диплом").files.len(), 2);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
