//! Выгрузка всех проектов на флешку (зашифрованные ZIP, AES-256) и загрузка обратно.
//!
//! Устройство копии на флешке:
//!   Verstak-backup_2026-12-16_1232/
//!     КАК_ВОССТАНОВИТЬ.txt        — инструкция (без пароля)
//!     verstak-backup.toml         — опись: дата, части, сколько файлов, завершена ли
//!     Projects_Робот.zip          — по архиву на каждую папку верхнего уровня
//!     Projects_Робот.part2.zip      — если папка больше ~3.9 ГБ (лимит FAT32)
//!     Settings.zip                — настройки Верстака
//! Внутри архивов пути вида «Projects/Робот/...», «Desktop/...», «Verstak/...».
//! Каждый файл зашифрован AES-256 (стандарт WinZip AE-2): открывается Верстаком, 7-Zip, WinRAR.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const MANIFEST: &str = "verstak-backup.toml";
pub const PREFIX: &str = "Verstak-backup_";
/// Часть архива не больше 3.9 ГБ — FAT32 не умеет файлы больше 4 ГБ
const PART_LIMIT: u64 = 3_900_000_000;
const FAT32_FILE_LIMIT: u64 = 4_294_967_295;
pub const MIN_PASSWORD: usize = 8;

/// Папки, которые создаёт только сборка: с таким именем своих файлов не держат
const BUILD_DIRS: &[&str] = &[".pio", "node_modules", "managed_components", "__pycache__", ".gradle", ".dart_tool", "cmake-build-debug", "cmake-build-release", ".vs"];
/// А «build» или «Release» может быть и обычной папкой с нужными файлами. Сборка это, только если рядом
/// лежит файл проекта, который такую папку создаёт (имя целиком или «.расширение»)
const BUILD_NEXT_TO: &[(&[&str], &[&str])] = &[
    (&["target"], &["Cargo.toml", "pom.xml"]),
    (
        &["build"],
        &["CMakeLists.txt", "platformio.ini", "sdkconfig", "Makefile", "build.gradle", "build.gradle.kts", "pubspec.yaml", "package.json", "setup.py", "pyproject.toml", ".ino"],
    ),
    (&["obj", "Debug", "Release"], &[".sln", ".vcxproj", ".csproj", ".cproject", ".uvproj", ".uvprojx", ".ewp"]),
];

/// Папка `name` внутри `dir` пересоздаётся сборкой, копировать её незачем. `beside` — имена файлов рядом с ней
fn is_build_dir(dir: &Path, name: &str, beside: &[String]) -> bool {
    if BUILD_DIRS.iter().any(|b| b.eq_ignore_ascii_case(name)) {
        return true;
    }
    if name.eq_ignore_ascii_case("venv") || name.eq_ignore_ascii_case(".venv") {
        return dir.join(name).join("pyvenv.cfg").is_file();
    }
    BUILD_NEXT_TO.iter().filter(|(names, _)| names.iter().any(|n| n.eq_ignore_ascii_case(name))).any(|(_, files)| {
        beside.iter().any(|f| {
            let f = f.to_lowercase();
            files.iter().map(|m| m.to_lowercase()).any(|m| f == m || (m.starts_with('.') && f.ends_with(&m)))
        })
    })
}

/// Что не так с новым паролем. Только латиница: 7-Zip (запасной способ открыть копию) русские буквы в пароле не принимает
pub fn password_problem(p: &str) -> Option<String> {
    if p.chars().count() < MIN_PASSWORD {
        Some(format!("Пароль — не короче {MIN_PASSWORD} символов"))
    } else if !latin(p) {
        Some("Только латинские буквы, цифры и знаки: пароль с русскими буквами не примет 7-Zip".into())
    } else {
        None
    }
}

/// Пароль, который примет и 7-Zip
pub fn latin(p: &str) -> bool {
    p.chars().all(|c| (' '..='~').contains(&c))
}

/// Мусор, который не нужен в копии
const JUNK_FILES: &[&str] = &["Thumbs.db", "desktop.ini", ".DS_Store"];
/// Служебные файлы запущенного Верстака: первый занят им самим и не читается, последний меняется на ходу
const OWN_FILES: &[&str] = &["instance.lock", "show.req", "crash.now"];
/// Уже сжатые форматы — кладём без сжатия, так быстрее
const STORED_EXT: &[&str] = &[
    "zip", "7z", "rar", "gz", "tgz", "xz", "bz2", "jpg", "jpeg", "png", "webp", "gif", "heic", "mp4", "mkv", "mov", "avi", "mp3", "aac", "ogg", "flac", "m4a", "docx", "xlsx", "pptx", "3mf", "apk", "iso", "exe", "msi", "dll", "pdf",
];

// ------------------------------------------------------------------ диски

#[derive(Clone, Debug)]
pub struct Drive {
    pub mount: PathBuf,
    pub label: String,
    pub fs: String,
    pub free: u64,
    pub total: u64,
    pub removable: bool,
}

impl Drive {
    pub fn fat32(&self) -> bool {
        let f = self.fs.to_ascii_lowercase();
        f == "fat32" || f == "vfat" || f == "fat" || f == "msdos"
    }
    pub fn title(&self) -> String {
        let m = self.mount.display().to_string();
        let name = if self.label.is_empty() { if self.removable { "Флешка".to_string() } else { "Диск".to_string() } } else { self.label.clone() };
        format!("{name} ({m}) · {} · свободно {} из {}", self.fs, human(self.free), human(self.total))
    }
}

/// Диски, куда можно выгрузить: все, кроме системного и того, где лежат проекты. Флешки — первыми.
pub fn drives(exclude: &[&Path]) -> Vec<Drive> {
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else { return Vec::new() };
    let mut out: Vec<Drive> = Vec::new();
    for d in &disks {
        let mount = d.mount_point().to_path_buf();
        let fs = d.file_system().to_string_lossy().to_string();
        let sys = std::env::var("SystemDrive").map(|s| PathBuf::from(format!("{s}\\"))).ok();
        if sys.as_deref() == Some(mount.as_path()) || exclude.iter().any(|e| e.starts_with(&mount) && mount != Path::new("/")) {
            continue;
        }
        // на Linux (для проверки) показываем только смонтированные носители
        if cfg!(not(windows)) && !(mount.starts_with("/media") || mount.starts_with("/mnt") || mount.starts_with("/run/media")) {
            continue;
        }
        if out.iter().any(|x| x.mount == mount) || d.total_space() == 0 {
            continue;
        }
        out.push(Drive { mount, label: d.name().to_string_lossy().to_string(), fs, free: d.available_space(), total: d.total_space(), removable: d.is_removable() });
    }
    // только в отладочной сборке: папка-«флешка» для проверки без настоящего носителя
    #[cfg(debug_assertions)]
    if let Ok(p) = std::env::var("VERSTAK_TEST_DRIVE") {
        out.insert(0, Drive { mount: PathBuf::from(p), label: "ТЕСТ".into(), fs: "FAT32".into(), free: 100_000_000, total: 120_000_000, removable: true });
        return out;
    }
    out.sort_by_key(|d| (!d.removable, d.mount.clone()));
    out
}

pub fn human(b: u64) -> String {
    let f = b as f64;
    if f >= 1e9 {
        format!("{:.1} ГБ", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.0} МБ", f / 1e6)
    } else if f >= 1e3 {
        format!("{:.0} КБ", f / 1e3)
    } else {
        format!("{b} Б")
    }
}

// ------------------------------------------------------------------ что копируем

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Source {
    /// префикс внутри архива: Projects, Desktop, Documents, Downloads, Verstak
    pub key: String,
    pub path: PathBuf,
    /// по архиву на каждую папку верхнего уровня (для проектов) или один архив на всё
    pub split_top: bool,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub src: PathBuf,
    /// путь внутри архива, всегда через «/»; у пустой папки «/» и в конце
    pub name: String,
    pub size: u64,
    /// имя архива (без .zip и номера части)
    pub group: String,
}

impl Entry {
    /// Пустая папка: без .git/refs, например, git не узнаёт свой репозиторий
    fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }
}

#[derive(Default, Clone, Debug)]
pub struct Plan {
    pub entries: Vec<Entry>,
    pub files: usize,
    pub bytes: u64,
    /// что в копию не попадёт: папка не открылась, вместо папки ссылка
    pub missed: Vec<String>,
    /// пропущенные папки сборки (размер не считаем — их не обходим)
    pub skipped: Vec<PathBuf>,
    /// файлы больше 4 ГБ (не влезут на FAT32)
    pub huge: Vec<(PathBuf, u64)>,
    pub per_source: Vec<(String, usize, u64)>,
}

fn group_name(src: &Source, rel_first: Option<&str>) -> String {
    let clean = |s: &str| s.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' }).collect::<String>();
    match (src.split_top, rel_first) {
        (true, Some(top)) => format!("{}_{}", src.key, clean(top)),
        (true, None) => format!("{}__files", src.key),
        _ => src.key.clone(),
    }
}

/// Имена архивов. «ESP32 Cam» и «esp32_cam» дали бы на флешке один и тот же файл — второму добавляем номер
#[derive(Default)]
struct Groups {
    names: HashMap<(String, Option<String>), String>,
    used: HashSet<String>,
}

impl Groups {
    fn name(&mut self, src: &Source, top: Option<&str>) -> String {
        let top = top.filter(|_| src.split_top);
        let used = &mut self.used;
        self.names
            .entry((src.key.clone(), top.map(str::to_string)))
            .or_insert_with(|| {
                let base = group_name(src, top);
                let mut all = std::iter::once(base.clone()).chain((2..).map(|i| format!("{base}_{i}")));
                all.find(|n| used.insert(n.to_lowercase())).unwrap_or(base)
            })
            .clone()
    }
}

/// Ссылка, которую сделала сама Windows («Документы\Моя музыка»): за ней ничего своего нет
fn system_link(e: &std::fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        e.metadata().is_ok_and(|m| m.file_attributes() & 0x4 != 0)
    }
    #[cfg(not(windows))]
    {
        let _ = e;
        false
    }
}

/// Обойти источники и составить список файлов
pub fn plan(sources: &[Source], skip_build: bool, cancel: &AtomicBool) -> Plan {
    let mut p = Plan::default();
    let mut groups = Groups::default();
    let mut links: Vec<PathBuf> = Vec::new();
    for src in sources {
        let before = (p.files, p.bytes);
        // путь внутри архива и сам архив
        let mut place = |path: &Path, dir: bool| -> Option<(String, String)> {
            let parts: Vec<String> = path.strip_prefix(&src.path).ok()?.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
            let top = if parts.len() > 1 || dir { parts.first() } else { None };
            Some((format!("{}/{}{}", src.key, parts.join("/"), if dir { "/" } else { "" }), groups.name(src, top.map(|s| s.as_str()))))
        };
        let mut stack = vec![src.path.clone()];
        while let Some(dir) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return p;
            }
            let mut lost = |path: &Path, e: std::io::Error| p.missed.push(format!("{} — {e}", path.display()));
            let rd = match std::fs::read_dir(&dir) {
                Ok(rd) => rd,
                Err(e) => {
                    lost(&dir, e);
                    continue;
                }
            };
            let mut list = Vec::new();
            for e in rd {
                match e.and_then(|e| Ok((e.file_type()?, e))) {
                    Ok(x) => list.push(x),
                    Err(err) => lost(&dir, err),
                }
            }
            if list.is_empty() && dir != src.path {
                if let Some((name, group)) = place(&dir, true) {
                    p.entries.push(Entry { src: dir, name, size: 0, group });
                }
                continue;
            }
            let beside: Vec<String> = list.iter().filter(|(t, _)| t.is_file()).map(|(_, e)| e.file_name().to_string_lossy().to_string()).collect();
            for (ft, e) in list {
                let path = e.path();
                // по ссылкам и точкам соединения не ходим — иначе можно уйти в цикл или скопировать чужое
                if ft.is_symlink() {
                    if !system_link(&e) {
                        links.push(path);
                    }
                    continue;
                }
                let name = e.file_name().to_string_lossy().to_string();
                if ft.is_dir() {
                    if skip_build && is_build_dir(&dir, &name, &beside) {
                        p.skipped.push(path);
                        continue;
                    }
                    if name == "$RECYCLE.BIN" || name == "System Volume Information" {
                        continue;
                    }
                    stack.push(path);
                } else if ft.is_file() {
                    let own = src.key == "Verstak" && OWN_FILES.contains(&name.as_str());
                    if own || JUNK_FILES.iter().any(|j| j.eq_ignore_ascii_case(&name)) || name.starts_with("~$") || name.ends_with(".verstak-tmp") {
                        continue;
                    }
                    let size = match e.metadata() {
                        Ok(m) => m.len(),
                        Err(e) => {
                            p.missed.push(format!("{} — {e}", path.display()));
                            continue;
                        }
                    };
                    let Some((name, group)) = place(&path, false) else { continue };
                    if size > FAT32_FILE_LIMIT {
                        p.huge.push((path.clone(), size));
                    }
                    p.entries.push(Entry { src: path, name, size, group });
                    p.files += 1;
                    p.bytes += size;
                }
            }
        }
        p.per_source.push((src.key.clone(), p.files - before.0, p.bytes - before.1));
    }
    const SHOW: usize = 20;
    p.missed.extend(links.iter().take(SHOW).map(|l| format!("{} — это ссылка на другое место, а не сами файлы", l.display())));
    if links.len() > SHOW {
        p.missed.push(format!("и ещё ссылок: {}", links.len() - SHOW));
    }
    // стабильный порядок: по архивам, внутри — по пути
    p.entries.sort_by(|a, b| a.group.cmp(&b.group).then(a.name.cmp(&b.name)));
    p
}

// ------------------------------------------------------------------ прогресс

#[derive(Default, Clone, Debug)]
pub struct Progress {
    pub phase: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub done_files: usize,
    pub total_files: usize,
    pub current: String,
    /// файлы, которые не удалось прочитать/записать (заняты другой программой и т. п.)
    pub failed: Vec<String>,
    pub finished: bool,
    pub error: Option<String>,
    /// итог: папка копии на флешке / сколько восстановлено
    pub result: Option<PathBuf>,
    pub summary: String,
}

pub type Shared = Arc<Mutex<Progress>>;

fn set(p: &Shared, f: impl FnOnce(&mut Progress)) {
    if let Ok(mut g) = p.lock() {
        f(&mut g);
    }
}

// ------------------------------------------------------------------ опись

#[derive(Serialize, Deserialize, Debug, Default, Clone)]
pub struct Manifest {
    pub created: String,
    pub computer: String,
    pub verstak: String,
    pub complete: bool,
    pub files: usize,
    pub bytes: u64,
    pub parts: Vec<String>,
    pub sources: Vec<Source>,
    /// контрольная строка: зашифрованный известный текст, чтобы сразу проверить пароль
    #[serde(default)]
    pub check: String,
}

fn zip_time(t: std::time::SystemTime) -> Option<zip::DateTime> {
    let dt: chrono::DateTime<chrono::Local> = t.into();
    use chrono::{Datelike, Timelike};
    zip::DateTime::from_date_and_time(dt.year().clamp(1980, 2107) as u16, dt.month() as u8, dt.day() as u8, dt.hour() as u8, dt.minute() as u8, dt.second().min(59) as u8).ok()
}

fn ext_of(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

const README: &str = "КАК ВОССТАНОВИТЬ ФАЙЛЫ ИЗ ЭТОЙ КОПИИ\r\n\
====================================\r\n\r\n\
Способ 1 — Верстак: запустить Verstak.exe прямо из этой папки (или установленный Верстак),\r\n\
кнопка «Флешка» → «Загрузить с флешки», выбрать эту копию, ввести пароль.\r\n\
Существующие файлы не перезаписываются.\r\n\r\n\
Способ 2 — без Верстака: установить 7-Zip (https://7-zip.org), открыть любой .zip из этой папки, «Извлечь», ввести пароль.\r\n\
Внутри архивов пути вида Projects\\Робот\\... — распакуйте в C:\\Users\\<имя>\\ и папка Projects восстановится.\r\n\
Встроенный в Windows распаковщик такие архивы (AES-256) не открывает — нужен 7-Zip или WinRAR.\r\n\r\n\
Пароль нигде не хранится. Без пароля содержимое прочитать нельзя.\r\n\
Имена файлов и папок в архивах видны без пароля, содержимое — зашифровано.\r\n";

/// Выгрузить. Работает в отдельном потоке; прогресс — в `prog`.
pub fn run_backup(plan: Plan, sources: Vec<Source>, dest_drive: PathBuf, password: String, verify: bool, prog: Shared, cancel: Arc<AtomicBool>) {
    let r = backup_inner(&plan, &sources, &dest_drive, &password, verify, &prog, &cancel);
    set(&prog, |p| {
        p.finished = true;
        match r {
            Ok(dir) => {
                p.result = Some(dir);
            }
            Err(e) => p.error = Some(e),
        }
    });
}

fn backup_inner(plan: &Plan, sources: &[Source], dest_drive: &Path, password: &str, verify: bool, prog: &Shared, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H%M").to_string();
    let out = crate::shelf::free_path(dest_drive, &format!("{PREFIX}{stamp}"));
    std::fs::create_dir_all(&out).map_err(|e| format!("Не удалось создать папку на флешке: {e}"))?;
    std::fs::write(out.join("КАК_ВОССТАНОВИТЬ.txt"), README).map_err(|e| format!("Флешка не принимает запись: {e}"))?;
    // сам Верстак (без шифрования) — после переустановки его можно запустить прямо с флешки
    if let Ok(exe) = std::env::current_exe() {
        let name = if cfg!(windows) { "Verstak.exe" } else { "verstak" };
        let _ = std::fs::copy(&exe, out.join(name));
        if let Some(dll) = exe.parent().map(|d| d.join("pdfium.dll")).filter(|p| p.exists()) {
            let _ = std::fs::copy(dll, out.join("pdfium.dll"));
        }
    }
    let mut man = Manifest {
        created: chrono::Local::now().format("%d.%m.%Y %H:%M").to_string(),
        computer: std::env::var("COMPUTERNAME").unwrap_or_default(),
        verstak: env!("CARGO_PKG_VERSION").into(),
        complete: false,
        files: 0,
        bytes: 0,
        parts: Vec::new(),
        sources: sources.to_vec(),
        check: String::new(),
    };
    // контрольный архив с известным текстом — по нему при загрузке сразу видно, верен ли пароль
    {
        let ck = out.join("check.zip");
        let f = std::fs::File::create(&ck).map_err(|e| e.to_string())?;
        let mut z = zip::ZipWriter::new(std::io::BufWriter::new(f));
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).with_aes_encryption(zip::AesMode::Aes256, password);
        z.start_file("check.txt", o).map_err(|e| e.to_string())?;
        z.write_all(b"verstak").map_err(|e| e.to_string())?;
        z.finish().map_err(|e| e.to_string())?;
        man.check = "check.zip".into();
    }
    let save_man = |m: &Manifest| -> Result<(), String> {
        let text = toml::to_string_pretty(m).map_err(|e| e.to_string())?;
        let write = || {
            let mut f = std::fs::File::create(out.join(MANIFEST))?;
            f.write_all(text.as_bytes())?;
            f.sync_all()
        };
        write().map_err(|e| format!("Не удалось записать опись: {e}"))
    };
    save_man(&man)?;
    set(prog, |p| {
        p.phase = "Выгрузка".into();
        p.total_bytes = plan.bytes;
        p.total_files = plan.files;
        p.failed = plan.missed.clone();
    });

    let mut i = 0;
    let mut buf = vec![0u8; 1 << 20];
    while i < plan.entries.len() {
        let group = plan.entries[i].group.clone();
        let mut part = 1;
        while i < plan.entries.len() && plan.entries[i].group == group {
            let name = if part == 1 { format!("{group}.zip") } else { format!("{group}.part{part}.zip") };
            let path = out.join(&name);
            let f = std::fs::File::create(&path).map_err(|e| format!("Не удалось создать {name}: {e}"))?;
            let mut z = zip::ZipWriter::new(std::io::BufWriter::with_capacity(1 << 20, f));
            let mut part_bytes = 0u64;
            let mut written = 0usize;
            while i < plan.entries.len() && plan.entries[i].group == group {
                let e = &plan.entries[i];
                // новая часть, если эта переполнит лимит (но хотя бы один файл в части всегда есть)
                if written > 0 && part_bytes + e.size > PART_LIMIT {
                    break;
                }
                if cancel.load(Ordering::Relaxed) {
                    let _ = z.finish();
                    man.parts.push(name.clone());
                    save_man(&man)?;
                    return Err("Отменено. Неполная копия осталась на флешке — её можно удалить".into());
                }
                set(prog, |p| p.current = e.name.clone());
                if e.is_dir() {
                    z.add_directory(e.name.as_str(), zip::write::SimpleFileOptions::default()).map_err(|err| format!("Запись в архив: {err}"))?;
                    written += 1;
                    i += 1;
                    continue;
                }
                match std::fs::File::open(&e.src) {
                    Ok(mut src) => {
                        let mut o = zip::write::SimpleFileOptions::default().large_file(e.size >= 0xFFFF_FFFF).with_aes_encryption(zip::AesMode::Aes256, password);
                        o = if STORED_EXT.contains(&ext_of(&e.name).as_str()) || e.size < 64 {
                            o.compression_method(zip::CompressionMethod::Stored)
                        } else {
                            o.compression_method(zip::CompressionMethod::Deflated).compression_level(Some(3))
                        };
                        if let Some(t) = std::fs::metadata(&e.src).and_then(|m| m.modified()).ok().and_then(zip_time) {
                            o = o.last_modified_time(t);
                        }
                        z.start_file(e.name.as_str(), o).map_err(|err| format!("Запись в архив: {err}"))?;
                        let mut copied = 0u64;
                        let mut broken = None;
                        loop {
                            let n = match src.read(&mut buf) {
                                Ok(0) => break,
                                Ok(n) => n,
                                Err(err) => {
                                    broken = Some(err);
                                    break;
                                }
                            };
                            z.write_all(&buf[..n]).map_err(|err| disk_error(&err))?;
                            copied += n as u64;
                            set(prog, |p| p.done_bytes += n as u64);
                        }
                        if let Some(err) = broken {
                            // прочитался не весь: обрезанный файл в копии хуже, чем никакого
                            z.abort_file().map_err(|err| format!("Запись в архив: {err}"))?;
                            set(prog, |p| p.failed.push(format!("{} — {err}", e.src.display())));
                        } else {
                            part_bytes += copied;
                            written += 1;
                            man.files += 1;
                            man.bytes += copied;
                        }
                    }
                    Err(err) => {
                        // файл занят или нет доступа — пропускаем и сообщим в конце
                        set(prog, |p| {
                            p.failed.push(format!("{} — {err}", e.src.display()));
                            p.done_bytes += e.size;
                        });
                    }
                }
                set(prog, |p| p.done_files += 1);
                i += 1;
            }
            let f = z.finish().map_err(|err| disk_error(&std::io::Error::other(err.to_string())))?;
            // дождаться, пока данные окажутся на самой флешке, а не в памяти компьютера
            f.into_inner().map_err(|e| e.into_error()).and_then(|f| f.sync_all()).map_err(|e| disk_error(&e))?;
            man.parts.push(name);
            save_man(&man)?;
            part += 1;
        }
    }

    if verify {
        set(prog, |p| {
            p.phase = "Проверка: читаю записанное с флешки".into();
            p.done_bytes = 0;
            p.done_files = 0;
            p.total_bytes = man.bytes;
            p.total_files = man.files;
        });
        for part in &man.parts {
            verify_part(&out.join(part), password, prog, cancel)?;
        }
    }
    man.complete = true;
    save_man(&man)?;
    set(prog, |p| {
        use crate::theme::plural;
        let (files, parts) = (plural(man.files, "файл", "файла", "файлов"), plural(man.parts.len(), "архиве", "архивах", "архивах"));
        p.summary = format!("{files}, {} в {parts}", human(man.bytes));
    });
    Ok(out)
}

fn disk_error(e: &std::io::Error) -> String {
    let s = e.to_string();
    if s.contains("space") || s.contains("места") || e.raw_os_error() == Some(112) || e.raw_os_error() == Some(28) {
        "На флешке закончилось место. Неполная копия осталась на флешке — её можно удалить".into()
    } else {
        format!("Ошибка записи на флешку: {s}. Флешку не вынимали?")
    }
}

/// Только что записанный файл Windows отдала бы из памяти, и проверка не увидела бы плохую флешку.
/// Файл, открытый без кэша, из памяти убирается — дальше он читается с самого носителя
fn forget_cache(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
        let _ = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_NO_BUFFERING).open(path);
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// Прочитать архив целиком: расшифровка + проверка CRC каждого файла
fn verify_part(path: &Path, password: &str, prog: &Shared, cancel: &AtomicBool) -> Result<(), String> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    forget_cache(path);
    let f = std::fs::File::open(path).map_err(|e| format!("{name}: {e}"))?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| format!("{name} повреждён: {e}"))?;
    let mut buf = vec![0u8; 1 << 20];
    for k in 0..z.len() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Проверка отменена. Копия записана полностью, но не проверена".into());
        }
        let mut e = z.by_index_decrypt(k, password.as_bytes()).map_err(|e| format!("{name}: {e}"))?;
        set(prog, |p| p.current = e.name().unwrap_or_default().to_string());
        loop {
            match e.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => set(prog, |p| p.done_bytes += n as u64),
                Err(err) => return Err(format!("Проверка не прошла: {name} / {} — {err}. Флешка может быть неисправна", e.name().unwrap_or_default())),
            }
        }
        set(prog, |p| p.done_files += 1);
    }
    Ok(())
}

// ------------------------------------------------------------------ загрузка обратно

#[derive(Clone, Debug)]
pub struct Found {
    pub dir: PathBuf,
    pub man: Manifest,
}

/// Копии на всех подключённых дисках (в корне диска)
pub fn find_backups(drives: &[Drive]) -> Vec<Found> {
    let mut out = Vec::new();
    for d in drives {
        let Ok(rd) = std::fs::read_dir(&d.mount) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if !n.starts_with(PREFIX) {
                continue;
            }
            if let Some(man) = std::fs::read_to_string(e.path().join(MANIFEST)).ok().and_then(|s| toml::from_str::<Manifest>(&s).ok()) {
                out.push(Found { dir: e.path(), man });
            }
        }
    }
    out.sort_by(|a, b| b.dir.file_name().cmp(&a.dir.file_name()));
    out
}

pub fn check_password(found: &Found, password: &str) -> Result<(), String> {
    let mut path = found.dir.join(if found.man.check.is_empty() { "check.zip" } else { found.man.check.as_str() });
    if !path.exists() {
        // старый формат — пробуем первый файл первой части
        path = found.dir.join(found.man.parts.first().ok_or("В копии нет архивов")?);
    }
    let f = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("Архив повреждён: {e}"))?;
    if z.is_empty() {
        return Ok(());
    }
    let mut e = z.by_index_decrypt(0, password.as_bytes()).map_err(|_| "Неверный пароль".to_string())?;
    let mut sink = Vec::new();
    e.read_to_end(&mut sink).map_err(|_| "Неверный пароль".to_string())?;
    Ok(())
}

/// Куда восстанавливать каждый префикс
pub fn targets(projects_root: &Path) -> Vec<(String, PathBuf)> {
    let mut v = vec![("Projects".to_string(), projects_root.to_path_buf()), ("Verstak".to_string(), crate::config::app_dir())];
    if let Some(d) = dirs::desktop_dir() {
        v.push(("Desktop".into(), d));
    }
    if let Some(d) = dirs::document_dir() {
        v.push(("Documents".into(), d));
    }
    if let Some(d) = dirs::download_dir() {
        v.push(("Downloads".into(), d));
    }
    v
}

/// Безопасное место для файла: если такой уже есть и он такой же (размер и время изменения) — пропускаем,
/// если другой — «имя (из копии).ext»
fn restore_path(dst: &Path, size: u64, mtime: Option<std::time::SystemTime>) -> Option<PathBuf> {
    if !dst.exists() {
        return Some(dst.to_path_buf());
    }
    let same = std::fs::metadata(dst).ok().is_some_and(|m| {
        let t_ok = match (m.modified().ok(), mtime) {
            // в ZIP время хранится с точностью 2 секунды
            (Some(a), Some(b)) => a.duration_since(b).or_else(|_| b.duration_since(a)).map(|d| d.as_secs() <= 2).unwrap_or(false),
            _ => false,
        };
        m.len() == size && t_ok
    });
    if same {
        return None;
    }
    let dir = dst.parent()?;
    let stem = dst.file_stem()?.to_string_lossy().to_string();
    let ext = dst.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    Some(crate::shelf::free_path(dir, &format!("{stem} (из копии){ext}")))
}

/// Распаковать копию. `only`: какие префиксы восстанавливать. Ничего не перезаписывает.
pub fn run_restore(found: Found, password: String, targets: Vec<(String, PathBuf)>, prog: Shared, cancel: Arc<AtomicBool>) {
    let r = restore_inner(&found, &password, &targets, &prog, &cancel);
    set(&prog, |p| {
        p.finished = true;
        match r {
            Ok(s) => p.summary = s,
            Err(e) => p.error = Some(e),
        }
    });
}

fn restore_inner(found: &Found, password: &str, targets: &[(String, PathBuf)], prog: &Shared, cancel: &AtomicBool) -> Result<String, String> {
    check_password(found, password)?;
    set(prog, |p| {
        p.phase = "Загрузка с флешки".into();
        p.total_bytes = found.man.bytes;
        p.total_files = found.man.files;
    });
    let (mut restored, mut same, mut renamed) = (0usize, 0usize, 0usize);
    let mut settings = false;
    // повреждённая часть или один файл — не повод бросать остальные
    let failed = |why: String| set(prog, |p| p.failed.push(why));
    let mut buf = vec![0u8; 1 << 20];
    for part in &found.man.parts {
        let path = found.dir.join(part);
        let opened = std::fs::File::open(&path).map_err(|e| e.to_string());
        let mut z = match opened.and_then(|f| zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| format!("архив повреждён: {e}"))) {
            Ok(z) => z,
            Err(e) => {
                failed(format!("{part} — весь архив: {e}"));
                continue;
            }
        };
        for k in 0..z.len() {
            if cancel.load(Ordering::Relaxed) {
                return Err(format!("Отменено. Уже загружено файлов: {restored}"));
            }
            let mut e = match z.by_index_decrypt(k, password.as_bytes()) {
                Ok(e) => e,
                Err(e) => {
                    failed(format!("{part}, файл {} — {e}", k + 1));
                    continue;
                }
            };
            let name = e.name().unwrap_or_default().to_string();
            let size = e.size();
            set(prog, |p| p.current = name.clone());
            // защита от путей вида ../../Windows
            let Some(rel) = e.enclosed_name() else {
                failed(format!("{name} — недопустимый путь, пропущен"));
                continue;
            };
            let mut comps = rel.components();
            let key = comps.next().map(|c| c.as_os_str().to_string_lossy().to_string()).unwrap_or_default();
            let Some((_, root)) = targets.iter().find(|(k, _)| *k == key) else {
                set(prog, |p| p.done_bytes += size);
                continue;
            };
            let dst = root.join(comps.as_path());
            if e.is_dir() {
                let _ = std::fs::create_dir_all(&dst);
                continue;
            }
            let mtime = e.last_modified().and_then(|t| {
                use chrono::TimeZone;
                chrono::Local.with_ymd_and_hms(t.year() as i32, t.month() as u32, t.day() as u32, t.hour() as u32, t.minute() as u32, t.second() as u32).single().map(std::time::SystemTime::from)
            });
            let Some(mut target) = restore_path(&dst, size, mtime) else {
                same += 1;
                set(prog, |p| {
                    p.done_bytes += size;
                    p.done_files += 1;
                });
                continue;
            };
            if target != dst {
                if key == "Verstak" {
                    // настройки Верстака возвращаем на место, а текущие — в резервные копии
                    if let Err(e) = crate::safe::backup(&dst) {
                        failed(format!("{} — {e}", dst.display()));
                        continue;
                    }
                    target = dst.clone();
                    settings = true;
                } else {
                    renamed += 1;
                }
            } else if key == "Verstak" {
                settings = true;
            }
            if let Some(Err(err)) = target.parent().map(std::fs::create_dir_all) {
                failed(format!("{} — не создать папку: {err}", target.display()));
                continue;
            }
            let tmp = target.with_file_name(format!(".{}.verstak-tmp", target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
            let res = (|| -> Result<(), String> {
                let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
                loop {
                    let n = e.read(&mut buf).map_err(|e| format!("архив повреждён: {e}"))?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                    set(prog, |p| p.done_bytes += n as u64);
                }
                if let Some(t) = mtime {
                    let _ = out.set_modified(t);
                }
                drop(out);
                std::fs::rename(&tmp, &target).map_err(|e| e.to_string())
            })();
            if let Err(err) = res {
                let _ = std::fs::remove_file(&tmp); // наш временный файл
                failed(format!("{} — {err}", target.display()));
            } else {
                restored += 1;
            }
            set(prog, |p| p.done_files += 1);
        }
    }
    let mut s = format!("Загружено файлов: {restored}");
    if same > 0 {
        s += &format!(" · уже были такие же: {same}");
    }
    if renamed > 0 {
        s += &format!(" · {renamed} отличались и сохранены рядом как «(из копии)»");
    }
    if settings {
        s += " · настройки Верстака загружены — перезапусти Верстак (Настройки → Выйти и запустить снова)";
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(n: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("verstak_bk_{n}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn wait(p: &Shared) -> Progress {
        loop {
            let g = p.lock().unwrap().clone();
            if g.finished {
                return g;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn backup_and_restore_roundtrip() {
        let root = tmp("rt");
        let proj = root.join("Projects");
        std::fs::create_dir_all(proj.join("01_Robot/firmware/target/debug")).unwrap();
        std::fs::create_dir_all(proj.join("02_Ещё/docs")).unwrap();
        std::fs::write(proj.join("01_Robot/firmware/main.c"), "int main(){}\n".repeat(200)).unwrap();
        std::fs::write(proj.join("01_Robot/firmware/Cargo.toml"), "[package]").unwrap();
        std::fs::write(proj.join("01_Robot/firmware/target/debug/big.bin"), vec![1u8; 5000]).unwrap();
        std::fs::write(proj.join("02_Ещё/docs/Паспорт.pdf"), b"%PDF-1.4 test").unwrap();
        std::fs::write(proj.join("loose.txt"), b"loose").unwrap();
        std::fs::write(proj.join("Thumbs.db"), b"junk").unwrap();
        let usb = root.join("usb");
        std::fs::create_dir_all(&usb).unwrap();
        let sources = vec![Source { key: "Projects".into(), path: proj.clone(), split_top: true }];
        let cancel = Arc::new(AtomicBool::new(false));
        let pl = plan(&sources, true, &cancel);
        assert_eq!(pl.entries.len(), 4, "{:?}", pl.entries);
        assert_eq!(pl.skipped, vec![proj.join("01_Robot").join("firmware").join("target")]);
        let groups: std::collections::BTreeSet<_> = pl.entries.iter().map(|e| e.group.clone()).collect();
        assert_eq!(groups.into_iter().collect::<Vec<_>>(), vec!["Projects_01_Robot", "Projects_02_Ещё", "Projects__files"]);

        let prog: Shared = Default::default();
        run_backup(pl, sources, usb.clone(), "очень-секретно-1".into(), true, prog.clone(), cancel.clone());
        let g = wait(&prog);
        assert!(g.error.is_none(), "{:?}", g.error);
        assert!(g.failed.is_empty(), "{:?}", g.failed);
        let out = g.result.unwrap();
        assert!(out.join("КАК_ВОССТАНОВИТЬ.txt").exists());

        // содержимое зашифровано: без пароля не читается
        let mut z = zip::ZipArchive::new(std::fs::File::open(out.join("Projects_01_Robot.zip")).unwrap()).unwrap();
        assert!(z.by_index(0).is_err());
        drop(z);

        let drv = vec![Drive { mount: usb.clone(), label: String::new(), fs: "exFAT".into(), free: 1, total: 1, removable: true }];
        let found = find_backups(&drv);
        assert_eq!(found.len(), 1);
        assert!(found[0].man.complete);
        assert_eq!(found[0].man.files, 4);
        assert_eq!(check_password(&found[0], "неверный").unwrap_err(), "Неверный пароль");
        check_password(&found[0], "очень-секретно-1").unwrap();

        // восстановление в новое место + один файл уже есть (другой) + один такой же
        let new_root = root.join("restored");
        std::fs::create_dir_all(new_root.join("02_Ещё/docs")).unwrap();
        std::fs::write(new_root.join("02_Ещё/docs/Паспорт.pdf"), b"another version").unwrap();
        std::fs::write(new_root.join("loose.txt"), b"loose").unwrap();
        // «такой же» файл: тот же размер и то же время изменения
        let t = std::fs::metadata(proj.join("loose.txt")).unwrap().modified().unwrap();
        std::fs::File::options().write(true).open(new_root.join("loose.txt")).unwrap().set_modified(t).unwrap();
        let prog: Shared = Default::default();
        run_restore(found[0].clone(), "очень-секретно-1".into(), vec![("Projects".into(), new_root.clone())], prog.clone(), cancel);
        let g = wait(&prog);
        assert!(g.error.is_none(), "{:?}", g.error);
        assert_eq!(std::fs::read_to_string(new_root.join("01_Robot/firmware/main.c")).unwrap(), "int main(){}\n".repeat(200));
        assert_eq!(std::fs::read(new_root.join("02_Ещё/docs/Паспорт.pdf")).unwrap(), b"another version", "не перезаписан");
        assert_eq!(std::fs::read(new_root.join("02_Ещё/docs/Паспорт (из копии).pdf")).unwrap(), b"%PDF-1.4 test");
        assert!(g.summary.contains("Загружено файлов: 3"), "{}", g.summary);
        assert!(g.summary.contains("уже были такие же: 1"), "{}", g.summary);
        if let Ok(keep) = std::env::var("VERSTAK_KEEP_BACKUP") {
            let _ = std::fs::remove_dir_all(&keep);
            std::fs::rename(&out, &keep).unwrap();
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Одна испорченная часть не мешает вернуть остальные
    #[test]
    fn damaged_part_does_not_stop_restore() {
        let root = tmp("dmg");
        for n in ["01_A", "02_B", "03_C"] {
            std::fs::create_dir_all(root.join("Projects").join(n)).unwrap();
            std::fs::write(root.join("Projects").join(n).join("model.txt"), n.repeat(50)).unwrap();
        }
        std::fs::create_dir_all(root.join("usb")).unwrap();
        let sources = vec![Source { key: "Projects".into(), path: root.join("Projects"), split_top: true }];
        let cancel = Arc::new(AtomicBool::new(false));
        let prog: Shared = Default::default();
        run_backup(plan(&sources, true, &cancel), sources, root.join("usb"), "parol-dlya-testa".into(), true, prog.clone(), cancel.clone());
        let out = wait(&prog).result.unwrap();
        std::fs::write(out.join("Projects_02_B.zip"), b"broken").unwrap();

        let drv = vec![Drive { mount: root.join("usb"), label: String::new(), fs: "exFAT".into(), free: 1, total: 1, removable: true }];
        let prog: Shared = Default::default();
        run_restore(find_backups(&drv)[0].clone(), "parol-dlya-testa".into(), vec![("Projects".into(), root.join("back"))], prog.clone(), cancel);
        let g = wait(&prog);
        assert!(g.error.is_none(), "{:?}", g.error);
        assert_eq!(g.failed.len(), 1, "{:?}", g.failed);
        assert!(g.failed[0].starts_with("Projects_02_B.zip"), "{:?}", g.failed);
        for n in ["01_A", "03_C"] {
            assert_eq!(std::fs::read_to_string(root.join("back").join(n).join("model.txt")).unwrap(), n.repeat(50));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// «Release» с готовыми файлами — не сборка, пока рядом нет проекта, который её создаёт
    #[test]
    fn ordinary_folders_are_not_build_output() {
        let is = |name: &str, beside: &[&str]| is_build_dir(Path::new("x"), name, &beside.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        for (name, beside) in [("target", "Cargo.toml"), ("build", "CMakeLists.txt"), ("build", "Мигалка.ino"), ("Debug", ".cproject"), ("Release", "Плата.uvprojx"), ("node_modules", "x")] {
            assert!(is(name, &[beside]), "{name} рядом с {beside}");
        }
        for (name, beside) in [("Release", "readme.md"), ("build", "корпус.m3d"), ("target", "x.pdf"), ("obj", "деталь.obj"), ("Debug", "main.c"), ("releases", "a.sln")] {
            assert!(!is(name, &[beside]), "{name} рядом с {beside}");
        }
    }

    #[test]
    fn new_passwords_work_in_7zip() {
        assert!(password_problem("Parol-2026!").is_none());
        assert!(password_problem("short").is_some());
        assert!(password_problem("очень-секретно").is_some());
    }

    /// То, что раньше терялось молча: пустые папки, ссылки, проекты с похожими именами
    #[test]
    fn nothing_is_left_out_silently() {
        let root = tmp("full");
        let proj = root.join("Projects");
        for (dir, text) in [("ESP32 Cam", "one"), ("esp32_cam", "two")] {
            std::fs::create_dir_all(proj.join(dir).join(".git/refs")).unwrap();
            std::fs::write(proj.join(dir).join("main.c"), text).unwrap();
        }
        let own = root.join("own");
        std::fs::create_dir_all(&own).unwrap();
        for n in ["config.toml", "instance.lock", "show.req", "crash.now"] {
            std::fs::write(own.join(n), "x").unwrap();
        }
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(proj.join("link")).arg(&own).output().unwrap().status.success());
        std::fs::create_dir_all(root.join("usb")).unwrap();
        let sources = vec![
            Source { key: "Projects".into(), path: proj.clone(), split_top: true },
            Source { key: "Verstak".into(), path: own.clone(), split_top: false },
            Source { key: "Documents".into(), path: root.join("нет такой"), split_top: false },
        ];
        let cancel = Arc::new(AtomicBool::new(false));
        let pl = plan(&sources, true, &cancel);
        assert_eq!(pl.files, 3, "две main.c и config.toml: {:?}", pl.entries);
        assert_eq!(pl.missed.len(), if cfg!(windows) { 2 } else { 1 }, "папка, которой нет, и ссылка: {:?}", pl.missed);
        let prog: Shared = Default::default();
        run_backup(pl, sources, root.join("usb"), "parol-dlya-testa".into(), true, prog.clone(), cancel.clone());
        let g = wait(&prog);
        assert!(g.error.is_none(), "{:?}", g.error);
        assert_eq!(g.failed.len(), if cfg!(windows) { 2 } else { 1 });
        let drv = vec![Drive { mount: root.join("usb"), label: String::new(), fs: "exFAT".into(), free: 1, total: 1, removable: true }];
        let found = find_backups(&drv);
        assert_eq!((found[0].man.parts.len(), found[0].man.files), (3, 3), "у похожих имён — разные архивы: {:?}", found[0].man.parts);
        let prog: Shared = Default::default();
        run_restore(found[0].clone(), "parol-dlya-testa".into(), vec![("Projects".into(), root.join("back"))], prog.clone(), cancel.clone());
        assert!(wait(&prog).failed.is_empty());
        for (dir, text) in [("ESP32 Cam", "one"), ("esp32_cam", "two")] {
            assert_eq!(std::fs::read_to_string(root.join("back").join(dir).join("main.c")).unwrap(), text);
            assert!(root.join("back").join(dir).join(".git/refs").is_dir(), "пустая папка вернулась");
        }
        // отмена проверки — не «всё проверено»
        cancel.store(true, Ordering::Relaxed);
        assert!(verify_part(&found[0].dir.join(&found[0].man.parts[0]), "parol-dlya-testa", &Default::default(), &cancel).is_err());
        #[cfg(windows)]
        std::fs::remove_dir(proj.join("link")).unwrap(); // сама ссылка, не то, на что она указывает
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn parts_split_and_names() {
        let s = Source { key: "Projects".into(), path: PathBuf::from("x"), split_top: true };
        assert_eq!(group_name(&s, Some("01 Aqua:box")), "Projects_01_Aqua_box");
        assert_eq!(human(3_900_000_000), "3.9 ГБ");
    }
}
