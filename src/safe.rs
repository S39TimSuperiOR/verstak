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

/// Файл лежит только в облаке (OneDrive и подобные): прочитать его — значит скачать. Поиск и миниатюры такие
/// файлы не трогают, иначе выкачали бы всё облако; открыть их щелчком можно как обычно
pub fn online_only(md: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const OFFLINE: u32 = 0x1000;
        const RECALL_ON_OPEN: u32 = 0x4_0000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
        md.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
    }
    #[cfg(not(windows))]
    {
        let _ = md;
        false
    }
}

/// То же по пути к файлу
pub fn is_online_only(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| online_only(&m))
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

/// Записать файл целиком или не записать вовсе: сначала рядом и сразу на диск, потом подмена.
/// Без сброса на диск после сбоя питания на месте файла оказалась бы пустышка
pub fn replace(p: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = p.with_file_name(format!(".{name}.verstak-tmp"));
    let written = std::fs::File::create(&tmp).and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all()));
    written.map_err(|e| format!("Не удалось записать: {e}")).and_then(|()| std::fs::rename(&tmp, p).map_err(|e| format!("Файл занят другой программой или защищён от записи: {e}"))).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp); // наш собственный временный файл
    })
}

/// Записать настройки в .toml. Если прежний файл не читается (опечатка при правке руками),
/// сначала откладываем его в «имя.broken»: иначе запись стёрла бы всё, что в нём было
pub fn save_toml<T: serde::Serialize + serde::de::DeserializeOwned>(p: &Path, value: &T, header: &str) -> Result<(), String> {
    let text = toml::to_string_pretty(value).map_err(|e| e.to_string())?;
    if std::fs::read(p).is_ok_and(|old| toml::from_str::<T>(&String::from_utf8_lossy(&old)).is_err()) {
        let mut aside = p.as_os_str().to_owned();
        aside.push(".broken");
        std::fs::copy(p, aside).map_err(|e| e.to_string())?;
    }
    replace(p, format!("{header}{text}").as_bytes())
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
    replace(p, data)?;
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
        let doc = d.join("Паспорт_Robot.docx");
        std::fs::write(&doc, b"x").unwrap();
        assert!(office_lock(&doc).is_none());
        // Word: первые 2 символа заменены на ~$
        std::fs::write(d.join("~$спорт_Robot.docx"), b"").unwrap();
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
    fn broken_settings_are_kept_aside() {
        let d = std::env::temp_dir().join(format!("verstak_safe3_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (f, aside) = (d.join(".verstak.toml"), d.join(".verstak.toml.broken"));
        let meta = crate::project::Meta { client: "Завод".into(), ..Default::default() };
        save_toml(&f, &meta, "").unwrap();
        save_toml(&f, &meta, "").unwrap();
        assert!(!aside.exists(), "целый файл откладывать незачем");
        std::fs::write(&f, "client = \"Завод\"\ndeadline = 1 марта\n").unwrap();
        save_toml(&f, &crate::project::Meta::default(), "").unwrap();
        assert!(std::fs::read_to_string(&aside).unwrap().contains("Завод"));
        assert!(toml::from_str::<crate::project::Meta>(&std::fs::read_to_string(&f).unwrap()).is_ok());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2, "временных файлов не осталось");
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
