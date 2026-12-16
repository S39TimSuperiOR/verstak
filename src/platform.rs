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

/// Эффект стекла Windows за прозрачными частями окна. Возвращает текст ошибки, если не поддерживается.
pub fn apply_effect(win: WindowRef, effect: &str) -> Result<(), String> {
    use window_vibrancy as wv;
    // сначала снимаем всё, что могло быть включено раньше
    let _ = wv::clear_blur(win);
    let _ = wv::clear_acrylic(win);
    let _ = wv::clear_mica(win);
    let r = match effect {
        "blur" => wv::apply_blur(win, None),
        "acrylic" => wv::apply_acrylic(win, Some((18, 18, 22, 90))),
        "mica" => wv::apply_mica(win, Some(true)),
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

/// Окно Windows «Выбор папки». Возвращает None, если закрыли без выбора.
#[cfg(windows)]
pub fn pick_folder(start: &str) -> Option<std::path::PathBuf> {
    let mut d = rfd::FileDialog::new().set_title("Папка проектов");
    let start = std::path::Path::new(start.trim());
    if start.is_dir() {
        d = d.set_directory(start);
    }
    d.pick_folder()
}

#[cfg(not(windows))]
pub fn pick_folder(_start: &str) -> Option<std::path::PathBuf> {
    None
}
