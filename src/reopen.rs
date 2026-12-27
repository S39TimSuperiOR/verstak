//! Верстак сам открывается снова, если упал.
//!
//! Запущенный `Verstak.exe` — сторож без окна: он открывает сам Верстак (`--window`) и ждёт, чем тот закончит.
//! Из отдельного процесса виден любой сбой: своя ошибка, видеодрайвер, чужая библиотека. «Выйти из Верстака»,
//! диспетчер задач, установщик и выключение Windows закрывают программу насовсем.

use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Запущен сам Верстак, а не сторож
pub const WINDOW: &str = "--window";
/// …и это после сбоя; следом может идти файл, на котором он случился уже дважды
const AGAIN: &str = "--again";
/// Код выхода: окно пропало посреди работы — сбросился или обновился драйвер видеокарты
pub const LOST: i32 = 70;

/// Столько раз за это время открываемся снова; дальше ошибка явно не случайная
const TRIES: usize = 5;
const WITHIN: Duration = Duration::from_secs(10 * 60);

/// Сторож: возвращает, с каким кодом закончил Верстак. None — вторую копию запустить не дали, работаем без сторожа
pub fn guard() -> Option<i32> {
    let exe = std::env::current_exe().ok()?;
    let mut falls: Vec<Instant> = Vec::new();
    let mut again: Vec<OsString> = Vec::new();
    loop {
        let born = Instant::now();
        let mut verstak = match Command::new(&exe).arg(WINDOW).args(&again).spawn() {
            Ok(c) => c,
            Err(_) if again.is_empty() => return None,
            Err(_) => return Some(1),
        };
        crate::platform::hand_over(verstak.id());
        let code = verstak.wait().ok().and_then(|s| s.code()).unwrap_or(0);
        let now = Now::load(verstak.id());
        if !crashed(code as u32) || now.quit || crate::platform::shutting_down() {
            return Some(code);
        }
        falls.retain(|t| t.elapsed() < WITHIN);
        falls.push(Instant::now());
        let enough = falls.len() > TRIES;
        let bad = record(&now, code as u32, enough);
        if enough {
            crate::platform::alert(&format!(
                "Верстак несколько раз подряд закрылся из-за ошибки, поэтому больше сам не открывается.\n\nПопробуй запустить его ещё раз. \
                 Не поможет — что случилось, записано в журнале:\n{}",
                crate::crash_log_path().display()
            ));
            return Some(code);
        }
        // работали с панелью — вернём и её. Но если Верстак упал, едва открывшись, хватит язычка
        if now.open && born.elapsed() > Duration::from_secs(30) {
            let _ = std::fs::write(crate::show_request_path(), b"1");
        }
        // с каждым разом ждём дольше: видеодрайверу нужно время прийти в себя
        std::thread::sleep(Duration::from_millis(700) * (falls.len() * falls.len()) as u32);
        again = std::iter::once(AGAIN.into()).chain(bad.map(PathBuf::into_os_string)).collect();
    }
}

/// Открылись снова после сбоя? Тогда — что сказать об этом человеку
pub fn after_fall() -> Option<String> {
    let mut args = std::env::args_os().skip_while(|a| a != AGAIN);
    args.next()?;
    Some(match args.next().map(PathBuf::from) {
        Some(p) => format!(
            "Верстак дважды закрылся на файле «{}» и больше сам его не читает. Журнал ошибок — в «Настройки → Данные»",
            p.file_name().unwrap_or(p.as_os_str()).to_string_lossy()
        ),
        None => "Случилась ошибка, и Верстак открылся заново. Журнал ошибок — в «Настройки → Данные»".into(),
    })
}

/// Сбой это или Верстак закрыли: 0 — вышли сами, 1 — диспетчер задач, установщик или не открылось окно (об этом уже сказано)
fn crashed(code: u32) -> bool {
    match code {
        101 => true, // ошибка в самом Верстаке
        0xC000_013A | 0xC000_0142 => false, // Windows завершает сеанс
        0x8000_0003 | 0xE06D_7363 => true, // так останавливаются библиотеки на C++
        _ => code == LOST as u32 || code >> 28 == 0xC,
    }
}

/// Чем Верстак занят прямо сейчас. Лежит в файле: читать это придётся, когда самой программы уже нет
#[derive(Default, Debug, PartialEq)]
struct Now {
    /// чья запись: от другого запуска не считается
    pid: u32,
    quit: bool,
    open: bool,
    reading: Vec<PathBuf>,
}

impl Now {
    fn load(pid: u32) -> Self {
        Self::parse(&std::fs::read_to_string(now_path()).unwrap_or_default(), pid)
    }

    fn parse(text: &str, pid: u32) -> Self {
        let mut now = Self { pid, ..Default::default() };
        let mut lines = text.lines();
        if lines.next().and_then(|l| l.parse().ok()) != Some(pid) {
            return now;
        }
        for l in lines {
            match l {
                "quit" => now.quit = true,
                "open" => now.open = true,
                _ => now.reading.extend(l.strip_prefix("read ").map(PathBuf::from)),
            }
        }
        now
    }

    fn text(&self) -> String {
        let mut s = format!("{}\n", self.pid);
        if self.quit {
            s += "quit\n";
        }
        if self.open {
            s += "open\n";
        }
        for p in &self.reading {
            s += &format!("read {}\n", p.display());
        }
        s
    }
}

fn now_path() -> PathBuf {
    crate::config::app_dir().join("crash.now")
}

fn files_path() -> PathBuf {
    crate::config::app_dir().join("crash.files")
}

static NOW: Mutex<Option<(Now, std::fs::File)>> = Mutex::new(None);
static BAD: OnceLock<HashSet<String>> = OnceLock::new();

/// Верстак запущен, и он один: с этого места сторож знает, чем он занят
pub fn begin() {
    let _ = BAD.set(twice(&std::fs::read_to_string(files_path()).unwrap_or_default()));
    if let Ok(f) = std::fs::File::create(now_path()) {
        *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some((Now { pid: std::process::id(), ..Default::default() }, f));
        note(|_| true);
    }
}

/// `f` меняет запись и отвечает, поменялось ли что-то. Файл уже открыт, поэтому это микросекунды
fn note(f: impl FnOnce(&mut Now) -> bool) {
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    let Some((now, file)) = now.as_mut() else { return };
    if f(now) {
        let _ = file.set_len(0).and_then(|_| file.rewind()).and_then(|_| file.write_all(now.text().as_bytes()));
    }
}

/// Человек сейчас работает с Верстаком (после сбоя сторож вернёт и панель)
pub fn shown(yes: bool) {
    note(|n| std::mem::replace(&mut n.open, yes) != yes);
}

/// Закрыли сами: сбой видеодрайвера на выходе — не повод открываться снова
pub fn quit() {
    note(|n| !std::mem::replace(&mut n.quit, true));
}

/// Пока жив, файл читает чужая библиотека (PDFium, миниатюры Windows): из-за неё может упасть вся программа
pub struct Reading(PathBuf);

/// None — на этом файле Верстак падал уже дважды: сам он его больше не читает, иначе не смог бы работать вовсе
pub fn reading(p: &Path) -> Option<Reading> {
    if BAD.get().is_some_and(|b| !b.is_empty() && b.contains(&key(p))) {
        return None;
    }
    note(|n| {
        n.reading.push(p.to_path_buf());
        true
    });
    Some(Reading(p.to_path_buf()))
}

impl Drop for Reading {
    fn drop(&mut self) {
        note(|n| n.reading.iter().position(|p| *p == self.0).map(|i| n.reading.swap_remove(i)).is_some());
    }
}

/// Файл поменялся — и строка о нём другая: исправленный попробуем прочитать снова
fn key(p: &Path) -> String {
    let at = crate::safe::mtime(p).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    format!("{at} {}", p.display())
}

/// Строки, которые в списке не меньше двух раз
fn twice(list: &str) -> HashSet<String> {
    let mut seen = HashSet::new();
    list.lines().filter(|l| !seen.insert(*l)).map(str::to_string).collect()
}

/// Записать сбой в журнал и запомнить, что в этот миг читали. Возвращает файл, на котором падаем не в первый раз
fn record(now: &Now, code: u32, enough: bool) -> Option<PathBuf> {
    let mut list = std::fs::read_to_string(files_path()).unwrap_or_default();
    now.reading.iter().for_each(|p| list += &format!("{}\n", key(p)));
    let many = twice(&list);
    let bad = now.reading.iter().find(|p| many.contains(&key(p))).cloned();
    if !now.reading.is_empty() {
        let _ = std::fs::write(files_path(), &list);
    }
    let code = if code < 0x1000 { code.to_string() } else { format!("{code:#X}") };
    let next = if enough { "и так несколько раз подряд: сам больше не открывается" } else { "и открывается снова" };
    let mut s = format!("Верстак закрылся из-за ошибки (код {code}) {next}");
    now.reading.iter().for_each(|p| s += &format!("\nВ это время читал {}", p.display()));
    if bad.is_some() {
        s += "\nЭто уже не в первый раз, поэтому сам его читать больше не будет, пока файл не изменится";
    }
    crate::log_crash(&s);
    bad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_crash_opens_it_again() {
        for code in [101, LOST as u32, 0xC000_0005, 0xC000_00FD, 0xC000_0374, 0xC000_0409, 0xCFFF_FFFF, 0x8000_0003, 0xE06D_7363] {
            assert!(crashed(code), "{code:X} — сбой");
        }
        // вышли сами; диспетчер задач, taskkill, установщик; Stop-Process; Windows завершает сеанс
        for code in [0, 1, u32::MAX, 0x4001_0004, 0xC000_013A, 0xC000_0142] {
            assert!(!crashed(code), "{code:X} — закрыли нарочно");
        }
    }

    #[test]
    fn last_words_are_readable() {
        let now = Now { pid: 42, quit: true, open: true, reading: vec!["C:/Чертежи/план дома.pdf".into(), "D:/b.cdw".into()] };
        assert_eq!(Now::parse(&now.text(), 42), now);
        assert_eq!(Now::parse(&now.text(), 43), Now { pid: 43, ..Default::default() }, "запись другого запуска не считается");
        assert_eq!(Now::parse("", 42), Now { pid: 42, ..Default::default() });
    }

    #[test]
    fn file_is_skipped_after_the_second_crash() {
        let p = std::env::temp_dir().join(format!("verstak-reopen-{}.pdf", std::process::id()));
        std::fs::write(&p, b"1").unwrap();
        let first = format!("{}\n", key(&p));
        assert!(twice(&first).is_empty(), "один раз — ещё не его вина");
        let both = format!("{first}1 C:/другой.pdf\n{first}");
        assert!(twice(&both).contains(&key(&p)));
        assert_eq!(twice(&both).len(), 1);
        let f = std::fs::File::options().write(true).open(&p).unwrap();
        f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(5)).unwrap();
        assert!(!twice(&both).contains(&key(&p)), "файл поменялся — читаем снова");
        drop(f);
        let _ = std::fs::remove_file(&p);
    }
}
