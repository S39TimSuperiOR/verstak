//! Слайсеры: какие установлены и как отдать им модель.

use crate::kompas::{self, Models, Task};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, PartialEq)]
pub struct Slicer {
    pub name: String,
    pub exe: PathBuf,
    /// указан в настройках путём к программе: сам Верстак его не находит
    pub own: bool,
}

impl Slicer {
    /// Как записать этот слайсер в настройки. Найденный — по названию: после обновления папка у него другая
    pub fn setting(&self) -> String {
        if self.own { self.exe.display().to_string() } else { self.name.clone() }
    }
}

/// Имя exe (без .exe, в нижнем регистре) → как называть
const KNOWN: &[(&str, &str)] = &[
    ("crealityprint", "Creality Print"),
    ("orca-slicer", "OrcaSlicer"),
    ("orcaslicer", "OrcaSlicer"),
    ("bambu-studio", "Bambu Studio"),
    ("prusa-slicer", "PrusaSlicer"),
    ("anycubicslicernext", "Anycubic Slicer Next"),
    ("anycubicslicer", "Anycubic Slicer"),
    ("elegooslicer", "ElegooSlicer"),
    ("elegoo-slicer", "ElegooSlicer"),
    ("qidi-studio", "QIDI Studio"),
    ("qidistudio", "QIDI Studio"),
    ("snapmaker-orca", "Snapmaker Orca"),
    ("superslicer", "SuperSlicer"),
    ("flashforge-orca", "Orca-Flashforge"),
    ("orca-flashforge", "Orca-Flashforge"),
    ("flashprint", "FlashPrint"),
    ("ultimaker-cura", "Cura"),
    ("cura", "Cura"),
    ("ideamaker", "ideaMaker"),
    ("simplify3d", "Simplify3D"),
    ("chitubox", "CHITUBOX"),
    ("lycheeslicer", "Lychee Slicer"),
];

fn known(exe: &Path) -> Option<&'static str> {
    let stem = exe.file_stem()?.to_string_lossy().to_lowercase();
    KNOWN.iter().find(|(k, _)| *k == stem).map(|(_, n)| *n)
}

/// Что слайсер умеет открыть сам
pub fn accepts(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "stl" | "3mf" | "obj" | "step" | "stp" | "gcode" | "bgcode" | "amf")
}

/// Файл годится для печати — сам или через КОМПАС
pub fn printable(p: &Path) -> bool {
    accepts(p) || (kompas::is_model(p) && kompas_ready())
}

/// Установка КОМПАСа за время работы не меняется — спрашиваем систему один раз
pub fn kompas_ready() -> bool {
    static READY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *READY.get_or_init(kompas::available)
}

fn has_ext(p: &Path, end: &str) -> bool {
    p.extension().is_some_and(|e| e.to_string_lossy().to_lowercase().ends_with(end))
}

/// Из форматов одной детали — лучший для печати: 3MF, STL, STEP, OBJ, модель КОМПАСа.
/// На время файлов не смотрит — для отправки в слайсер есть `plan`
pub fn best<'a>(files: impl IntoIterator<Item = &'a Path>) -> Option<&'a Path> {
    let rank = |p: &Path| {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        ["3mf", "stl", "step", "stp", "obj", "amf", "m3d", "a3d", "bgcode", "gcode"].iter().position(|e| *e == ext).unwrap_or(99)
    };
    files.into_iter().filter(|p| printable(p)).min_by_key(|p| rank(p))
}

/// Из готовых файлов одной детали — лучший формат последней выгрузки. G-code — только если больше ничего нет
fn current(files: &[PathBuf]) -> Option<&Path> {
    let all: Vec<(&Path, SystemTime)> = files
        .iter()
        .filter(|p| accepts(p) && !has_ext(p, "gcode"))
        .map(|p| (p.as_path(), crate::safe::mtime(p).unwrap_or(SystemTime::UNIX_EPOCH)))
        .collect();
    let newest = all.iter().map(|f| f.1).max();
    // STL и STEP одной версии сохраняют подряд, за минуту-две
    let same = |t: SystemTime| newest.and_then(|n| n.duration_since(t).ok()).is_some_and(|d| d < Duration::from_secs(120));
    // в 3MF — настройки слайсера, но деталь в нём та, что была: STL новее — печатать его
    let stl = all.iter().filter(|f| has_ext(f.0, "stl")).map(|f| f.1).max();
    let passed = |f: &&(&Path, SystemTime)| has_ext(f.0, "3mf") && Some(f.1) < stl;
    best(all.iter().filter(|f| same(f.1) && !passed(f)).map(|f| f.0)).or_else(|| best(files.iter().map(|p| p.as_path()).filter(|p| accepts(p))))
}

/// Что сделать, чтобы напечатать эти файлы
#[derive(Default)]
pub struct Plan {
    /// уже готовы — открыть
    pub ready: Vec<PathBuf>,
    /// модели, которые сначала сохраняет КОМПАС
    pub tasks: Vec<Task>,
    /// выгрузка и её модель, которую с тех пор поправили, — спросить, что печатать
    pub behind: Vec<(PathBuf, Task)>,
}

/// Собрать файлы в детали и для каждой выбрать, что печатать: от одной детали — один файл, и не вчерашний.
/// `near` — файлы того же проекта: по ним видно, не поправили ли модель после выгрузки
pub fn plan(files: &[PathBuf], kompas: bool, near: impl Fn(&Path) -> Vec<PathBuf>) -> Plan {
    let mut parts: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for f in files {
        let key = kompas::part_key(f);
        match parts.iter_mut().find(|p| p.0 == key) {
            Some(p) => p.1.push(f.clone()),
            None => parts.push((key, vec![f.clone()])),
        }
    }
    let mut out = Plan::default();
    for (_, files) in &parts {
        let near = near(&files[0]);
        let models = Models::of(near.iter().map(|p| p.as_path()));
        if let Some(m) = files.iter().find(|p| kompas && kompas::is_model(p)) {
            match models.ready(m) {
                Some(stl) => out.ready.push(stl),
                None => out.tasks.push(models.task(m, kompas::default_out(m, kompas::Format::Stl))),
            }
            continue;
        }
        // исходник другой программы слайсер не читает — берём его выгрузку из этого же проекта
        let made: Vec<PathBuf> = match files.iter().find(|p| kompas::is_source(p)) {
            Some(m) if current(files).is_none() => {
                let want = kompas::export_name(m).to_lowercase();
                near.iter().filter(|p| accepts(p) && p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase() == want)).cloned().collect()
            }
            _ => Vec::new(),
        };
        let files = if made.is_empty() { files } else { &made };
        let Some(pick) = current(files) else { continue };
        // 3MF из слайсера свеж настолько, насколько свеж STL, из которого он сделан
        let made_from = files.iter().find(|p| has_ext(pick, "3mf") && has_ext(p, "stl")).map(|p| p.as_path()).unwrap_or(pick);
        match models.newer(made_from) {
            // новый STL ложится на место того же устаревшего
            Some(m) => {
                let to = if has_ext(pick, "stl") { pick.to_path_buf() } else { kompas::default_out(m, kompas::Format::Stl) };
                out.behind.push((pick.to_path_buf(), models.task(m, to)));
            }
            None => out.ready.push(pick.to_path_buf()),
        }
    }
    // модель и её выгрузки могли прийти вместе, например с полки
    let mut seen = std::collections::HashSet::new();
    out.tasks.retain(|t| seen.insert(t.model.clone()));
    out.behind.retain(|b| seen.insert(b.1.model.clone()));
    let mut seen = std::collections::HashSet::new();
    out.ready.retain(|p| seen.insert(p.clone()));
    out
}

/// Установленные слайсеры; первый — тот, которым Windows открывает STL. Обходит Program Files — вызывать в фоне.
pub fn detect() -> Vec<Slicer> {
    let mut out: Vec<Slicer> = Vec::new();
    let mut add = |exe: PathBuf| {
        let Some(name) = known(&exe) else { return };
        if exe.is_file() && !out.iter().any(|s| s.name == name || s.exe == exe) {
            out.push(Slicer { name: name.to_string(), exe, own: false });
        }
    };
    for ext in [".stl", ".3mf"] {
        if let Some(p) = associated(ext) {
            add(p);
        }
    }
    let mut roots: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    roots.extend(dirs::data_local_dir().map(|d| d.join("Programs")));
    let subdirs = |d: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
        v.sort();
        v.reverse(); // «Creality Print 7.3» раньше, чем 6.0
        v
    };
    const HINTS: &[&str] = &[
        "creality", "orca", "bambu", "prusa", "anycubic", "elegoo", "qidi", "snapmaker", "superslicer", "flash", "cura", "idea",
        "simplify", "chitubox", "lychee", "slicer",
    ];
    let hinted = |name: &str| {
        let low = name.to_lowercase();
        HINTS.iter().any(|h| low.contains(h))
    };
    // сначала обычные места, потом список «Приложения» Windows: слайсер могли поставить на другой диск
    let usual = roots.iter().flat_map(|r| subdirs(r)).filter(|d| hinted(&d.file_name().unwrap_or_default().to_string_lossy()));
    let listed = crate::actions::installed().into_iter().filter(|(name, _)| hinted(name)).map(|(_, d)| d);
    for d in usual.chain(listed) {
        // exe лежит в самой папке программы или на уровень ниже (Prusa3D\PrusaSlicer, Creality\Creality Print 7.3)
        for dir in std::iter::once(d.clone()).chain(subdirs(&d)) {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
                    add(e.path());
                }
            }
        }
    }
    out
}

/// Поставить первым выбранный в настройках: по названию или по пути к программе
pub fn prefer(all: &mut Vec<Slicer>, want: &str) {
    if want.is_empty() {
        return;
    }
    let exe = PathBuf::from(want.trim_matches('"'));
    let i = all.iter().position(|s| s.name == want || s.exe == exe);
    let chosen = match i {
        Some(i) => Some(all.remove(i)),
        None if exe.is_file() => Some(Slicer {
            name: known(&exe).map(str::to_string).unwrap_or_else(|| exe.file_stem().unwrap_or_default().to_string_lossy().to_string()),
            exe,
            own: true,
        }),
        None => None, // программу удалили — остаётся найденный
    };
    if let Some(s) = chosen {
        all.insert(0, s);
    }
}

/// Программа, которой Windows открывает файлы с таким расширением
#[cfg(windows)]
fn associated(ext: &str) -> Option<PathBuf> {
    #[link(name = "shlwapi")]
    extern "system" {
        fn AssocQueryStringW(flags: u32, what: u32, assoc: *const u16, extra: *const u16, out: *mut u16, len: *mut u32) -> i32;
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (assoc, verb) = (wide(ext), wide("open"));
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: строки с нулём в конце, размер буфера передан; 2 — ASSOCSTR_EXECUTABLE
    let hr = unsafe { AssocQueryStringW(0, 2, assoc.as_ptr(), verb.as_ptr(), buf.as_mut_ptr(), &mut len) };
    let n = buf.iter().position(|c| *c == 0)?;
    (hr == 0 && n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

#[cfg(not(windows))]
fn associated(_ext: &str) -> Option<PathBuf> {
    None
}

/// Открыть модели в слайсере
pub fn open(s: &Slicer, files: &[PathBuf]) -> Result<(), String> {
    Command::new(&s.exe)
        .args(files)
        .current_dir(s.exe.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{} не запустился: {e}", s.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_best_format() {
        let v: Vec<PathBuf> = ["a.step", "a.stl", "a.pdf"].iter().map(PathBuf::from).collect();
        assert_eq!(best(v.iter().map(|p| p.as_path())), Some(Path::new("a.stl")));
        assert_eq!(best([Path::new("a.pdf")]), None);
        assert!(accepts(Path::new("x.STP")) && !accepts(Path::new("x.dxf")));
    }

    /// Папка с файлами: имя и сколько минут назад сохранён
    fn put(dir: &Path, list: &[(&str, u64)]) -> Vec<PathBuf> {
        let now = SystemTime::now();
        list.iter()
            .map(|(n, min)| {
                let p = dir.join(n);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(&p, "x").unwrap();
                std::fs::File::options().write(true).open(&p).unwrap().set_modified(now - Duration::from_secs(min * 60)).unwrap();
                p
            })
            .collect()
    }

    #[test]
    fn takes_the_last_export() {
        let dir = std::env::temp_dir().join(format!("verstak_current_{}", std::process::id()));
        let pick = |list: &[(&str, u64)]| current(&put(&dir, list)).map(|p| p.file_name().unwrap().to_string_lossy().to_string()).unwrap_or_default();
        assert_eq!(pick(&[("a.stl", 5), ("a.step", 4)]), "a.stl", "одна выгрузка — лучший формат");
        assert_eq!(pick(&[("a.stl", 3000), ("a.step", 4)]), "a.step", "STL от прошлой версии");
        assert_eq!(pick(&[("a.stl", 60), ("a.gcode", 1)]), "a.stl", "G-code делается из модели, а не наоборот");
        assert_eq!(pick(&[("a.stl", 60), ("a.3mf", 5)]), "a.3mf", "проект слайсера сделан из этого STL");
        assert_eq!(pick(&[("a.stl", 4), ("a.3mf", 5)]), "a.stl", "STL обновили после проекта слайсера");
        assert_eq!(pick(&[("a.gcode", 1)]), "a.gcode");
        assert_eq!(pick(&[("a.pdf", 1), ("a.m3d", 1)]), "");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn never_prints_an_outdated_export_silently() {
        let root = std::env::temp_dir().join(format!("verstak_plan_{}", std::process::id()));
        // что лежит в проекте, что отправили → «готово; выгрузить; спросить»
        let show = |list: &[(&str, u64)], send: &[&str], kompas: bool| {
            let _ = std::fs::remove_dir_all(&root);
            let all = put(&root, list);
            let send: Vec<PathBuf> = send.iter().map(|n| root.join(n)).collect();
            let p = plan(&send, kompas, |_| all.clone());
            let name = |p: &Path| p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            let join = |v: Vec<String>| v.join(",");
            format!(
                "{};{};{}",
                join(p.ready.iter().map(|p| name(p)).collect()),
                join(p.tasks.iter().map(|t| format!("{}>{}", name(&t.model), name(&t.out))).collect()),
                join(p.behind.iter().map(|(f, t)| format!("{}<{}>{}", name(f), name(&t.model), name(&t.out))).collect())
            )
        };
        let lid = [("cad/lid.m3d", 9), ("export/lid.stl", 2)];
        assert_eq!(show(&lid, &["export/lid.stl"], true), "export/lid.stl;;");
        assert_eq!(show(&lid, &["cad/lid.m3d"], true), "export/lid.stl;;", "готовый STL не делаем заново");
        assert_eq!(show(&lid, &["cad/lid.m3d", "export/lid.stl"], true), "export/lid.stl;;", "с полки — один раз");
        let old = [("cad/lid.m3d", 1), ("export/lid.stl", 20)];
        assert_eq!(show(&old, &["cad/lid.m3d"], true), ";cad/lid.m3d>export/lid.stl;", "модель поправили — сохраняем заново");
        assert_eq!(show(&old, &["export/lid.stl"], true), ";;export/lid.stl<cad/lid.m3d>export/lid.stl", "спросить");
        assert_eq!(show(&old, &["export/lid.stl"], false), ";;export/lid.stl<cad/lid.m3d>export/lid.stl");
        assert_eq!(show(&old, &["cad/lid.m3d", "export/lid.stl"], true), ";cad/lid.m3d>export/lid.stl;");
        // другие программы: своей выгрузки у Верстака для них нет, но устаревшее он заметит и готовый STL найдёт
        let other = [("cad/arm.f3d", 90), ("export/arm.stl", 20), ("cad/new.sldprt", 1)];
        assert_eq!(show(&other, &["cad/arm.f3d"], true), "export/arm.stl;;", "выгрузка из соседней папки");
        assert_eq!(show(&other, &["cad/new.sldprt"], true), ";;", "выгрузки ещё нет");
        let edited = [("cad/arm.f3d", 1), ("export/arm.stl", 20), ("export/arm.step", 20)];
        assert_eq!(show(&edited, &["export/arm.stl"], false), ";;export/arm.stl<cad/arm.f3d>export/arm.stl", "спросить");
        assert_eq!(show(&edited, &["export/arm.step"], false), "export/arm.step;;", "из STEP могли сделать саму модель");
        let closed = [("cad/arm.blend", 16), ("export/arm.stl", 20)];
        assert_eq!(show(&closed, &["export/arm.stl"], false), "export/arm.stl;;", "модель сохранили сразу после выгрузки");
        assert_eq!(show(&old, &["cad/lid.m3d"], false), ";;export/lid.stl<cad/lid.m3d>export/lid.stl", "КОМПАСа на этом компьютере нет");
        // проект слайсера сохранили позже модели, но из старого STL
        let slicer = [("cad/lid.m3d", 10), ("export/lid.stl", 20), ("export/lid.3mf", 5)];
        assert_eq!(show(&slicer, &["export/lid.3mf", "export/lid.stl"], true), ";;export/lid.3mf<cad/lid.m3d>export/lid.stl");
        assert_eq!(show(&slicer, &["cad/lid.m3d"], true), ";cad/lid.m3d>export/lid.stl;");
        // в проекте две разные детали с одним именем: чужой STL не берём
        let twins = [("lid.m3d", 30), ("cad/lid.m3d", 30), ("export/lid.stl", 2)];
        assert_eq!(show(&twins, &["cad/lid.m3d"], true), ";cad/lid.m3d>export/lid.stl;");
        // поправили деталь — сборка тоже другая, хотя сам её файл не менялся
        let asm = [("cad/box.a3d", 60), ("cad/plate.m3d", 1), ("export/box.stl", 30)];
        assert_eq!(show(&asm, &["cad/box.a3d"], true), ";cad/box.a3d>export/box.stl;");
        // деталь и сборка с одним именем рядом: у каждой свой STL
        let pair = [("cad/box.a3d", 60), ("cad/box.m3d", 60), ("export/box.stl", 30)];
        assert_eq!(show(&pair, &["cad/box.a3d", "cad/box.m3d"], true), "export/box.stl;cad/box.a3d>export/box (сборка).stl;");
        assert_eq!(show(&pair, &["cad/box.a3d"], false), ";;", "STL одноимённой детали — не сборка");
        assert_eq!(show(&pair, &["cad/box.m3d"], false), "export/box.stl;;");
        assert_eq!(show(&[("a.pdf", 1)], &["a.pdf"], true), ";;");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn chosen_slicer_goes_first() {
        let s = |n: &str| Slicer { name: n.into(), exe: PathBuf::from(format!("C:/x/{n}.exe")), own: false };
        let mut v = vec![s("Creality Print"), s("OrcaSlicer")];
        prefer(&mut v, "OrcaSlicer");
        assert_eq!(v[0].name, "OrcaSlicer");
        prefer(&mut v, "C:/нет/такого.exe");
        assert_eq!((v.len(), v[0].name.as_str()), (2, "OrcaSlicer"));
        // своя программа: выбранная из списка ещё раз, она снова находится
        let own = std::env::current_exe().unwrap();
        prefer(&mut v, &own.display().to_string());
        let again = v[0].setting();
        let mut v = vec![s("OrcaSlicer")];
        prefer(&mut v, &again);
        assert_eq!(v[0].exe, own);
        assert_eq!(v[1].setting(), "OrcaSlicer");
    }

    #[test]
    fn detection_finds_only_existing_programs() {
        for s in detect() {
            assert!(s.exe.is_file(), "{s:?}");
        }
    }
}
