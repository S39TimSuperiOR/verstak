//! «Свежее»: папки, в которых недавно что-то появилось или изменилось, — новые сверху.
//! Одна деталь в нескольких форматах (рычаг.stl + рычаг.stp) — одна строка; у исходников каждый файл — своя.

use crate::code::CODE;
use crate::project::{FileEntry, Project};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// Файл и его двойники с тем же именем в той же папке
#[derive(Clone)]
pub struct Part {
    /// имя без расширения; у исходника — целиком
    pub stem: String,
    /// самый полезный формат — первый
    pub files: Vec<Arc<FileEntry>>,
    pub at: Option<SystemTime>,
    /// где лежит: «проект / export»
    pub place: String,
}

impl Part {
    pub fn main(&self) -> &Arc<FileEntry> {
        &self.files[0]
    }
    pub fn paths(&self) -> Vec<PathBuf> {
        self.files.iter().map(|f| f.path.clone()).collect()
    }
    pub fn is_code(&self) -> bool {
        self.files[0].kind == CODE
    }
    /// Метки форматов: STL, STP. У отставших от модели — предупреждение (словом — у первой, чтобы не повторять)
    pub fn exts(&self) -> Vec<(String, bool)> {
        if self.is_code() {
            return Vec::new(); // расширение и так видно в имени
        }
        let first = self.files.iter().position(|f| f.behind);
        let name = |i: usize, f: &FileEntry| ext(&f.path).to_uppercase() + if first == Some(i) { " устарел" } else { "" };
        self.files.iter().enumerate().map(|(i, f)| (name(i, f), f.behind)).collect()
    }
}

pub struct Folder {
    pub dir: PathBuf,
    pub project: String,
    pub project_dir: PathBuf,
    /// путь внутри проекта: «export / pechat»; пусто — файлы лежат прямо в проекте
    pub sub: String,
    pub at: SystemTime,
    pub parts: Vec<Part>,
}

impl Folder {
    fn old(&self) -> bool {
        self.parts.iter().all(|p| p.main().old)
    }
    fn is_code(&self) -> bool {
        self.parts.iter().all(Part::is_code)
    }
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Чем полезнее формат для просмотра и печати, тем он раньше в строке
fn rank(f: &FileEntry) -> usize {
    const ORDER: &[&str] = &["3mf", "stl", "obj", "step", "stp", "m3d", "a3d", "kicad_pcb", "kicad_sch", "kicad_pro", "pdf"];
    let e = ext(&f.path);
    ORDER.iter().position(|x| *x == e).unwrap_or(50)
}

/// Склеить файлы одной папки в детали. Порядок — по первому появлению во входном списке.
pub fn parts(files: impl IntoIterator<Item = Arc<FileEntry>>, place: impl Fn(&FileEntry) -> String) -> Vec<Part> {
    let mut out: Vec<Part> = Vec::new();
    let mut at: HashMap<PathBuf, usize> = HashMap::new();
    for f in files {
        let code = f.kind == CODE;
        let key = if code { f.path.clone() } else { crate::kompas::part_key(&f.path) };
        match at.get(&key) {
            Some(&i) => {
                out[i].at = out[i].at.max(f.at);
                out[i].files.push(f);
            }
            None => {
                at.insert(key, out.len());
                let name = if code { f.path.file_name() } else { f.path.file_stem() };
                let stem = name.map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                out.push(Part { stem, at: f.at, place: place(&f), files: vec![f] });
            }
        }
    }
    for p in &mut out {
        p.files.sort_by_key(|f| rank(f));
    }
    out
}

/// Все папки с подходящими файлами, самые свежие сверху; от одного проекта — не больше `per_project`.
/// Папок с одними исходниками — отдельно, не больше `code`: иначе правки в коде вытеснили бы новую модель или документ
pub fn folders<'a>(sources: impl IntoIterator<Item = &'a Project>, keep: impl Fn(&FileEntry) -> bool, per_project: usize, code: usize) -> Vec<Folder> {
    let mut out: Vec<Folder> = Vec::new();
    for p in sources {
        let mut dirs: HashMap<&Path, Vec<Arc<FileEntry>>> = HashMap::new();
        for f in p.all().filter(|f| keep(f) && (code > 0 || f.kind != CODE)) {
            dirs.entry(f.path.parent().unwrap_or(&p.path)).or_default().push(f.clone());
        }
        let mut own: Vec<Folder> = dirs
            .into_iter()
            .map(|(dir, mut files)| {
                files.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.rel.cmp(&b.rel)));
                Folder {
                    dir: dir.to_path_buf(),
                    project: p.title(),
                    project_dir: p.path.clone(),
                    sub: files[0].rel.rsplit_once(" / ").map(|(d, _)| d.to_string()).unwrap_or_default(),
                    at: files[0].at.unwrap_or(SystemTime::UNIX_EPOCH),
                    parts: parts(files, |_| String::new()),
                }
            })
            .collect();
        own.sort_by(newest);
        own.sort_by_key(|f| f.old()); // отложенное («_старое», архив) — в конце
        let (mut files, mut sources) = (0, 0);
        own.retain(|f| {
            let (n, max) = if f.is_code() { (&mut sources, code) } else { (&mut files, per_project) };
            *n += 1;
            *n <= max
        });
        out.append(&mut own);
    }
    if per_project != usize::MAX {
        out.sort_by(newest);
    }
    out
}

fn newest(a: &Folder, b: &Folder) -> std::cmp::Ordering {
    b.at.cmp(&a.at).then_with(|| a.dir.cmp(&b.dir))
}

/// «только что», «5 мин», «14:35», «вчера», «3 дн», «16 дек»
pub fn ago(t: SystemTime, now: SystemTime) -> String {
    use chrono::{DateTime, Datelike, Local};
    let secs = now.duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    if secs < 60 {
        return "только что".into();
    }
    if secs < 3600 {
        return format!("{} мин", secs / 60);
    }
    let (t, now): (DateTime<Local>, DateTime<Local>) = (t.into(), now.into());
    let days = (now.date_naive() - t.date_naive()).num_days();
    const MONTHS: [&str; 12] = ["янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек"];
    match days {
        0 => t.format("%H:%M").to_string(),
        1 => "вчера".into(),
        2..=6 => format!("{days} дн"),
        _ if t.year() == now.year() => format!("{} {}", t.day(), MONTHS[t.month0() as usize]),
        _ => t.format("%d.%m.%y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn newest_folder_first_and_formats_merge() {
        let root = std::env::temp_dir().join(format!("verstak_fresh_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let now = SystemTime::now();
        let put = |rel: &str, mins: u64| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
            let f = std::fs::File::options().write(true).open(&p).unwrap();
            let t = now - Duration::from_secs(mins * 60);
            let times = std::fs::FileTimes::new().set_modified(t);
            #[cfg(windows)]
            let times = std::os::windows::fs::FileTimesExt::set_created(times, t);
            f.set_times(times).unwrap();
        };
        put("11_Robot/robot/export/pechat/ramka.stl", 5);
        put("11_Robot/robot/export/pechat/ramka.stp", 5);
        put("11_Robot/robot/export/pechat/lotok.stl", 20);
        put("11_Robot/robot/export/dno.dxf", 30);
        put("11_Robot/robot/cad/robot.a3d", 40);
        put("11_Robot/robot/_staroe/hlam.stl", 1);
        put("06_Print/cup/cup.stl", 60 * 24 * 40);
        let v = crate::project::scan(&root, 4);
        let all = folders(&v, |f| !f.old, 2, 0);
        let names: Vec<_> = all.iter().map(|f| format!("{}:{}", f.project, f.sub)).collect();
        assert_eq!(names, ["robot:export / pechat", "robot:export", "cup:"], "две папки от проекта, «_staroe» не лезет наверх");
        let p = &all[0].parts;
        assert_eq!(p.len(), 2, "stl и stp одной детали — одна строка");
        assert_eq!((p[0].stem.as_str(), p[0].exts()), ("ramka", vec![("STL".to_string(), false), ("STP".to_string(), false)]));
        // модель поправили после выгрузки — это видно в списке; скрипт, сохранивший её через секунды, не в счёт
        put("11_Robot/robot/cad/ramka.m3d", 1);
        put("11_Robot/robot/cad/dno.m3d", 30);
        let v = crate::project::scan(&root, 4);
        let marks = |stem: &str| {
            let all = folders(&v, |f| !f.old, 9, 0);
            let p = all.iter().flat_map(|f| &f.parts).find(|p| p.stem == stem && p.main().rel.contains("export")).unwrap();
            p.exts()
        };
        assert_eq!(marks("ramka"), [("STL устарел".to_string(), true), ("STP".to_string(), true)]);
        assert_eq!(marks("dno"), [("DXF".to_string(), false)]);
        // фильтр по типу: чертежи
        let dxf = folders(&v, |f| f.kind == "DWG", 9, 0);
        assert_eq!(dxf.len(), 1);
        assert_eq!(dxf[0].parts[0].stem, "dno");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn code_is_fresh_too_but_does_not_push_out_the_rest() {
        let root = std::env::temp_dir().join(format!("verstak_fresh_code_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let now = SystemTime::now();
        let put = |rel: &str, mins: u64| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
            let t = now - Duration::from_secs(mins * 60);
            let times = std::fs::FileTimes::new().set_modified(t);
            #[cfg(windows)]
            let times = std::os::windows::fs::FileTimesExt::set_created(times, t);
            std::fs::File::options().write(true).open(&p).unwrap().set_times(times).unwrap();
        };
        put("shop/package.json", 900);
        put("shop/src/cart.ts", 2);
        put("shop/src/cart.css", 3);
        put("shop/src/pages/index.ts", 5);
        put("shop/docs/plan.pdf", 40);
        put("shop/public/logo.png", 50);
        let v = crate::project::scan(&root, 4);
        let subs = |code: usize| folders(&v, |f| !f.old, 2, code).iter().map(|f| f.sub.clone()).collect::<Vec<_>>();
        assert_eq!(subs(1), ["src", "docs", "public"], "одна папка с кодом и две — с остальным");
        assert_eq!(subs(0), ["docs", "public"], "кто кодом не занимается, тому его не показываем");
        let src = &folders(&v, |f| !f.old, 2, 1)[0];
        assert_eq!(src.parts.iter().map(|p| p.stem.as_str()).collect::<Vec<_>>(), ["cart.ts", "cart.css"], "у исходников каждый файл — своя строка");
        assert!(src.parts[0].exts().is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn human_time() {
        use chrono::TimeZone;
        let at = |y, m, d, h, mi| -> SystemTime { chrono::Local.with_ymd_and_hms(y, m, d, h, mi, 0).unwrap().into() };
        let now = at(2026, 12, 25, 14, 43);
        assert_eq!(ago(now, now), "только что");
        assert_eq!(ago(at(2026, 12, 25, 14, 35), now), "8 мин");
        assert_eq!(ago(at(2026, 12, 25, 9, 5), now), "09:05");
        assert_eq!(ago(at(2026, 12, 24, 23, 0), now), "вчера");
        assert_eq!(ago(at(2026, 12, 22, 1, 0), now), "3 дн");
        assert_eq!(ago(at(2026, 3, 8, 1, 0), now), "8 мар");
        assert_eq!(ago(at(2025, 3, 8, 1, 0), now), "08.03.25");
    }
}
