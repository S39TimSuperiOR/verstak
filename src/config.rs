//! Настройки программы: где лежат проекты, чем их открывать.
//! Хранятся в %APPDATA%\Verstak\config.toml

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Корневая папка со всеми проектами
    pub projects_root: PathBuf,
    /// Редактор кода: команда или путь к программе. Пусто — не нужен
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
    /// Тема: emerald / cobalt / merlot / opal / lime
    pub accent: String,
    /// Непрозрачность фона панели, % (50–100)
    pub opacity_pct: u32,
    /// Эффект стекла Windows: none / blur / acrylic / mica
    pub effect: String,
    /// Свет на фоне медленно плывёт, пока панель открыта и активна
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
    /// Порядок проектов: "new" — свежие сверху, "folders" — по папкам, "name" — по имени
    pub sort: String,
    /// Проекты: "cards" — карточками с кнопками, "rows" — короткими строками
    pub view: String,
    /// Слайсер для кнопки «В слайсер»: название найденного или путь к программе. Пусто — тот, что открывает STL
    pub slicer: String,
    /// Показывать в «Свежем» и в поиске файлы из «Загрузок» и с рабочего стола
    pub fresh_places: bool,
    /// По какому шаблону создавали последний проект: он и предлагается первым
    pub template: String,
    /// Чем человек занимается (см. work.rs). Нет — не выбирал, судим по его проектам
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work: Option<Vec<String>>,
    /// О занятиях уже спросили: в знакомстве или после обновления
    pub work_asked: bool,
    /// Ставить дату в начало имени новой папки
    pub date_prefix: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            projects_root: first_root(),
            // первый найденный: VS Code, Cursor… Нет ни одного — кнопок редактора не будет
            editor_cmd: crate::actions::editors().into_iter().next().map(|e| e.cmd).unwrap_or_default(),
            git_init: true,
            dock_right: true,
            dock_width_pct: 35,
            always_on_top: false,
            tab_pos_pct: 40,
            hide_on_blur: true,
            accent: "emerald".into(),
            opacity_pct: 100,
            effect: "none".into(),
            live_background: true,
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
            sort: "new".into(),
            view: "cards".into(),
            slicer: String::new(),
            fresh_places: true,
            template: String::new(),
            work: None,
            work_asked: false,
            date_prefix: false,
        }
    }
}

pub const STYLE_V: u32 = 3;

/// Где у людей обычно лежат проекты: свои папки, потом те, что заводят Visual Studio, GitHub Desktop и редакторы JetBrains
pub fn known_roots() -> Vec<PathBuf> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let places = [Some(home.clone()), dirs::document_dir()];
    let own = places.into_iter().flatten().flat_map(|d| ["Projects", "Проекты", "Мои проекты"].map(|n| d.join(n)));
    let docs = dirs::document_dir().unwrap_or_else(|| home.clone());
    let tools = [
        home.join("source").join("repos"),
        docs.join("GitHub"),
        home.join("PycharmProjects"),
        home.join("IdeaProjects"),
        home.join("WebstormProjects"),
        home.join("AndroidStudioProjects"),
        home.join("repos"),
        home.join("dev"),
        home.join("code"),
    ];
    let mut out: Vec<PathBuf> = Vec::new();
    for p in own.chain(tools).filter(|p| p.is_dir()) {
        // «Projects» и «projects» — для Windows одна папка; «Документы» могут оказаться внутри домашней
        if !out.iter().any(|o| o.to_string_lossy().eq_ignore_ascii_case(&p.to_string_lossy())) {
            out.push(p);
        }
    }
    // пустая «Projects» рядом с полной «source\repos» — не то место
    out.sort_by_key(|p| std::fs::read_dir(p).map_or(true, |mut d| d.next().is_none()));
    out
}

/// Папка проектов для нового человека: похожая уже есть — она и нужна, иначе C:\Users\<имя>\Projects
pub fn first_root() -> PathBuf {
    known_roots().into_iter().next().unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Projects"))
}

/// Папка коротко — от домашней: «source\repos»
pub fn short(p: &Path) -> String {
    dirs::home_dir().and_then(|h| Some(p.strip_prefix(h).ok()?.display().to_string())).filter(|s| !s.is_empty()).unwrap_or_else(|| p.display().to_string())
}

/// Папка с настройками и шаблонами: %APPDATA%\Verstak. Переменная VERSTAK_DATA_DIR подменяет её —
/// так новую сборку можно запустить рядом с рабочей, не трогая настоящие настройки.
pub fn app_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("VERSTAK_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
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
        let Ok(text) = std::fs::read(config_path()) else { return Self::default() };
        let mut c: Config = toml::from_str(&String::from_utf8_lossy(&text)).unwrap_or_else(|_| {
            // файл испорчен: откладываем его в сторону, иначе первое же сохранение затрёт и пароль флешки, и закреплённые проекты
            let _ = std::fs::copy(config_path(), app_dir().join("config.broken.toml"));
            Config::default()
        });
        if c.style_v < STYLE_V {
            if c.style_v < 2 {
                crate::shelf::Snippets::keep_first();
            }
            c.restyle();
            let _ = c.save();
        }
        c.known_theme();
        // «C:/Users/…», вписанное руками, не понимают ни Проводник, ни миниатюры
        c.projects_root = c.projects_root.components().collect();
        c
    }

    /// Один раз после обновления перейти на новое оформление. Тему, которую выбрали сами, не трогаем
    fn restyle(&mut self) {
        if self.style_v < 2 {
            // самые первые версии: полупрозрачное окно с размытием Windows
            self.effect = "none".into();
            self.opacity_pct = 100;
            self.accent = Self::default().accent;
        }
        self.live_background = true; // теперь стоит, пока окно неактивно
        self.style_v = STYLE_V;
    }

    /// Темы из настроек больше нет — ставим обычную
    fn known_theme(&mut self) {
        if !crate::theme::THEMES.iter().any(|t| t.id == self.accent) {
            self.accent = Self::default().accent;
        }
    }

    pub fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(app_dir()).map_err(|e| e.to_string())?;
        let s = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        crate::safe::replace(&config_path(), s.as_bytes())
    }
}

#[cfg(test)]
mod style_tests {
    use super::{Config, STYLE_V};

    #[test]
    fn old_config_migrates_to_new_style() {
        let after = |text: &str| {
            let mut c: Config = toml::from_str(text).unwrap();
            c.restyle();
            c.known_theme();
            c
        };
        let c = after("accent = \"aurora\"\neffect = \"blur\"\nopacity_pct = 70"); // первые версии
        assert_eq!((c.accent.as_str(), c.effect.as_str(), c.opacity_pct, c.style_v), ("emerald", "none", 100, STYLE_V));
        let c = after("accent = \"dusk\"\nstyle_v = 2\nopacity_pct = 80");
        assert_eq!((c.accent.as_str(), c.opacity_pct, c.live_background), ("emerald", 80, true));
        let c = after("accent = \"lime\"\nstyle_v = 2"); // выбрали сами
        assert_eq!((c.accent.as_str(), c.style_v), ("lime", STYLE_V));
        let c = after("accent = \"ocean\"\nstyle_v = 2"); // такой темы больше нет
        assert_eq!(c.accent, "emerald");
        assert_eq!(Config::default().style_v, STYLE_V);
        assert!(crate::theme::THEMES.iter().any(|t| t.id == Config::default().accent));
    }
}
