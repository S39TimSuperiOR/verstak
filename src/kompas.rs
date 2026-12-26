//! Модель КОМПАС-3D → STL или STEP. Формат .m3d слайсеры не читают, поэтому модель выгружает сам КОМПАС:
//! запускается его отдельная скрытая копия, открывает файл, сохраняет и закрывается.
//! Открытый у пользователя КОМПАС и сама модель не затрагиваются.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    Stl,
    Step,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Stl => "stl",
            Format::Step => "step",
        }
    }
}

fn has_ext(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn is_assembly(p: &Path) -> bool {
    has_ext(p, "a3d")
}

/// Деталь или сборка КОМПАСа
pub fn is_model(p: &Path) -> bool {
    has_ext(p, "m3d") || is_assembly(p)
}

/// Исходная модель любой программы. Поправили её после выгрузки — STL с тем же именем устарел
pub fn is_source(p: &Path) -> bool {
    // Fusion, SolidWorks, Inventor, Solid Edge, Creo и NX, CATIA, FreeCAD, Blender, OpenSCAD, Rhino, SketchUp, T-FLEX
    const OTHER: &[&str] = &[
        "f3d", "f3z", "sldprt", "sldasm", "ipt", "iam", "par", "psm", "prt", "catpart", "catproduct", "fcstd", "blend", "scad", "3dm", "skp", "grb",
    ];
    is_model(p) || OTHER.iter().any(|e| has_ext(p, e))
}

/// Имя, под которым ложится выгрузка. Сборка рядом с одноимённой деталью получает пометку: иначе у них был бы один STL на двоих
pub fn export_name(p: &Path) -> String {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "model".into());
    if is_assembly(p) && p.with_extension("m3d").is_file() { format!("{stem} (сборка)") } else { stem }
}

/// По этому ключу файлы собираются в одну деталь: та же папка и то же имя
pub fn part_key(p: &Path) -> PathBuf {
    let dir = p.parent().map(|d| d.to_string_lossy().to_lowercase()).unwrap_or_default();
    Path::new(&dir).join(export_name(p).to_lowercase())
}

/// Куда класть выгрузку: в export/ проекта (или stl/ для STL), если такая папка есть, иначе рядом с моделью
pub fn default_out(model: &Path, fmt: Format) -> PathBuf {
    let dir = model.parent().unwrap_or(Path::new("."));
    let name = format!("{}.{}", export_name(model), fmt.ext());
    let mut bases = vec![dir];
    // cad/деталь.m3d → export/ на уровень выше
    if dir.file_name().is_some_and(|n| crate::project::part_dir(&n.to_string_lossy())) {
        bases.extend(dir.parent());
    }
    let shelves: &[&str] = if fmt == Format::Stl { &["export", "stl", "exports"] } else { &["export", "step", "exports"] };
    bases
        .iter()
        .flat_map(|b| shelves.iter().map(|s| b.join(s)))
        .find(|d| d.is_dir())
        .unwrap_or_else(|| dir.to_path_buf())
        .join(name)
}

/// Версия модели: когда её сохранили и сколько она занимает. У сборки — по всем моделям проекта:
/// поправили деталь — сборка тоже другая. Записываем в свои STL, чтобы потом не печатать устаревшее.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stamp {
    time: u64,
    size: u64,
}

impl Stamp {
    const MARK: &'static str = "model=";

    fn of(model: &Path, models: &Models) -> Option<Stamp> {
        let one = |p: &Path| {
            let m = std::fs::metadata(p).ok()?;
            Some(Stamp { time: m.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs(), size: m.len() })
        };
        let mut all = one(model)?;
        if is_assembly(model) {
            for s in models.all.iter().filter(|m| m.1 != model && is_model(&m.1)).filter_map(|m| one(&m.1)) {
                all = Stamp { time: all.time.max(s.time), size: all.size + s.size };
            }
        }
        Some(all)
    }

    /// Флешки и архивы хранят время с точностью до двух секунд
    fn same(self, o: Stamp) -> bool {
        self.size == o.size && self.time.abs_diff(o.time) <= 2
    }

    /// Пометка для заголовка STL
    fn note(self) -> String {
        format!("{}{:x},{:x};", Self::MARK, self.time, self.size)
    }

    fn read(stl: &Path) -> Option<Stamp> {
        use std::io::Read;
        // прочитать файл, который лежит только в облаке, — значит скачать его; тогда хватит и времени
        if !has_ext(stl, "stl") || crate::safe::is_online_only(stl) {
            return None;
        }
        let mut head = [0u8; 80];
        std::fs::File::open(stl).ok()?.read_exact(&mut head).ok()?;
        let text = String::from_utf8_lossy(&head).to_string();
        let (time, size) = text.split_once(Self::MARK)?.1.split_once(';')?.0.split_once(',')?;
        Some(Stamp { time: u64::from_str_radix(time, 16).ok()?, size: u64::from_str_radix(size, 16).ok()? })
    }
}

/// Модели и STL одного проекта: по ним видно, свежая ли выгрузка
#[derive(Default)]
pub struct Models {
    /// имя выгрузки (в нижнем регистре) и сама модель
    all: Vec<(String, PathBuf)>,
    stl: Vec<PathBuf>,
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

impl Models {
    pub fn of<'a>(files: impl IntoIterator<Item = &'a Path>) -> Self {
        let mut m = Self::default();
        for p in files {
            if is_source(p) {
                m.all.push((export_name(p).to_lowercase(), p.to_path_buf()));
            } else if has_ext(p, "stl") {
                m.stl.push(p.to_path_buf());
            }
        }
        m
    }

    /// Выгрузка сделана из нынешней версии модели. Свои STL помнят версию точно, чужие сравниваем по времени
    fn fresh(&self, export: &Path, model: &Path) -> bool {
        let Some(now) = Stamp::of(model, self) else { return true };
        // модель часто сохраняют сразу после выгрузки — это одна и та же версия. КОМПАС пересохранит STL сам, лишний
        // вопрос не мешает; остальным программам верим дольше
        let slack = if is_model(model) { 30 } else { 300 };
        match Stamp::read(export) {
            Some(s) => s.same(now),
            None => crate::safe::mtime(export).and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).is_some_and(|t| now.time <= t.as_secs() + slack),
        }
    }

    /// Готовый STL нынешней версии модели, если он уже есть
    pub fn ready(&self, model: &Path) -> Option<PathBuf> {
        let name = export_name(model).to_lowercase();
        // в проекте две детали с одним именем: чужой STL может быть от другой — берём только свой, с пометкой
        let alone = !self.all.iter().any(|m| m.0 == name && m.1 != model && is_model(&m.1));
        let out = default_out(model, Format::Stl);
        std::iter::once(&out)
            .chain(self.stl.iter().filter(|p| stem(p) == name))
            .filter(|p| p.is_file() && (alone || Stamp::read(p).is_some()) && self.fresh(p, model))
            .max_by_key(|p| crate::safe::mtime(p))
            .cloned()
    }

    /// Модель, которую поправили после этой выгрузки. None — выгрузка свежая или модели к ней нет
    pub fn newer(&self, export: &Path) -> Option<&Path> {
        let name = stem(export);
        // готовый STEP часто сам служит основой для модели, STL и 3MF — нет
        let step = has_ext(export, "step") || has_ext(export, "stp");
        let same: Vec<&Path> = self.all.iter().filter(|m| m.0 == name && (is_model(&m.1) || !step)).map(|m| m.1.as_path()).collect();
        if is_source(export) || same.is_empty() {
            return None;
        }
        if Stamp::read(export).is_some() && same.iter().any(|m| self.fresh(export, m)) {
            return None;
        }
        same.into_iter().max_by_key(|m| crate::safe::mtime(m)).filter(|m| !self.fresh(export, m))
    }

    /// Задание на выгрузку: версию модели запоминаем до того, как её прочитает КОМПАС
    pub fn task(&self, model: &Path, out: PathBuf) -> Task {
        Task { model: model.to_path_buf(), out, stamp: Stamp::of(model, self) }
    }
}

/// Что выгрузить, куда и какую это версию модели
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub model: PathBuf,
    pub out: PathBuf,
    stamp: Option<Stamp>,
}

/// Выгрузить модели. Готовый файл на том же месте заменяется, прежний уходит в копии правок.
/// Возвращает готовые файлы и список неудач; ошибка — если не вышло ни одного файла.
pub fn export(tasks: &[Task], fmt: Format) -> Result<(Vec<PathBuf>, Option<String>), String> {
    // своя папка у каждого задания: их может идти несколько сразу
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("verstak-kompas-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| format!("временная папка: {e}"))?;
    let result = (|| {
        let ready = com::run(tasks, fmt, &tmp)?;
        let (mut done, mut errors) = (Vec::new(), Vec::new());
        for (t, r) in tasks.iter().zip(ready) {
            match r.and_then(|made| put(&made, t, fmt)) {
                Ok(p) => done.push(p),
                Err(e) => errors.push(format!("{}: {e}", t.model.file_name().unwrap_or_default().to_string_lossy())),
            }
        }
        let failed = (!errors.is_empty()).then(|| errors.join("; "));
        if done.is_empty() { Err(failed.unwrap_or_default()) } else { Ok((done, failed)) }
    })();
    let _ = std::fs::remove_dir_all(&tmp); // своя временная папка
    result
}

/// Переложить готовую выгрузку на место: старая — в копии, занятую программой не трогаем
fn put(made: &Path, t: &Task, fmt: Format) -> Result<PathBuf, String> {
    let out = t.out.as_path();
    let dir = out.parent().ok_or("нет папки")?;
    let name = out.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let part = dir.join(format!(".{name}.verstak-tmp"));
    let r = (|| {
        if fmt == Format::Stl {
            // КОМПАС пишет STL текстом — сохраняем двоичным: в несколько раз меньше. Заодно видно, что в нём есть тела
            let tris = crate::model3d::load_triangles(made).map_err(|e| format!("КОМПАС сохранил пустую модель ({e})"))?;
            crate::convert::write_stl(&tris, &part, &t.stamp.map(Stamp::note).unwrap_or_default())?;
        } else {
            std::fs::copy(made, &part).map_err(|e| format!("не записать в {}: {e}", dir.display()))?;
        }
        if out.exists() {
            crate::safe::backup(out)?;
        }
        if std::fs::rename(&part, out).is_ok() {
            return Ok(out.to_path_buf());
        }
        let dst = crate::shelf::free_path(dir, &name);
        std::fs::rename(&part, &dst).map(|_| dst).map_err(|e| format!("не записать {name}: {e}"))
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&part); // свой временный файл
    }
    r
}

pub use com::available;

#[cfg(not(windows))]
mod com {
    use super::*;
    pub fn available() -> bool {
        false
    }
    pub fn run(_: &[Task], _: Format, _: &Path) -> Result<Vec<Result<PathBuf, String>>, String> {
        Err("КОМПАС-3D работает только в Windows".into())
    }
}

#[cfg(windows)]
mod com {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use windows::core::{w, GUID, HSTRING, PCWSTR};
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Variant::VARIANT;

    pub(super) fn clsid() -> Option<GUID> {
        // SAFETY: обычный вызов COM со статической строкой
        unsafe { CLSIDFromProgID(w!("KOMPAS.Application.5")) }.ok()
    }

    /// КОМПАС-3D установлен
    pub fn available() -> bool {
        clsid().is_some()
    }

    /// Объект API КОМПАСа с вызовом по имени (позднее связывание)
    struct Obj(IDispatch);

    impl Obj {
        fn invoke(&self, name: &str, flags: DISPATCH_FLAGS, mut args: Vec<VARIANT>) -> Result<VARIANT, String> {
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            let names = [PCWSTR(wide.as_ptr())];
            let mut id = 0i32;
            args.reverse(); // COM ждёт аргументы с конца
            let mut put_id = -3i32; // DISPID_PROPERTYPUT
            let mut out = VARIANT::default();
            // SAFETY: строка, аргументы и результат живут до конца вызова; количество аргументов верное
            unsafe {
                self.0.GetIDsOfNames(&GUID::zeroed(), names.as_ptr(), 1, 0x400, &mut id).map_err(|e| format!("КОМПАС: нет «{name}»: {e}"))?;
                let mut p = DISPPARAMS { rgvarg: args.as_mut_ptr(), cArgs: args.len() as u32, ..Default::default() };
                if flags == DISPATCH_PROPERTYPUT {
                    p.rgdispidNamedArgs = &mut put_id;
                    p.cNamedArgs = 1;
                }
                self.0.Invoke(id, &GUID::zeroed(), 0x400, flags, &p, Some(&mut out), None, None).map_err(|e| format!("КОМПАС: {name}: {e}"))?;
            }
            Ok(out)
        }
        fn call(&self, name: &str, args: Vec<VARIANT>) -> Result<VARIANT, String> {
            self.invoke(name, DISPATCH_METHOD, args)
        }
        fn object(&self, name: &str) -> Result<Obj, String> {
            IDispatch::try_from(&self.call(name, vec![])?).map(Obj).map_err(|e| format!("КОМПАС: {name}: {e}"))
        }
        fn yes(&self, name: &str, args: Vec<VARIANT>) -> Result<bool, String> {
            bool::try_from(&self.call(name, args)?).map_err(|e| format!("КОМПАС: {name}: {e}"))
        }
        fn set(&self, name: &str, v: impl Into<VARIANT>) -> Result<(), String> {
            self.invoke(name, DISPATCH_PROPERTYPUT, vec![v.into()]).map(|_| ())
        }
        fn get(&self, name: &str) -> Result<VARIANT, String> {
            self.invoke(name, DISPATCH_PROPERTYGET, vec![])
        }
        /// Окно КОМПАСа на экране
        fn visible(&self) -> Option<bool> {
            self.get("Visible").ok().and_then(|v| bool::try_from(&v).ok())
        }
    }

    /// Наша скрытая копия КОМПАСа: закрывается вместе с этим объектом
    struct App {
        obj: Obj,
        done: Arc<AtomicBool>,
    }

    impl Drop for App {
        fn drop(&mut self) {
            // пока мы сохраняли, Windows могла отдать этой копии файл, по которому щёлкнули в Проводнике.
            // Тогда она показала окно и теперь принадлежит пользователю — не закрываем
            if self.obj.visible() != Some(true) {
                let _ = self.obj.call("Quit", vec![]);
            }
            self.done.store(true, Ordering::SeqCst);
        }
    }

    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: парный вызов к CoInitializeEx в этом же потоке
            unsafe { CoUninitialize() }
        }
    }

    /// Имя файла КОМПАСа: у разных выпусков оно разное (KOMPAS.Exe, kStudy.Exe…)
    pub(super) fn exe_name(id: &GUID) -> Option<String> {
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_CLASSES_ROOT, RRF_RT_REG_SZ};
        let key = HSTRING::from(format!("CLSID\\{{{id:?}}}\\LocalServer32"));
        let mut buf = [0u16; 1024];
        let mut size = std::mem::size_of_val(&buf) as u32;
        // SAFETY: строки и буфер живут до конца вызова, размер буфера в байтах верный
        unsafe { RegGetValueW(HKEY_CLASSES_ROOT, &key, None, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
        program(&String::from_utf16_lossy(&buf[..size as usize / 2]))
    }

    /// Программа из строки запуска: «"C:\…\KOMPAS.Exe" /automation» → kompas.exe
    pub(super) fn program(command: &str) -> Option<String> {
        let low = command.to_lowercase();
        let path = &low[..low.find(".exe")? + 4];
        Some(path.rsplit(['\\', '/', '"']).next()?.to_string())
    }

    /// Сколько копий программы сейчас запущено
    pub(super) fn copies(exe: &str) -> usize {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::*;
        let mut n = 0;
        // SAFETY: снимок списка процессов закрываем сами, размер структуры указан
        unsafe {
            let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return 0 };
            let mut p = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(all, &mut p).is_ok();
            while more {
                let len = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                n += (String::from_utf16_lossy(&p.szExeFile[..len]).to_lowercase() == exe) as usize;
                more = Process32NextW(all, &mut p).is_ok();
            }
            let _ = CloseHandle(all);
        }
        n
    }

    /// КОМПАС изредка падает прямо при запуске, и со второго раза всё получается. Но если он не упал, а ждёт
    /// ответа на какой-то вопрос (например, о лицензии), вторую копию не запускаем
    pub(super) fn twice<T, E>(mut make: impl FnMut() -> Result<T, E>, copies: impl Fn() -> usize) -> Result<T, E> {
        let before = copies();
        make().or_else(|e| if copies() > before { Err(e) } else { make() })
    }

    fn start() -> Result<App, String> {
        let id = clsid().ok_or("КОМПАС-3D не найден на этом компьютере")?;
        let exe = exe_name(&id);
        // SAFETY: COM уже включён в этом потоке; отдельный процесс КОМПАСа
        let make = || unsafe { CoCreateInstance::<_, IDispatch>(&id, None, CLSCTX_LOCAL_SERVER) };
        let app = twice(make, || exe.as_deref().map_or(0, copies))
            .map_err(|e| format!("КОМПАС не запустился. Попробуй ещё раз или сохрани деталь в STL из него самого ({e})"))?;
        let app = App { obj: Obj(app), done: Arc::new(AtomicBool::new(false)) };
        // КОМПАС на каждый запрос запускает новую скрытую копию; сразу после запуска она может ещё не отвечать
        for _ in 0..25 {
            match app.obj.visible() {
                Some(false) => return Ok(app),
                // дали видимую — это окно пользователя
                Some(true) => return Err("КОМПАС занят: сохрани деталь в STL из него самого".into()),
                None => std::thread::sleep(Duration::from_millis(200)),
            }
        }
        Err("КОМПАС запустился, но не отвечает".into())
    }

    pub fn run(tasks: &[Task], fmt: Format, tmp: &Path) -> Result<Vec<Result<PathBuf, String>>, String> {
        // SAFETY: рабочий поток без окон; парный CoUninitialize — в Drop
        let _com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok().then_some(Com);
        let app = start()?;
        watchdog(&app, tasks.len())?;
        Ok(tasks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let dir = tmp.join(i.to_string());
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                one(&app.obj, &t.model, &dir, fmt)
            })
            .collect())
    }

    fn one(app: &Obj, model: &Path, dir: &Path, fmt: Format) -> Result<PathBuf, String> {
        let name = model.file_name().ok_or("нет имени")?;
        // деталь открываем копией: оригинал может быть открыт в КОМПАСе. Сборка ссылается на детали рядом — её на месте
        let src = if model.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3d")) {
            let copy = dir.join(name);
            std::fs::copy(model, &copy).map_err(|e| format!("не прочитать модель: {e}"))?;
            copy
        } else {
            model.to_path_buf()
        };
        let out = dir.join(Path::new(name).with_extension(fmt.ext()));
        let doc = app.object("Document3D")?;
        if !doc.yes("Open", vec![src.display().to_string().as_str().into(), true.into()])? {
            return Err("КОМПАС не открыл модель (другая версия или файл повреждён)".into());
        }
        let r = (|| {
            let p = doc.object("AdditionFormatParam")?;
            let _ = p.call("Init", vec![]);
            match fmt {
                Format::Stl => {
                    p.set("format", 6i16)?;
                    // прогиб не больше 0,02 мм: на печати грани не видны
                    p.set("stepType", 1i16)?;
                    p.set("step", 0.02f64)?;
                }
                Format::Step => p.set("format", 3i16)?,
            }
            if !doc.yes("SaveAsToAdditionFormat", vec![out.display().to_string().as_str().into(), p.0.into()])? {
                return Err("КОМПАС не сохранил модель в этот формат".to_string());
            }
            Ok(out.clone())
        })();
        let _ = doc.call("close", vec![]);
        r
    }

    /// Скрытый КОМПАС может ждать ответа на вопрос, которого никто не видит, — тогда через несколько минут закрываем
    /// его (только эту, запущенную нами копию), и задание завершается ошибкой, а не висит вечно.
    fn watchdog(app: &App, n: usize) -> Result<(), String> {
        use windows::Win32::Foundation::{CloseHandle, HWND};
        use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindowVisible};
        let hwnd = app.obj.call("ksGetHWindow", vec![]).ok().and_then(|h| i64::try_from(&h).ok()).filter(|h| *h != 0);
        let hwnd = hwnd.ok_or("КОМПАС запустился, но не отвечает")?;
        let mut pid = 0u32;
        // SAFETY: только чтение номера процесса по окну
        unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid)) };
        let done = app.done.clone();
        let until = Instant::now() + Duration::from_secs(300 + 60 * n as u64);
        std::thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                if Instant::now() > until && pid != 0 {
                    // SAFETY: pid — скрытая копия КОМПАСа, которую запустили мы и которая не ответила.
                    // Окно на экране — значит, с ней уже работает пользователь: не трогаем
                    unsafe {
                        if IsWindowVisible(HWND(hwnd as *mut _)).as_bool() {
                            return;
                        }
                        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                            let _ = TerminateProcess(h, 1);
                            let _ = CloseHandle(h);
                        }
                    }
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_goes_to_the_project_shelf() {
        let root = std::env::temp_dir().join(format!("verstak_kompas_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("case/cad")).unwrap();
        std::fs::create_dir_all(root.join("case/export")).unwrap();
        std::fs::create_dir_all(root.join("parts")).unwrap();
        assert_eq!(default_out(&root.join("case/cad/lid.m3d"), Format::Stl), root.join("case").join("export").join("lid.stl"));
        assert_eq!(default_out(&root.join("parts/pin.m3d"), Format::Step), root.join("parts").join("pin.step"));
        assert!(is_model(Path::new("a.M3D")) && is_model(Path::new("a.a3d")) && !is_model(Path::new("a.stl")));
        // сборка рядом с одноимённой деталью не затирает её выгрузку
        std::fs::write(root.join("parts/box.a3d"), "x").unwrap();
        assert_eq!(default_out(&root.join("parts/box.a3d"), Format::Stl), root.join("parts").join("box.stl"));
        std::fs::write(root.join("parts/box.m3d"), "x").unwrap();
        assert_eq!(default_out(&root.join("parts/box.a3d"), Format::Stl), root.join("parts").join("box (сборка).stl"));
        assert_ne!(part_key(&root.join("parts/box.a3d")), part_key(&root.join("parts/Box.STL")));
        assert_eq!(part_key(&root.join("parts/box.m3d")), part_key(&root.join("parts/Box.STL")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn starts_again_only_after_a_crash() {
        use std::cell::Cell;
        // сколько раз не выходит, сколько копий осталось висеть → (вышло ли, сколько было попыток)
        let run = |fails: u32, hang: usize| {
            let tries = Cell::new(0);
            let make = || {
                tries.set(tries.get() + 1);
                if tries.get() > fails { Ok(()) } else { Err(()) }
            };
            let r = com::twice(make, || 1 + if tries.get() > 0 { hang } else { 0 });
            (r.is_ok(), tries.get())
        };
        assert_eq!(run(0, 1), (true, 1));
        assert_eq!(run(1, 0), (true, 2), "упал — ещё раз");
        assert_eq!(run(1, 1), (false, 1), "не упал, а висит — второй не нужен");
        assert_eq!(run(9, 0), (false, 2), "не больше двух раз");
        assert_eq!(com::program(r#""C:\Program Files\ASCON\KOMPAS-3D v25 Study\Bin\kStudy.Exe""#).as_deref(), Some("kstudy.exe"));
        assert_eq!(com::program(r"D:\KOMPAS\Bin\KOMPAS.EXE /automation").as_deref(), Some("kompas.exe"));
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_lowercase();
        assert!(com::copies(&me) >= 1 && com::copies("нет такой программы.exe") == 0);
        if let Some(id) = com::clsid() {
            assert!(com::exe_name(&id).is_some_and(|e| e.ends_with(".exe")), "КОМПАС стоит — имя его программы известно");
        }
    }

    #[test]
    fn stl_remembers_the_model_it_was_made_from() {
        let root = std::env::temp_dir().join(format!("verstak_stamp_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (model, made, out) = (root.join("lid.m3d"), root.join("made.stl"), root.join("lid.stl"));
        std::fs::write(&model, "v1").unwrap();
        crate::convert::write_stl(&[[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]], &made, "").unwrap();
        let models = || Models::of([model.as_path(), out.as_path()]);
        let task = models().task(&model, out.clone());
        assert_eq!(put(&made, &task, Format::Stl).unwrap(), out);
        assert_eq!(crate::model3d::load_triangles(&out).unwrap().len(), 1, "пометка не мешает читать STL");
        assert_eq!((Stamp::read(&out), Stamp::read(&made)), (task.stamp, None));
        assert_eq!((models().ready(&model), models().newer(&out)), (Some(out.clone()), None));
        // STL лежит только в облаке: ради пометки его не скачиваем
        #[cfg(windows)]
        {
            use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE};
            // SAFETY: атрибут ставим своему временному файлу
            let set = |a| unsafe { SetFileAttributesW(&windows::core::HSTRING::from(out.as_os_str()), a) }.unwrap();
            set(FILE_ATTRIBUTE_OFFLINE);
            assert_eq!((Stamp::read(&out), models().newer(&out)), (None, None));
            set(FILE_ATTRIBUTE_NORMAL);
        }
        // модель заменили другой версией со старой датой — по времени файла этого не видно
        let old = SystemTime::now() - std::time::Duration::from_secs(90_000);
        std::fs::write(&model, "версия 2").unwrap();
        std::fs::File::options().write(true).open(&model).unwrap().set_modified(old).unwrap();
        assert_eq!((models().ready(&model), models().newer(&out)), (None, Some(model.as_path())));
        // пустая выгрузка: понятная ошибка, прежний STL на месте, временных файлов нет
        crate::convert::write_stl(&[], &made, "").unwrap();
        assert!(put(&made, &task, Format::Stl).unwrap_err().contains("пустую модель"));
        assert_eq!(crate::model3d::load_triangles(&out).unwrap().len(), 1);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 3);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
