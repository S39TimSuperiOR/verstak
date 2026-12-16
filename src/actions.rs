//! Запуск внешних программ: Проводник, VS Code, терминал, git.

use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Не показывать чёрное окно консоли при запуске
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Запуск программы без окна консоли, с ожиданием завершения.
pub fn run_hidden(program: &str, args: &[&str], cwd: &Path) -> Result<(), String> {
    let status = hidden(Command::new(program).args(args).current_dir(cwd))
        .status()
        .map_err(|e| format!("{program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} завершился с кодом {status}"))
    }
}

/// Открыть папку или файл программой по умолчанию (Проводник, KiCad по ассоциации и т.д.)
pub fn open_path(p: &Path) -> Result<(), String> {
    open::that_detached(p).map_err(|e| format!("Не удалось открыть {}: {e}", p.display()))
}

/// Найти программу в PATH (на Windows — с расширениями .exe/.cmd/.bat). Путь с папкой проверяется как есть.
pub fn find_program(name: &str) -> Option<std::path::PathBuf> {
    let name = name.trim().trim_matches('"');
    if name.is_empty() {
        return None;
    }
    let direct = Path::new(name);
    if direct.components().count() > 1 {
        return direct.is_file().then(|| direct.to_path_buf());
    }
    let exts: &[&str] = if cfg!(windows) { &["", ".exe", ".cmd", ".bat", ".com"] } else { &[""] };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|d| {
        exts.iter().map(|e| d.join(format!("{name}{e}"))).find(|p| p.is_file())
    })
}

/// Первое слово команды редактора (путь может быть в кавычках)
fn editor_program(editor: &str) -> &str {
    let e = editor.trim();
    if let Some(rest) = e.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("");
    }
    e.split_whitespace().next().unwrap_or("")
}

/// Редактор не задан — открываем программой по умолчанию; задан, но не найден — понятная ошибка.
fn check_editor(editor: &str) -> Result<bool, String> {
    if editor.trim().is_empty() {
        return Ok(false);
    }
    if find_program(editor_program(editor)).is_none() {
        return Err(format!(
            "Редактор «{}» не найден на этом компьютере. Укажи другой в Настройках → Основное или оставь поле пустым.",
            editor_program(editor)
        ));
    }
    Ok(true)
}

/// Подпись кнопки редактора на карточке
pub fn editor_label(editor: &str) -> &'static str {
    match editor_program(editor).to_lowercase().as_str() {
        "code" => "VS Code",
        "cursor" => "Cursor",
        _ => "Редактор",
    }
}

/// Открыть папку в редакторе. На Windows `code` — это code.cmd, поэтому через cmd /C.
pub fn open_in_editor(editor: &str, p: &Path) -> Result<(), String> {
    if !check_editor(editor)? {
        return open_path(p);
    }
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(editor).arg(p);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new(editor);
        c.arg(p);
        c
    };
    hidden(&mut cmd)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Не удалось запустить «{editor}»: {e}. Проверьте команду в настройках."))
}

/// Открыть терминал в папке: Windows Terminal, если есть, иначе обычный cmd.
pub fn open_terminal(p: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let wt = Command::new("wt").arg("-d").arg(p).spawn();
        if wt.is_ok() {
            return Ok(());
        }
        // start открывает новое окно консоли; рабочая папка наследуется через current_dir
        hidden(Command::new("cmd").args(["/C", "start", "", "cmd"]).current_dir(p))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        Command::new("x-terminal-emulator")
            .current_dir(p)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// Автозапуск через реестр текущего пользователя (HKCU\...\Run), без прав администратора.
pub fn set_autostart(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let cwd = std::env::temp_dir();
        if on {
            let val = format!("\"{}\"", exe.display());
            run_hidden("reg", &["add", key, "/v", "Verstak", "/t", "REG_SZ", "/d", &val, "/f"], &cwd)
        } else {
            // значения может и не быть — это не ошибка
            let _ = run_hidden("reg", &["delete", key, "/v", "Verstak", "/f"], &cwd);
            Ok(())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = on;
        Ok(())
    }
}

/// Где ставит установщик: %LOCALAPPDATA%\Programs\Verstak
pub fn install_dir() -> Option<std::path::PathBuf> {
    dirs::data_local_dir().map(|d| d.join("Programs").join("Verstak"))
}

/// Запущена не установленная копия, а другая (с флешки, из загрузок), при том что установленная есть
pub fn is_foreign_copy() -> bool {
    let Some(inst) = install_dir().map(|d| d.join("Verstak.exe")).filter(|p| p.exists()) else { return false };
    let cur = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
    cur != inst.canonicalize().ok()
}

/// Включён ли автозапуск на самом деле (его мог поставить установщик). None — не Windows или не удалось узнать.
pub fn autostart_enabled() -> Option<bool> {
    #[cfg(windows)]
    {
        let out = hidden(Command::new("reg").args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "Verstak"]))
            .output()
            .ok()?;
        Some(out.status.success())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Показать файл в Проводнике (с выделением)
pub fn reveal(p: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", p.display()))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        open_path(p.parent().unwrap_or(p))
    }
}

/// Открыть файл в редакторе сразу на нужной строке (VS Code: `code -g файл:строка`)
pub fn open_in_editor_at(editor: &str, p: &Path, line: usize) -> Result<(), String> {
    if !check_editor(editor)? {
        return open_path(p);
    }
    let target = format!("{}:{line}", p.display());
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(editor).arg("-g").arg(&target);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new(editor);
        c.arg("-g").arg(&target);
        c
    };
    hidden(&mut cmd)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Не удалось запустить «{editor}»: {e}"))
}
