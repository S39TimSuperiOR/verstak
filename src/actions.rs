//! Запуск внешних программ: Проводник, VS Code, терминал, git.

use std::path::{Path, PathBuf};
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
pub fn find_program(name: &str) -> Option<PathBuf> {
    let name = name.trim().trim_matches('"');
    if name.is_empty() {
        return None;
    }
    let direct = Path::new(name);
    if direct.components().count() > 1 {
        return direct.is_file().then(|| direct.to_path_buf());
    }
    // рядом с code.cmd лежит ещё и `code` — скрипт для Linux, Windows его не запустит
    const RUN: [&str; 4] = [".exe", ".cmd", ".bat", ".com"];
    let low = name.to_lowercase();
    let exts: &[&str] = if cfg!(windows) && !RUN.iter().any(|e| low.ends_with(e)) { &RUN } else { &[""] };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|d| {
        exts.iter().map(|e| d.join(format!("{name}{e}"))).find(|p| p.is_file())
    })
}

/// Установленные программы по списку «Приложения» Windows: (название, папка). Так находится и то, что поставили на диск D:
#[cfg(windows)]
pub fn installed() -> Vec<(String, PathBuf)> {
    use windows::core::{w, PCWSTR, PWSTR};
    use windows::Win32::System::Registry::*;
    let mut out = Vec::new();
    // программы для всех (64 и 32 бита) и только для этого пользователя
    for (root, view) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, KEY_WOW64_64KEY)] {
        let mut list = HKEY::default();
        // SAFETY: реестр только читаем; размеры буферов переданы, строки с нулём в конце, открытый ключ закрываем
        unsafe {
            if RegOpenKeyExW(root, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"), None, KEY_READ | view, &mut list).is_err() {
                continue;
            }
            for i in 0.. {
                let mut key = [0u16; 256];
                let mut len = key.len() as u32;
                if RegEnumKeyExW(list, i, Some(PWSTR(key.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                    break;
                }
                let value = |what: PCWSTR| {
                    let mut buf = [0u16; 1024];
                    let mut size = std::mem::size_of_val(&buf) as u32;
                    let ok = RegGetValueW(list, PCWSTR(key.as_ptr()), what, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)).is_ok();
                    let text = String::from_utf16_lossy(buf.split(|c| *c == 0).next().unwrap_or(&[]));
                    (ok && !text.trim().is_empty()).then(|| text.trim().to_string())
                };
                let dir = value(w!("InstallLocation")).map(|d| PathBuf::from(d.trim_matches('"')));
                // папку установщик записал не всегда, но значок программы или её удаление указывают на файл в ней
                let dir = dir.or_else(|| program_dir(&value(w!("DisplayIcon"))?)).or_else(|| program_dir(&value(w!("UninstallString"))?));
                if let (Some(name), Some(dir)) = (value(w!("DisplayName")), dir) {
                    out.push((name, dir));
                }
            }
            let _ = RegCloseKey(list);
        }
    }
    out
}

#[cfg(not(windows))]
pub fn installed() -> Vec<(String, PathBuf)> {
    Vec::new()
}

/// Папка программы из записи реестра: `"D:\Slicer\app.exe",0` → D:\Slicer
fn program_dir(s: &str) -> Option<PathBuf> {
    let s = s.trim_start_matches('"');
    let end = s.to_ascii_lowercase().find(".exe")? + 4;
    let p = Path::new(s.get(..end)?);
    p.is_absolute().then(|| p.parent().map(Path::to_path_buf)).flatten()
}

/// Программа из команды редактора: `code -n` → code. Путь может быть в кавычках или просто с пробелами
fn editor_program(editor: &str) -> &str {
    let e = editor.trim();
    if let Some(rest) = e.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("");
    }
    if Path::new(e).is_file() {
        return e;
    }
    e.split_whitespace().next().unwrap_or("")
}

/// Редактор кода: название для кнопки и команда запуска
#[derive(Clone, Debug, PartialEq)]
pub struct Editor {
    pub name: String,
    pub cmd: String,
}

/// Редакторы на основе VS Code: все понимают папку и `-g файл:строка`. (команда, название, где лежит программа)
const EDITORS: &[(&str, &str, &str)] = &[
    ("code", "VS Code", "Microsoft VS Code\\Code.exe"),
    ("cursor", "Cursor", "cursor\\Cursor.exe"),
    ("windsurf", "Windsurf", "Windsurf\\Windsurf.exe"),
    ("antigravity", "Antigravity", "antigravity\\Antigravity.exe"),
    ("codium", "VSCodium", "VSCodium\\VSCodium.exe"),
];

/// Какие редакторы кода есть на компьютере
pub fn editors() -> Vec<Editor> {
    let roots: Vec<PathBuf> = [dirs::data_local_dir().map(|d| d.join("Programs")), std::env::var_os("ProgramFiles").map(PathBuf::from)].into_iter().flatten().collect();
    EDITORS
        .iter()
        .filter_map(|(cmd, name, exe)| {
            let own = roots.iter().map(|r| r.join(exe)).find(|p| p.is_file()).map(|p| p.display().to_string());
            let cmd = own.or_else(|| find_program(cmd).map(|_| cmd.to_string()))?;
            Some(Editor { name: name.to_string(), cmd })
        })
        .collect()
}

/// Чем открывать код: выбранный в настройках, а если его на компьютере нет — первый найденный.
/// Пустая команда — редактор не нужен.
pub fn editor(cmd: &str) -> Option<Editor> {
    let program = editor_program(cmd);
    if program.is_empty() {
        return None;
    }
    if find_program(program).is_none() {
        return editors().into_iter().next();
    }
    let stem = Path::new(program).file_stem().unwrap_or_default().to_string_lossy().to_string();
    let name = EDITORS.iter().find(|(c, _, _)| stem.eq_ignore_ascii_case(c)).map(|(_, n, _)| n.to_string()).unwrap_or(stem);
    Some(Editor { name, cmd: cmd.trim().to_string() })
}

/// Запуск редактора. Rust сам правильно передаёт аргументы и в .exe, и в code.cmd.
fn run_editor(editor: &str, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let program = editor_program(editor);
    let exe = find_program(program).ok_or_else(|| format!("Редактор «{program}» не найден на этом компьютере. Выбери другой в Настройках → Основное"))?;
    let own = editor.trim().trim_start_matches('"').strip_prefix(program).unwrap_or("").trim_start_matches('"');
    hidden(Command::new(exe).args(own.split_whitespace()).args(args)).spawn().map(|_| ()).map_err(|e| format!("Не удалось запустить «{program}»: {e}"))
}

/// Открыть папку или файл в редакторе
pub fn open_in_editor(editor: &str, p: &Path) -> Result<(), String> {
    run_editor(editor, &[p.as_os_str()])
}

/// Открыть файл в редакторе сразу на нужной строке
pub fn open_in_editor_at(editor: &str, p: &Path, line: usize) -> Result<(), String> {
    let args = at_line(editor_program(editor), p, line);
    run_editor(editor, &args.iter().map(|a| a.as_ref()).collect::<Vec<_>>())
}

/// Как сказать редактору номер строки: у каждого семейства по-своему. Незнакомому — просто файл
fn at_line(program: &str, p: &Path, line: usize) -> Vec<std::ffi::OsString> {
    let stem = Path::new(program).file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let file = p.as_os_str().to_os_string();
    let with_line = format!("{}:{line}", p.display()).into();
    const JETBRAINS: &[&str] = &["idea", "clion", "pycharm", "rider", "webstorm", "phpstorm", "goland", "rustrover", "rubymine", "studio"];
    if EDITORS.iter().any(|(c, _, _)| *c == stem) || stem.starts_with("code") {
        vec!["-g".into(), with_line]
    } else if matches!(stem.as_str(), "subl" | "sublime_text" | "zed") {
        vec![with_line]
    } else if stem == "notepad++" {
        vec![format!("-n{line}").into(), file]
    } else if JETBRAINS.contains(&stem.trim_end_matches("64")) {
        vec!["--line".into(), line.to_string().into(), file]
    } else {
        vec![file]
    }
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
pub fn install_dir() -> Option<PathBuf> {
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

#[cfg(test)]
mod tests {
    #[test]
    fn every_editor_gets_the_line_its_own_way() {
        let at = |program: &str| super::at_line(program, std::path::Path::new("main.c"), 7).iter().map(|a| a.to_string_lossy().to_string()).collect::<Vec<_>>();
        assert_eq!(at("code"), ["-g", "main.c:7"]);
        assert_eq!(at(r"C:\Programs\cursor\Cursor.exe"), ["-g", "main.c:7"]);
        assert_eq!(at("subl"), ["main.c:7"]);
        assert_eq!(at(r"C:\Notepad++\notepad++.exe"), ["-n7", "main.c"]);
        assert_eq!(at(r"D:\CLion\bin\clion64.exe"), ["--line", "7", "main.c"]);
        assert_eq!(at("notepad"), ["main.c"], "незнакомому — просто файл");
    }

    #[cfg(windows)]
    #[test]
    fn programs_are_found_on_any_disk() {
        let dir = |s: &str| super::program_dir(s).map(|p| p.display().to_string());
        assert_eq!(dir(r"D:\Soft\OrcaSlicer\orca-slicer.exe,0").as_deref(), Some(r"D:\Soft\OrcaSlicer"));
        assert_eq!(dir("\"D:\\My Soft\\Uninstall.exe\" /S").as_deref(), Some(r"D:\My Soft"));
        assert_eq!(dir("MsiExec.exe /X{0123}"), None);
        let all = super::installed();
        assert!(!all.is_empty() && all.iter().all(|(n, _)| !n.is_empty()), "список «Приложения» читается");
    }

    #[test]
    fn editor_command_is_understood() {
        use super::editor_program as p;
        assert_eq!(p("code"), "code");
        assert_eq!(p(" code -n "), "code");
        assert_eq!(p("\"C:\\Program Files\\Ed\\ed.exe\" -n"), "C:\\Program Files\\Ed\\ed.exe");
        assert_eq!(p(""), "");
        assert!(super::editor("").is_none(), "пусто — редактор не нужен");
        // путь с пробелами без кавычек — тоже программа
        let dir = std::env::temp_dir().join(format!("verstak ed {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("my editor.exe");
        std::fs::write(&exe, b"").unwrap();
        let e = super::editor(&exe.display().to_string()).unwrap();
        assert_eq!(e.name, "my editor");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
