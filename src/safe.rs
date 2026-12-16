//! Безопасное сохранение правок: копия оригинала, проверка «файл открыт в Office», атомарная запись.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Папка резервных копий: %APPDATA%\Verstak\backups\ГГГГ-ММ-ДД
pub fn backup_root() -> PathBuf {
    crate::config::app_dir().join("backups")
}

pub fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Файл открыт в Word/Excel? Office кладёт рядом «~$имя» (у длинных имён первые 2 символа заменяются)
pub fn office_lock(p: &Path) -> Option<PathBuf> {
    let dir = p.parent()?;
    let name = p.file_name()?.to_string_lossy().to_string();
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if let Some(rest) = n.strip_prefix("~$") {
            if !rest.is_empty() && name.ends_with(rest) && rest.chars().count() + 2 >= name.chars().count() {
                return Some(e.path());
            }
        }
    }
    None
}

/// Сохранить новое содержимое файла.
/// * если файл открыт в Office — отказ (иначе Office перезапишет наши правки или наоборот);
/// * если файл поменяли снаружи после открытия (`loaded_mtime`) — пишем рядом копией «имя (2)», оригинал не трогаем;
/// * иначе: копия оригинала в backups, запись во временный файл и замена.
///
/// Возвращает путь, куда реально сохранено.
pub fn save(p: &Path, data: &[u8], loaded_mtime: Option<SystemTime>) -> Result<PathBuf, String> {
    if let Some(lock) = office_lock(p) {
        return Err(format!(
            "Файл сейчас открыт в Word/Excel ({}). Закрой его там и сохрани ещё раз",
            lock.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
        ));
    }
    let dir = p.parent().ok_or("нет папки")?;
    let changed_outside = matches!((loaded_mtime, mtime(p)), (Some(a), Some(b)) if a != b);
    if changed_outside {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let copy = crate::shelf::free_path(dir, &name);
        std::fs::write(&copy, data).map_err(|e| format!("Не удалось сохранить копию: {e}"))?;
        return Ok(copy);
    }
    if p.exists() {
        backup(p)?;
    }
    let tmp = dir.join(format!(
        ".{}.verstak-tmp",
        p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
    ));
    std::fs::write(&tmp, data).map_err(|e| format!("Не удалось записать: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp, p) {
        let _ = std::fs::remove_file(&tmp); // наш собственный временный файл
        return Err(format!("Файл занят другой программой или защищён от записи: {e}"));
    }
    Ok(p.to_path_buf())
}

/// Копия файла в backups перед перезаписью
pub fn backup(p: &Path) -> Result<PathBuf, String> {
    let now = chrono::Local::now();
    let dir = backup_root().join(now.format("%Y-%m-%d").to_string());
    std::fs::create_dir_all(&dir).map_err(|e| format!("Нет доступа к папке копий: {e}"))?;
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let dst = crate::shelf::free_path(&dir, &format!("{}_{name}", now.format("%H%M%S")));
    std::fs::copy(p, &dst).map_err(|e| format!("Не удалось сделать резервную копию: {e}"))?;
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_names() {
        let d = std::env::temp_dir().join(format!("verstak_safe_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let doc = d.join("Паспорт_Aquabox.docx");
        std::fs::write(&doc, b"x").unwrap();
        assert!(office_lock(&doc).is_none());
        // Word: первые 2 символа заменены на ~$
        std::fs::write(d.join("~$спорт_Aquabox.docx"), b"").unwrap();
        assert!(office_lock(&doc).is_some());
        // Excel: ~$ + полное имя
        let x = d.join("BOM.xlsx");
        std::fs::write(&x, b"x").unwrap();
        assert!(office_lock(&x).is_none());
        std::fs::write(d.join("~$BOM.xlsx"), b"").unwrap();
        assert!(office_lock(&x).is_some());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn save_conflict_makes_copy() {
        let d = std::env::temp_dir().join(format!("verstak_safe2_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("a.txt");
        std::fs::write(&f, b"old").unwrap();
        let t = mtime(&f);
        // правка снаружи
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&f, b"outside").unwrap();
        let filetime = std::fs::File::options().write(true).open(&f).unwrap();
        filetime.set_modified(SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        let out = save(&f, b"mine", t).unwrap();
        assert_ne!(out, f);
        assert_eq!(std::fs::read(&f).unwrap(), b"outside");
        assert_eq!(std::fs::read(&out).unwrap(), b"mine");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
