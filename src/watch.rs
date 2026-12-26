//! Слежение за папкой проектов: сохранил деталь в CAD — список обновился сам, без F5.
//! Windows присылает изменения сама (ReadDirectoryChangesW), диск мы не опрашиваем.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// Что изменилось на диске
#[derive(Debug, PartialEq)]
pub struct Change {
    pub path: PathBuf,
    /// файл или папку сюда перенесли или переименовали: даты у них остались старые
    pub moved: bool,
}

/// Служебное: сборка, git, временные файлы программ — из-за них список не перечитываем
fn noise(rel: &Path) -> bool {
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    let Some((name, dirs)) = parts.split_last() else { return true };
    let low = name.to_lowercase();
    dirs.iter().any(|d| crate::project::skip_dir(d))
        || (dirs.is_empty() && crate::project::skip_dir(name))
        || low.starts_with("~$")
        || low.starts_with(".~")
        || low == ".git"
        || low == "desktop.ini"
        || low == "thumbs.db"
        || [".tmp", ".verstak-tmp", ".lck", ".lock", ".crdownload", ".part", ".partial", "~"].iter().any(|e| low.ends_with(e))
}

/// Новость для точки на язычке: появилось то, с чем здесь работают. `rel` — путь внутри папки, за которой следим;
/// `own` — это папка проектов: в «Загрузках» архивы обычно посторонние, как и в списке «Свежее»
pub fn notable(rel: &Path, own: bool) -> bool {
    let old = rel.components().any(|c| crate::project::old_dir(&c.as_os_str().to_string_lossy()));
    let kind = crate::project::file_kind(&rel.to_string_lossy());
    !old && kind.is_some_and(|k| !crate::project::is_media(k) && k != "Прошивка" && (own || k != "Архив"))
}

/// Появилось в папке, а создано давно — значит, не новое, а перенесённое
fn moved(path: &Path) -> bool {
    let born = std::fs::metadata(path).and_then(|m| m.created()).ok();
    born.and_then(|t| t.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(120))
}

/// Следить за папкой со всеми вложенными. В канал приходят изменения; `wake` будит окно.
/// Поток заканчивается сам, когда приёмник выброшен (сменили папку проектов).
#[cfg(windows)]
pub fn start(root: &Path, wake: impl Fn() + Send + 'static) -> Option<Receiver<Change>> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::*;

    // SAFETY: открываем папку на чтение списка изменений; делимся всеми правами, чтобы никому не мешать
    let h = unsafe {
        CreateFileW(
            &HSTRING::from(root.as_os_str()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .ok()?;
    struct Dir(HANDLE);
    // SAFETY: дескриптор использует только поток слежения
    unsafe impl Send for Dir {}
    impl Drop for Dir {
        fn drop(&mut self) {
            // SAFETY: закрываем свой дескриптор один раз
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
    let dir = Dir(h);
    let root = root.to_path_buf();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let dir = dir;
        let mut buf = vec![0u32; 16 * 1024]; // u32 — записи выровнены по 4 байта
        loop {
            let mut n = 0u32;
            // SAFETY: буфер и счётчик живут до конца вызова, вызов ждёт изменений (синхронный)
            let r = unsafe {
                ReadDirectoryChangesW(
                    dir.0,
                    buf.as_mut_ptr().cast(),
                    (buf.len() * 4) as u32,
                    true,
                    FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
                    Some(&mut n),
                    None,
                    None,
                )
            };
            if r.is_err() {
                return; // папку удалили или отключили диск: список обновится при открытии панели
            }
            let names = if n == 0 { vec![(0, PathBuf::new())] } else { parse(&buf, n as usize) };
            let mut any = false;
            for (action, rel) in names {
                // пустое имя — изменений так много, что Windows их не перечислила
                if rel.as_os_str().is_empty() || !(noise(&rel) || crate::project::built(&root, &rel)) {
                    any = true;
                    let path = root.join(rel);
                    let came = action == FILE_ACTION_ADDED.0 || action == FILE_ACTION_RENAMED_NEW_NAME.0;
                    if tx.send(Change { moved: came && moved(&path), path }).is_err() {
                        return;
                    }
                }
            }
            if any {
                wake();
            }
        }
    });
    Some(rx)
}

/// Действия и имена из цепочки FILE_NOTIFY_INFORMATION: {следующая запись, действие, длина имени в байтах, имя UTF-16}
#[cfg(windows)]
fn parse(buf: &[u32], bytes: usize) -> Vec<(u32, PathBuf)> {
    use std::os::windows::ffi::OsStringExt;
    let mut out = Vec::new();
    let mut at = 0usize; // в словах u32
    while at + 3 <= bytes / 4 && at + 3 <= buf.len() {
        let (next, len) = (buf[at] as usize, buf[at + 2] as usize / 2);
        let words = &buf[at + 3..];
        let name: Vec<u16> = (0..len.min(words.len() * 2)).map(|i| (words[i / 2] >> (16 * (i % 2))) as u16).collect();
        out.push((buf[at + 1], PathBuf::from(std::ffi::OsString::from_wide(&name))));
        if next == 0 {
            break;
        }
        at += next / 4;
    }
    out
}

#[cfg(not(windows))]
pub fn start(_root: &Path, _wake: impl Fn() + Send + 'static) -> Option<Receiver<Change>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_output_and_temp_files_are_noise() {
        for p in ["a/build/x.o", "a/.git/index", "a/target/debug/x.exe", ".tmp.drivedownload", "a/~$BOM.xlsx", "a/x.stl.verstak-tmp", "a/part.tmp"] {
            assert!(noise(Path::new(p)), "{p}");
        }
        for p in ["06_3D_Print/cup/cup.stl", "11_Robot/export/pechat", "a/.verstak.toml"] {
            assert!(!noise(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn only_useful_files_light_the_dot() {
        let on = |rel: &str, own: bool| notable(Path::new(rel), own);
        assert!(on("06_Печать/чаша/export/чаша.stl", true));
        assert!(on("чаша.stl", false));
        assert!(on("06_Печать/чаша/releases/чаша.zip", true));
        assert!(!on("установщик.zip", false));
        assert!(!on("06_Печать/чаша/_старое/чаша.stl", true));
        assert!(!on("06_Печать/чаша/фото.jpg", true));
        assert!(!on("06_Печать/чаша/заметка", true));
    }

    #[cfg(windows)]
    #[test]
    fn sees_new_and_moved_files_and_ignores_build() {
        let root = std::env::temp_dir().join(format!("verstak_watch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("проект/export")).unwrap();
        std::fs::create_dir_all(root.join("проект/build")).unwrap();
        // деталь, созданная месяц назад
        let old = root.join("проект/ступица.stl");
        let month = std::time::SystemTime::now() - Duration::from_secs(30 * 86_400);
        std::fs::write(&old, "x").unwrap();
        let dates = std::os::windows::fs::FileTimesExt::set_created(std::fs::FileTimes::new().set_modified(month), month);
        std::fs::File::options().write(true).open(&old).unwrap().set_times(dates).unwrap();
        let rx = start(&root, || {}).expect("слежение");
        std::thread::sleep(Duration::from_millis(100));
        std::fs::write(root.join("проект/build/x.o"), "x").unwrap();
        std::fs::write(root.join("проект/export/рамка.stl"), "x").unwrap();
        std::fs::rename(&old, root.join("проект/export/ступица.stl")).unwrap();
        let mut got = Vec::new();
        while let Ok(p) = rx.recv_timeout(Duration::from_millis(700)) {
            got.push(p);
        }
        assert!(got.contains(&Change { path: root.join("проект/export/рамка.stl"), moved: false }), "{got:?}");
        assert!(got.contains(&Change { path: root.join("проект/export/ступица.stl"), moved: true }), "{got:?}");
        assert!(!got.iter().any(|c| c.path.to_string_lossy().contains("x.o")), "{got:?}");
        drop(rx);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
