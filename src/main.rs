// Без чёрного окна консоли в release-сборке на Windows
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod backup;
mod app;
mod code;
mod config;
mod convert;
mod docx;
mod editors;
mod fresh;
mod git;
mod github_ui;
mod help;
mod kompas;
mod lock;
mod platform;
mod index;
mod model3d;
mod office;
mod ooxml;
mod pcb;
mod preview;
mod project;
mod recent;
mod reopen;
mod safe;
mod search;
mod shelf;
mod slicer;
mod templates;
mod theme;
mod thumbs;
mod update;
mod usb_ui;
mod watch;
mod work;
mod xlsx;

/// Файл-флаг: второй запуск просит уже работающий Верстак показать панель
pub fn show_request_path() -> std::path::PathBuf {
    config::app_dir().join("show.req")
}

/// Журнал аварий: в release-сборке нет консоли, поэтому ошибку пишем в файл
pub fn crash_log_path() -> std::path::PathBuf {
    config::app_dir().join("crash.log")
}

pub fn log_crash(text: &str) {
    let msg = format!("==== {} · Верстак {}\n{text}\n\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), env!("CARGO_PKG_VERSION"));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crash_log_path()) {
        use std::io::Write;
        let _ = f.write_all(msg.as_bytes());
    }
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log_crash(&format!("{info}\n{}", std::backtrace::Backtrace::force_capture()));
        default(info);
    }));
}

fn icon() -> Option<eframe::egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.to_rgba8();
    Some(eframe::egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() })
}

/// Проверка собранного exe без окна (для сборки релиза на GitHub): иконка, шаблоны, настройки, PDFium.
/// Код выхода 0 — всё в порядке.
fn self_test() -> i32 {
    let mut fails = Vec::new();
    if icon().is_none() {
        fails.push("иконка не читается".to_string());
    }
    let dir = std::env::temp_dir().join(format!("verstak-selftest-{}", std::process::id()));
    match templates::install_builtin(&dir) {
        Ok(()) => {
            let (t, errs) = templates::load_all(&dir);
            if t.len() < 5 || !errs.is_empty() {
                fails.push(format!("шаблоны: {} шт., ошибки: {errs:?}", t.len()));
            }
        }
        Err(e) => fails.push(format!("шаблоны: {e}")),
    }
    let _ = std::fs::remove_dir_all(&dir);
    if toml::to_string(&config::Config::default()).is_err() {
        fails.push("настройки не сохраняются".into());
    }
    // PDFium проверяем, только если сказали, где он (на сборке релиза)
    if std::env::var_os("VERSTAK_PDFIUM").is_some() {
        if let Err(e) = preview::bind_pdfium() {
            fails.push(format!("PDFium: {e}"));
        }
    }
    if fails.is_empty() {
        println!("Верстак {}: self-test ok", env!("CARGO_PKG_VERSION"));
        0
    } else {
        eprintln!("self-test: {}", fails.join("; "));
        1
    }
}

fn main() -> eframe::Result<()> {
    let asked = |what: &str| std::env::args_os().any(|a| a == what);
    if asked("--self-test") {
        std::process::exit(self_test());
    }
    if asked("--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // в отладочной сборке сторожа нет: отладчику нужен сам Верстак
    if !cfg!(debug_assertions) && !asked(reopen::WINDOW) {
        if let Some(code) = reopen::guard() {
            std::process::exit(code);
        }
    }
    let born = std::time::Instant::now();
    // Один экземпляр: держим блокировку файла всё время работы.
    let _ = std::fs::create_dir_all(config::app_dir());
    install_panic_hook();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(config::app_dir().join("instance.lock"));
    let _lock = match lock {
        Ok(f) => match f.try_lock() {
            Ok(()) => Some(f),
            Err(_) => {
                // уже запущен — попросим его выдвинуть панель и выйдем
                let _ = std::fs::write(show_request_path(), b"1");
                return Ok(());
            }
        },
        Err(_) => None,
    };
    reopen::begin();
    let fell = reopen::after_fall().is_some();

    let drawer = config::Config::load().dock_right;
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("Верстак — проекты")
        .with_app_id("verstak")
        .with_transparent(true);
    if let Some(i) = icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(i));
    }
    viewport = if drawer {
        // старт свёрнутым язычком; точное место выставится в первом кадре
        // фоновый режим: без кнопки на панели задач, поверх окон
        viewport
            .with_decorations(false)
            .with_always_on_top()
            // язычок появляется молча: после входа в Windows человек уже может печатать в другом окне.
            // Клавиатуру панель просит сама, когда её открывают
            .with_active(false)
            .with_taskbar(false)
            // без рамки изменения размера: иначе Windows не даёт окну стать уже ~130 px,
            // и рядом с язычком торчит кусок пустого окна
            .with_resizable(false)
            .with_inner_size([16.0, 84.0])
            .with_min_inner_size([16.0, 84.0])
    } else {
        // открылись снова после сбоя — не перебиваем: человек уже может быть занят другим окном
        viewport.with_active(!fell).with_inner_size([1000.0, 700.0]).with_min_inner_size([380.0, 360.0])
    };
    // depth_buffer — для 3D-просмотра моделей
    let options = eframe::NativeOptions { viewport, depth_buffer: 24, ..Default::default() };
    let run = eframe::run_native(
        "Verstak",
        options,
        Box::new(|cc| Ok(Box::new(app::VerstakApp::new(cc)))),
    );
    if let Err(e) = &run {
        if fell || born.elapsed().as_secs() > 20 {
            // окно уже работало, а теперь Windows его не даёт: сбросился или обновился драйвер видеокарты. Сторож откроет снова
            log_crash(&format!("Окно пропало: {e}"));
            std::process::exit(reopen::LOST);
        }
        // консоли у программы нет: без окна человек увидел бы только «ничего не происходит»
        platform::alert(&format!(
            "Верстак не смог открыть своё окно.\n\nОбычно помогает драйвер видеокарты с сайта её производителя: нужна поддержка OpenGL 2.0 или новее. \
             В виртуальной машине включи 3D-ускорение.\n\nПодробности: {e}"
        ));
    }
    run
}
