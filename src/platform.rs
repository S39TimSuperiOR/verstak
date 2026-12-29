//! Рабочая область экрана (без панели задач) — чтобы прижать окно к правому краю.

/// Рабочие области всех мониторов в физических пикселях: ((left, top, right, bottom), основной?)
#[cfg(windows)]
pub fn monitors_px() -> Vec<((i32, i32, i32, i32), bool)> {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct R {
        l: i32,
        t: i32,
        r: i32,
        b: i32,
    }
    #[repr(C)]
    #[allow(dead_code)] // поле mon есть в MONITORINFO, но нам не нужно
    struct MonitorInfo {
        cb: u32,
        mon: R,
        work: R,
        flags: u32,
    }
    type List = Vec<((i32, i32, i32, i32), bool)>;
    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplayMonitors(hdc: isize, clip: *const R, cb: unsafe extern "system" fn(isize, isize, *mut R, isize) -> i32, data: isize) -> i32;
        fn GetMonitorInfoW(hmon: isize, info: *mut MonitorInfo) -> i32;
    }
    // SAFETY: data — указатель на наш Vec, живой всё время вызова EnumDisplayMonitors;
    // MonitorInfo совпадает с MONITORINFO (cbSize задан).
    unsafe extern "system" fn each(hmon: isize, _hdc: isize, _r: *mut R, data: isize) -> i32 {
        let list = &mut *(data as *mut List);
        let mut mi = MonitorInfo { cb: std::mem::size_of::<MonitorInfo>() as u32, mon: R::default(), work: R::default(), flags: 0 };
        if GetMonitorInfoW(hmon, &mut mi) != 0 && mi.work.r > mi.work.l && mi.work.b > mi.work.t {
            list.push(((mi.work.l, mi.work.t, mi.work.r, mi.work.b), mi.flags & 1 != 0));
        }
        1
    }
    let mut list: List = Vec::new();
    // SAFETY: см. выше; без hdc и обрезки — перечисляются все мониторы
    unsafe {
        EnumDisplayMonitors(0, std::ptr::null(), each, &mut list as *mut List as isize);
    }
    list
}

#[cfg(not(windows))]
pub fn monitors_px() -> Vec<((i32, i32, i32, i32), bool)> {
    Vec::new()
}

/// Экран для панели: "primary" — основной, иначе — самый правый (язычок всегда у правого края
/// всего рабочего стола, а не на стыке двух мониторов).
/// Прямоугольник в пикселях: (left, top, right, bottom)
pub type Area = (i32, i32, i32, i32);

pub fn pick_monitor(list: &[(Area, bool)], mode: &str) -> Option<Area> {
    if mode == "primary" {
        if let Some(m) = list.iter().find(|m| m.1) {
            return Some(m.0);
        }
    }
    // самый правый край; при равенстве — основной, потом верхний
    list.iter().max_by_key(|m| (m.0 .2, m.1, -m.0 .1)).map(|m| m.0)
}

/// Рабочая область экрана для панели в физических пикселях: (left, top, right, bottom).
pub fn work_area_px(mode: &str) -> Option<(i32, i32, i32, i32)> {
    pick_monitor(&monitors_px(), mode)
}

#[cfg(test)]
mod tests {
    use super::pick_monitor;

    #[test]
    fn rightmost_monitor_wins() {
        // ноутбук основной слева, монитор справа
        let l = [((0, 0, 1920, 1032), true), ((1920, 0, 4480, 1400), false)];
        assert_eq!(pick_monitor(&l, "right"), Some((1920, 0, 4480, 1400)));
        assert_eq!(pick_monitor(&l, "primary"), Some((0, 0, 1920, 1032)));
        // основной справа, второй слева (отрицательные координаты)
        let l = [((-1920, 0, 0, 1040), false), ((0, 0, 2560, 1400), true)];
        assert_eq!(pick_monitor(&l, "right"), Some((0, 0, 2560, 1400)));
        assert_eq!(pick_monitor(&[], "right"), None);
    }

    /// Своя «оконная станция» — это и свой буфер обмена: настоящий тест не трогает.
    /// Только отдельно, станция меняется у всего процесса: cargo test -- --ignored passwords_stay_out
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn passwords_stay_out_of_clipboard_history() {
        use super::{clip_private, clip_seq};
        #[link(name = "user32")]
        extern "system" {
            fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, sec: isize) -> isize;
            fn SetProcessWindowStation(h: isize) -> i32;
            fn OpenClipboard(hwnd: isize) -> i32;
            fn EmptyClipboard() -> i32;
            fn SetClipboardData(format: u32, mem: isize) -> isize;
            fn CloseClipboard() -> i32;
            fn RegisterClipboardFormatW(name: *const u16) -> u32;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GlobalAlloc(flags: u32, size: usize) -> isize;
            fn GlobalLock(mem: isize) -> *mut u8;
            fn GlobalUnlock(mem: isize) -> i32;
        }
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // SAFETY: тест работает со своим буфером обмена; память под данные выделена и заполнена в пределах размера
        unsafe {
            let station = CreateWindowStationW(std::ptr::null(), 0, 0x37F, 0);
            assert!(station != 0 && SetProcessWindowStation(station) != 0, "своя станция не создалась");
            let put = |extra: Option<(&str, u32)>| {
                let mem = |bytes: &[u8]| {
                    let h = GlobalAlloc(2, bytes.len());
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(h), bytes.len());
                    GlobalUnlock(h);
                    h
                };
                assert!(OpenClipboard(0) != 0 && EmptyClipboard() != 0);
                let text: Vec<u8> = wide("секрет").iter().flat_map(|c| c.to_le_bytes()).collect();
                assert!(SetClipboardData(13, mem(&text)) != 0);
                if let Some((format, value)) = extra {
                    assert!(SetClipboardData(RegisterClipboardFormatW(wide(format).as_ptr()), mem(&value.to_le_bytes())) != 0);
                }
                CloseClipboard();
            };
            let before = clip_seq();
            put(None);
            assert_ne!(clip_seq(), before, "новое копирование видно по номеру");
            assert_eq!(clip_private(), Some(false));
            assert_eq!(arboard::Clipboard::new().unwrap().get_text().unwrap(), "секрет");
            for (format, value, private) in [
                ("ExcludeClipboardContentFromMonitorProcessing", 1, true),
                ("Clipboard Viewer Ignore", 1, true),
                ("CanIncludeInClipboardHistory", 0, true),
                ("CanIncludeInClipboardHistory", 1, false),
            ] {
                put(Some((format, value)));
                assert_eq!(clip_private(), Some(private), "{format} = {value}");
            }
        }
    }
}

/// Сохранённый дескриптор окна — чтобы включать/выключать стекло из настроек.
#[derive(Clone, Copy)]
pub struct WindowRef(pub raw_window_handle::RawWindowHandle);

impl raw_window_handle::HasWindowHandle for WindowRef {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        // SAFETY: окно живёт столько же, сколько приложение, а дескриптор берём из eframe при старте.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(self.0) })
    }
}

/// Эффект стекла Windows за прозрачными частями окна, под цвет темы. Возвращает текст ошибки, если не поддерживается.
pub fn apply_effect(win: WindowRef, effect: &str, light: bool) -> Result<(), String> {
    use window_vibrancy as wv;
    // сначала снимаем всё, что могло быть включено раньше
    let _ = wv::clear_blur(win);
    let _ = wv::clear_acrylic(win);
    let _ = wv::clear_mica(win);
    let r = match effect {
        "blur" => wv::apply_blur(win, None),
        "acrylic" => wv::apply_acrylic(win, Some(if light { (243, 239, 231, 150) } else { (18, 18, 22, 90) })),
        "mica" => wv::apply_mica(win, Some(!light)),
        _ => return Ok(()),
    };
    r.map_err(|e| e.to_string())
}

/// Windows 11 скругляет углы окна и рисует вокруг него рамку — у язычка и панели это лишний
/// серый ободок. В режиме панели отключаем, в обычном окне возвращаем как было.
#[cfg(windows)]
pub fn set_plain_frame(win: WindowRef, plain: bool) {
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const core::ffi::c_void, size: u32) -> i32;
    }
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    let raw_window_handle::RawWindowHandle::Win32(h) = win.0 else { return };
    let hwnd = h.hwnd.get();
    // 1 — не скруглять, 0 — как решит система; 0xFFFFFFFE — без рамки, 0xFFFFFFFF — рамка по умолчанию
    let corner: u32 = if plain { 1 } else { 0 };
    let border: u32 = if plain { 0xFFFF_FFFE } else { 0xFFFF_FFFF };
    // SAFETY: hwnd — живое окно eframe; передаём указатель на u32 и его размер. На Windows 10
    // этих атрибутов нет — функция просто вернёт ошибку, её игнорируем.
    unsafe {
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const u32 as *const _, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const u32 as *const _, 4);
    }
}

#[cfg(not(windows))]
pub fn set_plain_frame(_win: WindowRef, _plain: bool) {}

/// Windows рисует тень вокруг всего прямоугольника окна, а видна в нём только скруглённая панель: получался второй,
/// угловатый контур. egui включает эту тень у каждого окна без рамки — выключаем; повторный вызов ничего не делает.
#[cfg(windows)]
pub fn no_shadow(frame: &eframe::Frame) {
    use winit::platform::windows::WindowExtWindows;
    if let Some(w) = frame.winit_window() {
        w.set_undecorated_shadow(false);
    }
}

#[cfg(not(windows))]
pub fn no_shadow(_frame: &eframe::Frame) {}

/// Не дать Windows молча выключить компьютер, пока есть что терять (несохранённые правки, недописанная флешка):
/// она покажет причину `why`, и человек решит сам. None — держать больше нечего. Вызывать из потока окна.
#[cfg(windows)]
pub fn hold_shutdown(win: WindowRef, why: Option<&str>) {
    use std::sync::atomic::{AtomicBool, Ordering};
    #[link(name = "comctl32")]
    extern "system" {
        fn SetWindowSubclass(hwnd: isize, f: unsafe extern "system" fn(isize, u32, usize, isize, usize, usize) -> isize, id: usize, data: usize) -> i32;
        fn DefSubclassProc(hwnd: isize, msg: u32, w: usize, l: isize) -> isize;
    }
    #[link(name = "user32")]
    extern "system" {
        fn ShutdownBlockReasonCreate(hwnd: isize, reason: *const u16) -> i32;
        fn ShutdownBlockReasonDestroy(hwnd: isize) -> i32;
    }
    static HOLD: AtomicBool = AtomicBool::new(false);
    // SAFETY: Windows зовёт эту функцию вместо оконной; всё, кроме вопроса о выключении, передаём дальше как есть
    unsafe extern "system" fn answer(hwnd: isize, msg: u32, w: usize, l: isize, _id: usize, _data: usize) -> isize {
        const WM_QUERYENDSESSION: u32 = 0x11;
        if msg == WM_QUERYENDSESSION && HOLD.load(Ordering::SeqCst) {
            return 0;
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
    let raw_window_handle::RawWindowHandle::Win32(h) = win.0 else { return };
    let hwnd = h.hwnd.get();
    HOLD.store(why.is_some(), Ordering::SeqCst);
    // SAFETY: hwnd — живое окно eframe, вызываем из его же потока; строка с нулём на конце живёт до конца вызова.
    // Повторный SetWindowSubclass с тем же номером ничего не меняет
    unsafe {
        match why {
            Some(text) => {
                let text: Vec<u16> = text.encode_utf16().take(200).chain([0]).collect();
                SetWindowSubclass(hwnd, answer, 1, 0);
                ShutdownBlockReasonCreate(hwnd, text.as_ptr());
            }
            None => {
                ShutdownBlockReasonDestroy(hwnd);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn hold_shutdown(_win: WindowRef, _why: Option<&str>) {}

/// Окно Windows «Выбор папки». Возвращает None, если закрыли без выбора.
#[cfg(windows)]
pub fn pick_folder(title: &str, start: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut d = rfd::FileDialog::new().set_title(title);
    if start.is_dir() {
        d = d.set_directory(start);
    }
    d.pick_folder()
}

/// Выбор программы (.exe)
#[cfg(windows)]
pub fn pick_program(title: &str) -> Option<std::path::PathBuf> {
    let mut d = rfd::FileDialog::new().set_title(title).add_filter("Программа", &["exe"]);
    if let Some(p) = std::env::var_os("ProgramFiles") {
        d = d.set_directory(p);
    }
    d.pick_file()
}

#[cfg(not(windows))]
pub fn pick_folder(_title: &str, _start: &std::path::Path) -> Option<std::path::PathBuf> {
    None
}

#[cfg(not(windows))]
pub fn pick_program(_title: &str) -> Option<std::path::PathBuf> {
    None
}

/// Сообщение, когда своего окна ещё нет: без него программа «просто не запускается»
#[cfg(windows)]
pub fn alert(text: &str) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    // SAFETY: обычное окно сообщения, строки живут до его закрытия
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("Верстак"), MB_OK | MB_ICONERROR) };
}

#[cfg(not(windows))]
pub fn alert(text: &str) {
    eprintln!("{text}");
}

/// Windows уже выключается или завершает сеанс
#[cfg(windows)]
pub fn shutting_down() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    // SAFETY: просто вопрос к системе
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

#[cfg(not(windows))]
pub fn shutting_down() -> bool {
    false
}

/// У сторожа (см. reopen.rs) окна нет: передаём право выйти вперёд Верстаку, которого он запустил, и убираем
/// «часики» у курсора — Windows держит их, пока программа не спросит про сообщения
#[cfg(windows)]
pub fn hand_over(pid: u32) {
    use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, PeekMessageW, MSG, PM_REMOVE};
    // SAFETY: обычные вызовы; сообщений у сторожа нет, и PeekMessageW их не ждёт
    unsafe {
        let _ = AllowSetForegroundWindow(pid);
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_REMOVE);
    }
}

#[cfg(not(windows))]
pub fn hand_over(_pid: u32) {}

/// Включены ли в Windows «Эффекты анимации» (Параметры → Специальные возможности). Выключены — и мы ничего не двигаем
#[cfg(windows)]
pub fn animations() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut on = windows::core::BOOL(1);
    // SAFETY: Windows пишет одно значение BOOL по этому адресу
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    on.as_bool()
}

#[cfg(not(windows))]
pub fn animations() -> bool {
    true
}

/// Номер содержимого буфера обмена: меняется при каждом копировании. Сам буфер при этом не занимаем
#[cfg(windows)]
pub fn clip_seq() -> u32 {
    #[link(name = "user32")]
    extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
    }
    // SAFETY: функция без параметров
    unsafe { GetClipboardSequenceNumber() }
}

/// Скопировавшая программа просит не запоминать это — так менеджеры паролей и браузеры помечают пароли.
/// None — буфер сейчас занят другой программой, спросить позже
#[cfg(windows)]
pub fn clip_private() -> Option<bool> {
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn OpenClipboard(hwnd: isize) -> i32;
        fn GetClipboardData(format: u32) -> isize;
        fn CloseClipboard() -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalLock(mem: isize) -> *mut u8;
        fn GlobalUnlock(mem: isize) -> i32;
        fn GlobalSize(mem: isize) -> usize;
    }
    // SAFETY: имена форматов — строки с нулём в конце; память из буфера читаем между GlobalLock и GlobalUnlock, не дальше её размера
    unsafe {
        let format = |name: &str| RegisterClipboardFormatW(name.encode_utf16().chain([0]).collect::<Vec<u16>>().as_ptr());
        if ["ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore"].iter().any(|n| IsClipboardFormatAvailable(format(n)) != 0) {
            return Some(true);
        }
        let history = format("CanIncludeInClipboardHistory");
        if IsClipboardFormatAvailable(history) == 0 {
            return Some(false);
        }
        if OpenClipboard(0) == 0 {
            return None;
        }
        // внутри число: 0 — не запоминать
        let mem = GetClipboardData(history);
        let p = if mem == 0 { std::ptr::null_mut() } else { GlobalLock(mem) };
        let private = !p.is_null() && GlobalSize(mem) >= 4 && p.cast::<u32>().read_unaligned() == 0;
        if !p.is_null() {
            GlobalUnlock(mem);
        }
        CloseClipboard();
        Some(private)
    }
}

#[cfg(not(windows))]
pub fn clip_seq() -> u32 {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(windows))]
pub fn clip_private() -> Option<bool> {
    Some(false)
}
