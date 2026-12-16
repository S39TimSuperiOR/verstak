//! Настройки программы: где лежат проекты, чем их открывать.
//! Хранятся в %APPDATA%\Verstak\config.toml

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Корневая папка со всеми проектами
    pub projects_root: PathBuf,
    /// Команда редактора (на Windows `code` — это .cmd, запускается через cmd /C)
    pub editor_cmd: String,
    /// Делать `git init` в новых проектах
    pub git_init: bool,
    /// Выдвижная панель справа с язычком (иначе — обычное окно)
    pub dock_right: bool,
    /// Ширина окна в режиме панели, % ширины экрана (20–50)
    pub dock_width_pct: u32,
    /// Поверх остальных окон (в обычном режиме окна)
    pub always_on_top: bool,
    /// Положение язычка по высоте экрана, % от верха (5–95)
    pub tab_pos_pct: u32,
    /// Прятать панель, когда переключаешься в другое окно
    pub hide_on_blur: bool,
    /// Цветовая схема: dusk / amber / indigo / aurora / sunset / ocean / lime / mono
    pub accent: String,
    /// Непрозрачность фона панели, % (50–100)
    pub opacity_pct: u32,
    /// Эффект стекла Windows: none / blur / acrylic / mica
    pub effect: String,
    /// Медленно плывущие пятна света на фоне
    pub live_background: bool,
    /// версия оформления: при переходе на новую — один раз ставим новые цвета по умолчанию
    /// (в старых файлах настроек этого поля нет → 0 → переход на новое оформление)
    #[serde(default)]
    pub style_v: u32,
    /// Глобальная клавиша показа панели, например "Ctrl+Alt+Space"
    pub hotkey: String,
    /// Запускать вместе с Windows
    pub autostart: bool,
    /// Закреплённые проекты (полные пути)
    pub pinned: Vec<PathBuf>,
    /// Клавиша для истории буфера обмена
    pub clip_hotkey: String,
    /// Запоминать, что копируется (текст), пока Верстак запущен
    pub clip_history: bool,
    /// Знакомство с программой уже показано (в старых файлах поля нет → покажем один раз)
    pub welcome_seen: bool,
    /// Проверять новые версии на GitHub при запуске
    pub check_updates: bool,
    /// На каком экране панель: "right" — самый правый монитор, "primary" — основной
    pub dock_screen: String,
    /// Пароль Верстака для флешки: только хэш (см. lock.rs). Пусто — пароль не задан
    pub usb_lock: String,
}

impl Default for Config {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            projects_root: home.join("Projects"),
            // VS Code, если установлен; иначе — программа Windows по умолчанию
            editor_cmd: if crate::actions::find_program("code").is_some() { "code".into() } else { String::new() },
            git_init: true,
            dock_right: true,
            dock_width_pct: 35,
            always_on_top: false,
            tab_pos_pct: 40,
            hide_on_blur: true,
            accent: "dusk".into(),
            opacity_pct: 100,
            effect: "none".into(),
            live_background: false,
            style_v: STYLE_V,
            hotkey: "Ctrl+Alt+Space".into(),
            autostart: false,
            pinned: Vec::new(),
            clip_hotkey: "Ctrl+Alt+V".into(),
            clip_history: true,
            welcome_seen: false,
            check_updates: true,
            usb_lock: String::new(),
            dock_screen: "right".into(),
        }
    }
}

/// Папка с настройками и шаблонами
pub const STYLE_V: u32 = 2;

pub fn app_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Verstak")
}

pub fn templates_dir() -> PathBuf {
    app_dir().join("templates")
}

fn config_path() -> PathBuf {
    app_dir().join("config.toml")
}

impl Config {
    pub fn load() -> Self {
        let mut c: Config = std::fs::read_to_string(config_path()).ok().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default();
        if c.style_v < STYLE_V {
            // новое оформление «Сумерки»: тёмные карточки, приглушённый лиловый, без размытия Windows
            c.accent = "dusk".into();
            c.effect = "none".into();
            c.opacity_pct = 100;
            c.live_background = false;
            c.style_v = STYLE_V;
            let _ = c.save();
        }
        c
    }

    pub fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(app_dir()).map_err(|e| e.to_string())?;
        let s = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(config_path(), s).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod style_tests {
    #[test]
    fn old_config_migrates_to_new_style() {
        let c: super::Config = toml::from_str("accent = \"aurora\"\neffect = \"blur\"").unwrap();
        assert_eq!(c.style_v, 0);
        assert_eq!(super::Config::default().style_v, super::STYLE_V);
    }
}
