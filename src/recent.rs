//! Недавно открытые файлы и папки (%APPDATA%\Verstak\recent.toml).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX: usize = 40;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentItem {
    pub path: PathBuf,
    /// Время открытия, секунды Unix
    pub at: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Recent {
    #[serde(default)]
    pub items: Vec<RecentItem>,
}

fn file() -> PathBuf {
    crate::config::app_dir().join("recent.toml")
}

impl Recent {
    pub fn load() -> Self {
        std::fs::read_to_string(file())
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(crate::config::app_dir());
        if let Ok(s) = toml::to_string_pretty(self) {
            let _ = std::fs::write(file(), s);
        }
    }

    /// Поднять путь наверх списка (без дублей) и сохранить
    pub fn push(&mut self, p: &Path) {
        push_item(&mut self.items, p, chrono::Local::now().timestamp());
        self.save();
    }

    /// Последние `n`, которые ещё существуют на диске
    pub fn existing(&self, n: usize) -> Vec<&RecentItem> {
        self.items.iter().filter(|i| i.path.exists()).take(n).collect()
    }
}

fn push_item(items: &mut Vec<RecentItem>, p: &Path, at: i64) {
    items.retain(|i| i.path != p);
    items.insert(0, RecentItem { path: p.to_path_buf(), at });
    items.truncate(MAX);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn push_dedups_and_caps() {
        let mut items = Vec::new();
        for i in 0..50 {
            push_item(&mut items, &PathBuf::from(format!("/x/{i}")), i);
        }
        assert_eq!(items.len(), MAX);
        assert_eq!(items[0].path, PathBuf::from("/x/49"));
        push_item(&mut items, Path::new("/x/30"), 100);
        assert_eq!(items[0].path, PathBuf::from("/x/30"));
        assert_eq!(items.iter().filter(|i| i.path == Path::new("/x/30")).count(), 1);
        assert_eq!(items.len(), MAX);
    }
}
