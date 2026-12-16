//! Рабочая область экрана (без панели задач) — чтобы прижать окно к правому краю.

/// Рабочая область основного монитора в физических пикселях: (left, top, right, bottom).
#[cfg(windows)]
pub fn work_area_px() -> Option<(i32, i32, i32, i32)> {
    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut core::ffi::c_void, win_ini: u32) -> i32;
    }
    const SPI_GETWORKAREA: u32 = 0x0030;
    let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: SPI_GETWORKAREA пишет ровно одну структуру RECT по переданному указателю.
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut Rect as *mut _, 0) };
    (ok != 0 && r.right > r.left && r.bottom > r.top).then_some((r.left, r.top, r.right, r.bottom))
}

#[cfg(not(windows))]
pub fn work_area_px() -> Option<(i32, i32, i32, i32)> {
    None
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
