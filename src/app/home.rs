//! Главный экран: поиск, фильтры, «Свежее», проекты.

use super::*;
use crate::code::{self, CODE};
use crate::fresh::{self, Folder, Part};
use crate::index::Hit;
use crate::kompas::Format;
use crate::project::FileEntry;
use crate::search::Query;
use crate::slicer;
use crate::theme::motion::{self, Cascade};
use crate::theme::{ic, plural};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::SystemTime;

/// Быстрые фильтры по типу содержимого
pub(super) const CATEGORIES: &[(&str, &[&str])] = &[
    ("Все", &[]),
    ("3D", &["3D", "G-code"]),
    ("Чертежи", &["DWG"]),
    ("Платы", &["KiCad", "Плата", "Sprint Layout", "Gerber", "Proteus"]),
    (CODE, &[CODE, "Прошивка"]),
    ("PDF", &["PDF"]),
    ("Документы", &["Docs"]),
    ("Фото", &["Фото"]),
    ("Макеты", &["Макет"]),
    ("Видео и звук", &["Видео", "Монтаж", "Звук", "Музыка"]),
    ("Архивы", &["Архив"]),
];

const SORTS: [(&str, &str); 3] = [("new", "Сначала новые"), ("folders", "По папкам"), ("name", "По имени")];

/// Сколько папок «Свежего», найденных деталей и строк в папке показывать сразу
const FRESH: usize = 4;
const FOUND: usize = 8;
const IN_FOLDER: usize = 3;

/// Свежее — моложе четверти часа: время в списке выделено цветом
const HOT: Duration = Duration::from_secs(15 * 60);

/// Что раскрыто и сколько показано. Сбрасывается, когда панель открывают заново
#[derive(Default)]
pub(super) struct Home {
    /// вместо «Свежего» — недавно открытые файлы
    recent: bool,
    fresh_shown: usize,
    found_shown: usize,
    /// папки «Свежего», которые раскрыли или свернули щелчком; остальные: первая открыта, прочие свёрнуты
    folded: HashMap<PathBuf, bool>,
    /// папка → сколько строк показать
    more: HashMap<PathBuf, usize>,
    /// раскрытый проект и тот, что был раскрыт до него: он ещё сворачивается
    pub(super) open: Option<PathBuf>,
    was_open: Option<PathBuf>,
    /// выбирают стрелками: до этого ни одна строка не подсвечена
    pub(super) by_keys: bool,
    to_top: bool,
    /// прокрутить к раскрытому проекту
    to_open: bool,
}

impl Home {
    pub(super) fn reset(&mut self) {
        *self = Home { to_top: true, ..Default::default() };
    }
    pub(super) fn set_recent(&mut self, on: bool) {
        self.recent = on;
    }
    pub(super) fn show_fresh(&mut self, n: usize) {
        self.fresh_shown = n;
    }
    pub(super) fn show_more(&mut self, dir: Option<PathBuf>, n: usize) {
        match dir {
            Some(d) => {
                self.more.insert(d, n);
            }
            None => self.found_shown = n,
        }
    }
    pub(super) fn fold(&mut self, dir: PathBuf, folded: bool) {
        self.folded.insert(dir, folded);
    }
    pub(super) fn expand(&mut self, project: Option<PathBuf>) {
        self.was_open = std::mem::replace(&mut self.open, project);
    }
    pub(super) fn go_to(&mut self, project: PathBuf) {
        self.expand(Some(project));
        self.to_open = true;
    }
}

#[derive(Clone, PartialEq, Default)]
struct ViewKey {
    query: String,
    category: usize,
    group: Option<String>,
    status: u8,
    sort: String,
    scan: u64,
    docs: u64,
    pins: usize,
    recent: Option<(PathBuf, i64)>,
    open: Option<PathBuf>,
    works: Works,
}

/// Готовый к показу список. Пересчитывается, только когда изменился запрос, фильтр или содержимое.
#[derive(Default)]
pub(super) struct View {
    key: Option<ViewKey>,
    query: Option<Query>,
    fresh: Vec<Folder>,
    recent: Vec<(PathBuf, &'static str, i64)>,
    parts: Vec<Part>,
    projects: Vec<usize>,
    hits: Vec<Hit>,
    /// сколько в каждой категории проектов, а при поиске — найденного
    counts: Vec<usize>,
    /// нашлось бы, если снять фильтры
    outside: usize,
    /// лучший результат — проект, а не файл
    projects_first: bool,
    /// файлы раскрытых проектов по папкам
    inside: HashMap<PathBuf, Vec<Folder>>,
}

/// Клавиши, нажатые в этом кадре: действуют на выбранный пункт
#[derive(Default, Clone, Copy)]
pub(super) struct Keys {
    pub(super) down: bool,
    pub(super) up: bool,
    pub(super) enter: bool,
    pub(super) ctrl_enter: bool,
    pub(super) shift_enter: bool,
    pub(super) expand: bool,
    pub(super) alt: Option<u8>,
}

/// Появление карточек одна за другой: как и сколько уже показано
struct Fill {
    how: Cascade,
    n: usize,
}

impl Fill {
    fn next<R>(&mut self, ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        self.n += 1;
        motion::enter(ui, &self.how, self.n - 1, add)
    }
}

/// Строки только что раскрытой папки или проекта: одна за другой, с небольшим сдвигом
fn unfold(ui: &egui::Ui, id: egui::Id, open: bool) -> Cascade {
    Cascade { since: motion::changed(ui.ctx(), id.with("unfold"), open), step: 0.025, secs: 0.18, dy: 4.0 }
}

/// Счётчик пунктов списка для стрелок ↑↓
pub(super) struct Nav {
    n: usize,
    sel: usize,
    rect: Option<egui::Rect>,
    keys: Keys,
}

impl Nav {
    /// Для того, что сворачивается: ни один пункт не выбран
    fn idle() -> Self {
        Nav { n: 0, sel: usize::MAX, rect: None, keys: Keys::default() }
    }
    /// Следующий пункт: выбран ли он
    pub(super) fn item(&mut self) -> bool {
        self.n += 1;
        self.n - 1 == self.sel
    }
    /// Нажатые клавиши, если пункт выбран
    pub(super) fn keys(&mut self, selected: bool, rect: egui::Rect) -> Keys {
        if selected {
            self.rect = Some(rect);
            self.keys
        } else {
            Keys::default()
        }
    }
}

fn in_category(cat: usize, kind: &str) -> bool {
    let kinds = CATEGORIES[cat.min(CATEGORIES.len() - 1)].1;
    // у проекта с кодом метка — это язык: Python, C#…
    kinds.is_empty() || kinds.contains(&kind) || (kinds.contains(&CODE) && code::is(kind))
}

/// Какие типы файлов есть хоть где-нибудь: по одному ответу на каждую из `CATEGORIES`
pub(super) fn kinds_present<'a>(projects: impl Iterator<Item = &'a Project>) -> Vec<bool> {
    let kinds: HashSet<&str> = projects.flat_map(|p| p.kinds.iter().copied().chain(p.files.iter().map(|f| f.kind))).collect();
    (0..CATEGORIES.len()).map(|c| kinds.iter().any(|k| in_category(c, k))).collect()
}

/// Файл и так виден в списке файлов проекта (PDF, документы, таблицы), а не только в поиске по содержимому
fn listed(d: &crate::index::Doc) -> bool {
    d.page.is_some() || project::file_kind(&d.path.file_name().unwrap_or_default().to_string_lossy()).is_some()
}

fn doc_kind(d: &crate::index::Doc) -> &'static str {
    let ext = d.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if d.page.is_some() {
        "PDF"
    } else if listed(d) || matches!(ext.as_str(), "md" | "txt") {
        "Docs"
    } else {
        CODE
    }
}

impl VerstakApp {
    fn by_status(&self, p: &Project) -> bool {
        match self.status_filter {
            StatusFilter::Current => p.meta.status != Status::Archive,
            StatusFilter::All => true,
            StatusFilter::Only(s) => p.meta.status == s,
        }
    }

    fn passes(&self, p: &Project) -> bool {
        self.by_status(p) && self.group_filter.as_ref().is_none_or(|g| *g == p.group)
    }

    /// Сколько проектов в папке — тех, что сейчас видны в списке
    fn count_in(&self, group: Option<&str>) -> usize {
        self.projects.iter().filter(|p| self.by_status(p) && group.is_none_or(|g| p.group == g)).count()
    }

    fn filtered(&self) -> bool {
        self.category != 0 || self.group_filter.is_some() || self.status_filter != StatusFilter::Current
    }

    pub(super) fn drop_filters(&mut self) {
        self.category = 0;
        self.group_filter = None;
        self.status_filter = StatusFilter::Current;
    }

    /// Пересчитать список, если что-то изменилось
    pub(super) fn refresh_view(&mut self) {
        let key = ViewKey {
            query: self.search.trim().to_string(),
            category: self.category,
            group: self.group_filter.clone(),
            status: match self.status_filter {
                StatusFilter::Current => 0,
                StatusFilter::All => 1,
                StatusFilter::Only(s) => 2 + s as u8,
            },
            sort: self.cfg.sort.clone(),
            scan: self.scan_gen,
            // пока ничего не ищут, содержимое файлов на список не влияет
            docs: if self.search.trim().is_empty() { 0 } else { self.index.gen },
            pins: self.cfg.pinned.len(),
            recent: self.recent.items.first().map(|r| (r.path.clone(), r.at)),
            open: self.home.open.clone(),
            works: self.works,
        };
        if self.view.key.as_ref() == Some(&key) {
            return;
        }
        let mut v = View::default();
        let q = Query::new(&key.query);
        let (cat, searching) = (self.category, !q.is_empty());
        let ok: Vec<bool> = self.projects.iter().map(|p| self.passes(p)).collect();
        let places = self.group_filter.is_none() && matches!(self.status_filter, StatusFilter::Current | StatusFilter::All);
        let project_in = |p: &Project, c: usize| CATEGORIES[c].1.is_empty() || p.kinds.iter().any(|k| in_category(c, k));

        if searching {
            v.counts = vec![0; CATEGORIES.len()];
            // файлы проектов и «Загрузок»; `pass` — проходит фильтры папки и статуса
            let mut found: Vec<(i32, Arc<FileEntry>, String, bool)> = Vec::new();
            let sources = self.projects.iter().zip(ok.iter().copied()).chain(self.places.iter().map(|p| (p, places)));
            for (p, pass) in sources {
                for f in p.all() {
                    // исходники — только по имени файла: по папке «src» нашлись бы сотни
                    let named = || q.in_name(&f.key) || (f.kind != CODE && q.in_name(&f.dirs));
                    let Some(score) = q.score(&f.key, &f.ctx, f.at).filter(|_| named()) else { continue };
                    let place = match f.rel.rsplit_once(" / ") {
                        Some((dir, _)) => format!("{} / {dir}", p.title()),
                        None => p.title(),
                    };
                    found.push((score - if f.old { 40 } else { 0 }, f.clone(), place, pass));
                }
            }
            found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.at.cmp(&a.1.at)).then_with(|| a.1.rel.cmp(&b.1.rel)));
            let shown = |f: &&(i32, Arc<FileEntry>, String, bool)| f.3 && in_category(cat, f.1.kind);
            let best_file = found.iter().find(shown).map(|f| f.0);
            let place: HashMap<&Path, &String> = found.iter().map(|f| (f.1.path.as_path(), &f.2)).collect();
            let place = |f: &FileEntry| place.get(f.path.as_path()).map(|p| p.to_string()).unwrap_or_default();
            v.parts = fresh::parts(found.iter().filter(shown).map(|f| f.1.clone()), place);
            // счётчики — по деталям, как в списке: рычаг.stl и рычаг.stp — это одно
            let none = |_: &FileEntry| String::new();
            for part in fresh::parts(found.iter().filter(|f| f.3).map(|f| f.1.clone()), none) {
                for (c, n) in v.counts.iter_mut().enumerate() {
                    *n += part.files.iter().any(|f| in_category(c, f.kind)) as usize;
                }
            }
            v.outside = fresh::parts(found.iter().map(|f| f.1.clone()), none).len().saturating_sub(v.parts.len());
            // проекты
            let mut projects: Vec<(i32, usize)> = Vec::new();
            for (i, p) in self.projects.iter().enumerate() {
                let Some(score) = q.score(&p.key, &p.ctx, p.modified) else { continue };
                if ok[i] {
                    for (c, n) in v.counts.iter_mut().enumerate() {
                        *n += project_in(p, c) as usize;
                    }
                }
                if ok[i] && project_in(p, cat) { projects.push((score, i)) } else { v.outside += 1 }
            }
            projects.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| self.projects[b.1].modified.cmp(&self.projects[a.1].modified)));
            v.projects_first = projects.first().map(|p| p.0) > best_file;
            v.projects = projects.into_iter().map(|p| p.1).collect();
            // внутри PDF, документов и исходников; исходники — ещё и по имени файла
            let allowed = |d: &crate::index::Doc| {
                in_category(cat, doc_kind(d))
                    && (self.group_filter.is_none() && self.status_filter == StatusFilter::All
                        || self.projects.iter().zip(&ok).any(|(p, ok)| *ok && d.path.starts_with(&p.path)))
            };
            let mut named: Vec<(i32, usize)> = Vec::new();
            let known: HashSet<&Path> = found.iter().map(|f| f.1.path.as_path()).collect();
            for (i, d) in self.index.docs.iter().enumerate() {
                // PDF, документы и последние исходники уже есть среди файлов проекта
                if !listed(d) && !known.contains(d.path.as_path()) && q.in_name(&d.key) {
                    if let Some(s) = q.score(&d.key, &crate::search::Key::default(), d.at) {
                        if allowed(d) {
                            named.push((s, i));
                        }
                    }
                }
            }
            named.sort_by_key(|n| std::cmp::Reverse(n.0));
            v.hits = named.iter().take(8).map(|n| Hit { doc: n.1, line: Some(1), snippet: String::new() }).collect();
            if key.query.chars().count() >= 3 {
                let have: HashSet<usize> = v.hits.iter().map(|h| h.doc).collect();
                v.hits.extend(crate::index::search(&self.index.docs, &key.query, 25, allowed).into_iter().filter(|h| !have.contains(&h.doc)));
            }
        } else {
            let sources = self.projects.iter().zip(&ok).filter(|(_, ok)| **ok).map(|(p, _)| p);
            // правки в коде — тем, кто его пишет; под фильтром «Код» — всем
            let code = if CATEGORIES[cat].0 == CODE { 3 } else { self.works.on(Work::Code) as usize };
            v.fresh = fresh::folders(sources, |f| !f.old && f.at.is_some() && in_category(cat, f.kind), 2, code);
            if places {
                // из «Загрузок» — только то, с чем здесь работают, и одной строкой
                let useful = |f: &FileEntry| f.at.is_some() && in_category(cat, f.kind) && !(cat == 0 && (project::is_media(f.kind) || matches!(f.kind, "Архив" | "Прошивка")));
                v.fresh.extend(fresh::folders(&self.places, useful, 1, 0));
            }
            v.fresh.sort_by_key(|f| std::cmp::Reverse(f.at));
            v.recent = self
                .recent
                .items
                .iter()
                .map(|r| (r, r.path.is_dir()))
                .filter(|(r, dir)| *dir || r.path.is_file())
                .map(|(r, dir)| {
                    let name = r.path.file_name().unwrap_or_default().to_string_lossy().to_string();
                    (r.path.clone(), if dir { "Папка" } else { project::kind_of_file(&name) }, r.at)
                })
                .filter(|(_, kind, _)| cat == 0 || in_category(cat, kind))
                .take(12)
                .collect();
            v.projects = (0..self.projects.len()).filter(|&i| ok[i] && project_in(&self.projects[i], cat)).collect();
            v.counts = (0..CATEGORIES.len()).map(|c| self.projects.iter().zip(&ok).filter(|(p, ok)| **ok && project_in(p, c)).count()).collect();
            let name = |i: &usize| self.projects[*i].name.to_lowercase();
            match self.cfg.sort.as_str() {
                "folders" => v.projects.sort_by_cached_key(|i| (self.projects[*i].group.clone(), self.projects[*i].rel.to_lowercase())),
                "name" => v.projects.sort_by_cached_key(name),
                _ => v.projects.sort_by_key(|&i| std::cmp::Reverse(self.projects[i].modified)),
            }
            v.projects.sort_by_key(|&i| !self.cfg.pinned.contains(&self.projects[i].path)); // закреплённые — сверху
        }
        for path in [&self.home.open, &self.home.was_open].into_iter().flatten() {
            if let Some(p) = self.projects.iter().find(|p| p.path == *path) {
                v.inside.insert(path.clone(), fresh::folders([p], |f| in_category(cat, f.kind), usize::MAX, usize::MAX));
            }
        }
        v.query = Some(q);
        v.key = Some(key);
        self.view = v;
    }

    // ------------------------------------------------------------ шапка

    pub(super) fn header(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);
        ui.horizontal(|ui| {
            // в узкой панели значок и шестерёнка уступают место вкладкам: справка и настройки есть и в меню «⋯»
            let room = ui.available_width();
            let narrow = room < 345.0;
            let count = |name: &str, n: usize| if n > 0 { format!("{name} {n}") } else { name.to_string() };
            let (shelf, clip) = (count("Полка", self.shelf.items.len()), count("Буфер", self.clips.len()));
            let names = ["Проекты", &shelf, &clip];
            // что поместится: сначала слова на главной кнопке, потом название программы
            let icons = if narrow { 1.0 } else { 2.0 } * (theme::BTN_H + 4.0) + 8.0;
            let logo = if narrow { 0.0 } else { theme::LOGO + 8.0 };
            let left = room - theme::tabs_width(ui, &names) - logo - icons - theme::primary_width(ui, "Новый проект");
            let worded = left >= 0.0;
            if !narrow && theme::logo(ui, left >= theme::logo_width(ui) + 12.0, self.scan_rx.is_some()).on_hover_text("Что умеет Верстак").clicked() {
                self.help.show_features();
            }
            let tabs = [Tab::Projects, Tab::Shelf, Tab::Clip];
            let cur = tabs.iter().position(|t| *t == self.tab).unwrap_or(0);
            let max = if worded { f32::INFINITY } else { ui.available_width() - icons - theme::BTN_H };
            if let Some(i) = theme::tabs(ui, "tabs", &names, cur, max) {
                self.tab = tabs[i];
                self.sel = 0;
                self.focus_search = true;
            }
            if self.scan_rx.is_some() && self.projects.is_empty() {
                ui.spinner();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if theme::primary_icon(ui, ic::ADD, if worded { "Новый проект" } else { "" }).on_hover_text("Новый проект (Ctrl+N)").clicked() {
                    self.open_new_project(None);
                }
                ui.spacing_mut().item_spacing.x = 4.0;
                let more = theme::icon_button(ui, ic::MORE).on_hover_text("GitHub, флешка, справка, выход");
                egui::Popup::menu(&more).show(|ui| self.main_menu(ui));
                if !narrow && theme::icon_button(ui, ic::SETTINGS).on_hover_text("Настройки").clicked() {
                    self.open_settings(None);
                }
            });
        });
        self.status_strip(ui);
        let hint = match self.tab {
            Tab::Clip => "Найти в буфере и заготовках",
            _ if ui.available_width() < 345.0 => "Файл, папка или текст",
            _ => "Файл, папка, проект или текст внутри файла",
        };
        // щёлкнули по списку и начали печатать: курсора в поиске уже нет, но буквы всё равно идут туда
        let typed: String = if ui.memory(|m| m.focused().is_none()) && !self.dialog_open() && !egui::Popup::is_any_open(ui.ctx()) {
            ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Text(t) = e { Some(t.as_str()) } else { None }).collect())
        } else {
            String::new()
        };
        let typed = typed.trim_start();
        self.search += typed;
        let r = theme::search_field(ui, &mut self.search, hint);
        if self.focus_search || !typed.is_empty() || ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
            r.request_focus();
            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                let end = egui::text::CCursor::new(self.search.chars().count());
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                st.store(ui.ctx(), r.id);
            }
            self.focus_search = false;
        }
        if r.changed() || !typed.is_empty() {
            self.sel = 0; // новый запрос — выбор с первого результата
            self.home.found_shown = 0;
            self.home.to_top = true;
            if self.tab == Tab::Shelf && !self.search.is_empty() {
                self.tab = Tab::Projects; // на полке искать нечего
            }
        }
        if self.tab == Tab::Projects {
            self.filters(ui);
        }
    }

    fn main_menu(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        if theme::menu_item(ui, ic::GLOBE, "GitHub — версии проектов").clicked() {
            self.github.show();
        }
        if theme::menu_item(ui, ic::USB, "Флешка — выгрузить или загрузить").clicked() {
            self.usb.show(false);
        }
        if theme::menu_item(ui, ic::FOLDER, "Папка проектов").clicked() {
            self.run_act(Act::Open(self.cfg.projects_root.clone()));
        }
        if theme::menu_item(ui, ic::REFRESH, "Обновить список  (F5)").clicked() {
            self.rescan();
        }
        ui.separator();
        if theme::menu_item(ui, ic::SETTINGS, "Настройки").clicked() {
            self.open_settings(None);
        }
        if theme::menu_item(ui, ic::HELP, "Что умеет Верстак").clicked() {
            self.help.show_features();
        }
        if theme::menu_item(ui, ic::POWER, "Выйти из Верстака").clicked() {
            self.quit();
        }
    }

    /// Полоска состояния: появляется, только когда что-то происходит
    fn status_strip(&mut self, ui: &mut egui::Ui) {
        if let Some(f) = self.usb.fraction() {
            if theme::icon_text(ui, ic::USB, &format!("Флешка: {:.0} %", f * 100.0)).clicked() {
                self.usb.show(false);
            }
        }
        if let Some(rel) = self.update.available.clone() {
            ui.horizontal(|ui| {
                let label = if self.update.ready() {
                    "Поставить обновление".to_string()
                } else if self.update.downloading() {
                    "Скачиваю обновление…".to_string()
                } else {
                    format!("Обновить до {}", rel.version)
                };
                if theme::chip_icon(ui, ic::DOWNLOAD, &label, true).on_hover_text("Скачать и поставить новую версию с GitHub. Настройки и проекты сохранятся").clicked() {
                    self.install_update();
                }
                if theme::text_button(ui, "", "Что нового").clicked() {
                    let _ = actions::open_path(Path::new(&rel.page));
                }
            });
        }
    }

    fn filters(&mut self, ui: &mut egui::Ui) {
        self.refresh_view();
        let counts = self.view.counts.clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let searching = !self.search.trim().is_empty();
            let label = |i: usize| match counts.get(i) {
                Some(n) if *n > 0 => format!("{} {n}", CATEGORIES[i].0),
                _ => CATEGORIES[i].0.to_string(),
            };
            // показываем только типы, которые вообще есть у пользователя; не поместившиеся — в «Ещё»
            let mut have: Vec<usize> = (0..CATEGORIES.len())
                .filter(|&c| c == 0 || c == self.category || self.have.get(c) == Some(&true))
                .collect();
            // то, чем человек занимается, — первым
            have.sort_by_key(|&c| c != 0 && !CATEGORIES[c].1.iter().any(|k| self.works.does(k)));
            let room = ui.available_width() - theme::BTN_H - 6.0;
            let width = |c: &usize| theme::button_width(ui, &label(*c)) + 6.0;
            let mut shown = have.clone();
            let mut hidden: Vec<usize> = Vec::new();
            if shown.iter().map(width).sum::<f32>() > room {
                let more = theme::button_width(ui, "Ещё") + 26.0;
                while shown.len() > 1 && shown.iter().map(width).sum::<f32>() + more > room {
                    // выбранный тип не прячем
                    let last = if shown.last() == Some(&self.category) { shown.len() - 2 } else { shown.len() - 1 };
                    if last == 0 {
                        break;
                    }
                    hidden.insert(0, shown.remove(last));
                }
            }
            let mut pick = None;
            for c in shown {
                // в PDF, документах и коде совпадение может быть внутри файла — их не гасим
                let inside = CATEGORIES[c].1.iter().any(|k| matches!(*k, "PDF" | "Docs" | CODE));
                let none = searching && counts.get(c) == Some(&0) && c != self.category && !inside;
                if ui.scope(|ui| {
                    if none {
                        ui.multiply_opacity(0.45);
                    }
                    theme::chip(ui, &label(c), c == self.category)
                }).inner.clicked() {
                    pick = Some(c);
                }
            }
            if !hidden.is_empty() {
                let r = theme::chip_icon(ui, ic::DOWN, "Ещё", false);
                egui::Popup::menu(&r).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for c in hidden {
                        let kind = CATEGORIES[c].1.first().copied().unwrap_or("");
                        if theme::menu_item(ui, theme::kind_icon(kind), &label(c)).clicked() {
                            pick = Some(c);
                        }
                    }
                });
            }
            if let Some(c) = pick {
                // повторный щелчок по выбранному снимает фильтр
                self.category = if c == self.category { 0 } else { c };
                self.sel = 0;
                self.home.to_top = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let on = self.group_filter.is_some() || self.status_filter != StatusFilter::Current;
                let r = theme::chip_icon(ui, ic::FILTER, "", on).on_hover_text("Папка, статус и порядок");
                egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.filter_menu(ui));
            });
        });
        // включённые фильтры видны и снимаются одним щелчком
        if self.group_filter.is_some() || self.status_filter != StatusFilter::Current {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                if let Some(g) = self.group_filter.clone() {
                    if theme::chip_icon(ui, ic::CLOSE, &g, true).on_hover_text("Показать все папки").clicked() {
                        self.group_filter = None;
                    }
                }
                let status = match self.status_filter {
                    StatusFilter::Current => None,
                    StatusFilter::All => Some("вместе с архивом"),
                    StatusFilter::Only(s) => Some(s.label()),
                };
                if let Some(s) = status {
                    if theme::chip_icon(ui, ic::CLOSE, s, true).on_hover_text("Снять фильтр").clicked() {
                        self.status_filter = StatusFilter::Current;
                    }
                }
            });
        }
    }

    fn filter_menu(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let item = |ui: &mut egui::Ui, on: bool, text: &str| theme::menu_item(ui, if on { ic::CHECK } else { "" }, text).clicked();
        let title = |ui: &mut egui::Ui, t: &str| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                theme::section(ui, t);
            });
        };
        let was = (self.group_filter.clone(), self.status_filter);
        // меню запоминает высоту первого показа: без нижней границы последняя строка пряталась под прокрутку
        let height = (theme::panel(ui.ctx()).height() - 220.0).max(200.0);
        egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
            title(ui, "Порядок проектов");
            for (id, name) in SORTS {
                if item(ui, self.cfg.sort == id, name) {
                    self.cfg.sort = id.into();
                    let _ = self.cfg.save();
                }
            }
            title(ui, "Статус");
            let all = [(StatusFilter::Current, "Все, кроме архива"), (StatusFilter::All, "Вместе с архивом")];
            for (s, name) in all.into_iter().chain([Status::Active, Status::Waiting, Status::Archive].map(|s| (StatusFilter::Only(s), s.label()))) {
                if item(ui, self.status_filter == s, name) {
                    self.status_filter = s;
                }
            }
            // у кого проекты лежат без групп, выбирать нечего
            if self.projects.iter().any(|p| !p.group.is_empty()) {
                title(ui, "Папка");
                if item(ui, self.group_filter.is_none(), "Все папки") {
                    self.group_filter = None;
                }
            }
            for g in self.groups.clone() {
                let n = self.count_in(Some(&g));
                if n > 0 && item(ui, self.group_filter.as_ref() == Some(&g), &format!("{g}  ·  {n}")) {
                    self.group_filter = Some(g);
                }
            }
        });
        if (self.group_filter.clone(), self.status_filter) != was {
            self.sel = 0;
            self.home.to_top = true;
            ui.close();
        }
    }

    /// Папки слева — в широком окне
    pub(super) fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        theme::section(ui, "Папки");
        egui::ScrollArea::vertical().show(ui, |ui| theme::card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            let all = plural(self.count_in(None), "проект", "проекта", "проектов");
            if theme::row(ui, "all", &theme::Row { kind: "Папка", title: "Все", right: &all, selected: self.group_filter.is_none(), height: 32.0, ..Default::default() }).0.clicked() {
                self.group_filter = None;
            }
            for g in self.groups.clone() {
                let n = self.count_in(Some(&g));
                if n == 0 && g.starts_with('_') {
                    continue; // служебные папки («_to_review») проектами не считаются
                }
                let on = self.group_filter.as_ref() == Some(&g);
                let right = if n > 0 { n.to_string() } else { String::new() };
                let (r, _) = theme::row(ui, &g, &theme::Row { kind: "Папка", title: &g, right: &right, selected: on, height: 32.0, ..Default::default() });
                if r.clicked() {
                    self.group_filter = (!on).then(|| g.clone());
                }
                r.context_menu(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if theme::menu_item(ui, ic::ADD, "Новый проект здесь").clicked() {
                        self.open_new_project(Some(g.clone()));
                    }
                    if theme::menu_item(ui, ic::FOLDER, "Открыть папку").clicked() {
                        self.run_act(Act::Open(self.cfg.projects_root.join(&g)));
                    }
                });
            }
        }));
    }

    // ------------------------------------------------------------ список

    pub(super) fn home_ui(&mut self, ui: &mut egui::Ui) {
        self.refresh_view();
        let searching = self.view.query.as_ref().is_some_and(|q| !q.is_empty());
        // сменили фильтр, порядок или вид — карточки появляются одна за другой
        let shown = (self.category, self.group_filter.clone(), self.status_filter, self.cfg.sort.clone(), self.cfg.view.clone(), self.home.recent);
        let (dy, secs, step) = theme::cur().refill;
        let mut fill = Fill { how: Cascade { since: motion::changed(ui.ctx(), egui::Id::unique("home-fill"), shown), step, secs, dy }, n: 0 };
        self.list(ui, "home", |this, ui, nav, acts| {
            ui.spacing_mut().item_spacing.y = 7.0;
            if this.projects.is_empty() && this.scan_rx.is_some() {
                ui.add_space(48.0);
                ui.vertical_centered(|ui| theme::note(ui, "Ищу проекты…"));
            } else if this.projects.is_empty() && !searching && this.view.fresh.is_empty() {
                this.welcome(ui, acts);
            } else if searching {
                this.results(ui, &mut fill, nav, acts);
            } else {
                this.fresh_section(ui, &mut fill, nav, acts);
                this.projects_section(ui, &mut fill, nav, acts, false);
            }
        });
    }

    /// Прокручиваемый список вкладки: стрелки ↑↓, поля, мягко гаснущие края
    pub(super) fn list(&mut self, ui: &mut egui::Ui, id: &str, add: impl FnOnce(&Self, &mut egui::Ui, &mut Nav, &mut Vec<Act>)) {
        // при поиске Enter открывает первый результат, поэтому он выбран сразу; иначе выбор начинают стрелки
        let on = self.home.by_keys || !self.search.trim().is_empty();
        if self.nav_len > 0 && (self.keys.down || self.keys.up) {
            if on {
                self.sel = if self.keys.down { (self.sel + 1).min(self.nav_len - 1) } else { self.sel.saturating_sub(1) };
            }
            self.home.by_keys = true;
            self.scroll_to_sel = true;
        }
        let on = on || self.home.by_keys;
        let mut acts: Vec<Act> = Vec::new();
        let mut nav = Nav { n: 0, sel: if on { self.sel } else { usize::MAX }, rect: None, keys: self.keys };
        let mut area = egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]);
        if std::mem::take(&mut self.home.to_top) {
            area = area.vertical_scroll_offset(0.0);
        }
        let this = &*self;
        let out = area.show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(theme::GUTTER as i8, 4)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.0;
                add(this, ui, &mut nav, &mut acts);
                ui.add_space(28.0);
                if let (true, Some(r)) = (this.scroll_to_sel, nav.rect) {
                    ui.scroll_to_rect(r.expand(28.0), None);
                }
            });
        });
        // края списка мягко гаснут — видно, что дальше есть ещё
        // (только под карточками: иначе закрасило бы кромку и скруглённые углы панели)
        let r = out.inner_rect.shrink2(egui::vec2(theme::GUTTER, 0.0));
        let (top, left) = (out.state.clamped_offset().y, out.content_size.y - out.inner_rect.height() - out.state.clamped_offset().y);
        self.scrolled = top;
        if let Some(bd) = &self.backdrop {
            if top > 1.0 {
                bd.fade(ui.painter(), r.with_max_y(r.top() + 22.0), true);
            }
            if left > 1.0 {
                bd.fade(ui.painter(), r.with_min_y(r.bottom() - 30.0), false);
            }
        }
        self.scroll_to_sel = false;
        self.home.to_open = false;
        self.nav_len = nav.n;
        self.sel = self.sel.min(self.nav_len.saturating_sub(1));
        for a in acts {
            self.run_act(a);
        }
    }

    /// Пустая папка проектов (новый компьютер): объясняем, что делать
    fn welcome(&self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new("Здесь появятся твои проекты").font(theme::semi(16.0)));
            ui.add_space(4.0);
            let text = format!(
                "Верстак показывает папки из {}.\nСоздай первый проект или перенеси туда свои папки — они появятся сами.",
                self.cfg.projects_root.display()
            );
            theme::note(ui, &text);
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                // кнопки — по центру, как и текст над ними
                let buttons = ["Новый проект", "Открыть папку", "Выбрать другую…"].map(|t| theme::button_width(ui, t));
                let w = buttons.iter().sum::<f32>() + 2.0 * ui.spacing().item_spacing.x;
                ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                if theme::primary_button(ui, "Новый проект").clicked() {
                    acts.push(Act::NewProject);
                }
                if theme::ghost_button(ui, "Открыть папку").clicked() {
                    acts.push(Act::Open(self.cfg.projects_root.clone()));
                }
                if theme::ghost_button(ui, "Выбрать другую…").clicked() {
                    acts.push(Act::PickRoot);
                }
            });
        });
    }

    fn results(&self, ui: &mut egui::Ui, fill: &mut Fill, nav: &mut Nav, acts: &mut Vec<Act>) {
        let v = &self.view;
        if v.projects_first {
            self.projects_section(ui, fill, nav, acts, true);
        }
        if !v.parts.is_empty() {
            title(ui, &format!("Файлы · {}", v.parts.len()), |_| {});
            let n = if self.home.found_shown > 0 { self.home.found_shown } else { FOUND };
            let sib: Vec<PathBuf> = v.parts.iter().take(n).map(|p| p.main().path.clone()).collect();
            group(ui, |ui| {
                for p in v.parts.iter().take(n) {
                    self.part_row(ui, "found", p, &p.place, false, 0.0, &sib, nav, acts);
                }
            });
            if v.parts.len() > n && more(ui, &format!("Показать ещё {}", (v.parts.len() - n).min(20))) {
                acts.push(Act::More(None, n + 20));
            }
        }
        if !v.projects_first {
            self.projects_section(ui, fill, nav, acts, true);
        }
        if !v.hits.is_empty() {
            title(ui, "Внутри файлов", |_| {});
            group(ui, |ui| {
                for h in &v.hits {
                    self.hit_row(ui, h, nav, acts);
                }
            });
        }
        if v.parts.is_empty() && v.projects.is_empty() && v.hits.is_empty() {
            ui.add_space(36.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("Ничего не найдено").font(theme::semi(16.0)));
                let text = match v.outside {
                    0 => "Попробуй часть слова: ищется и по-русски, и транслитом.",
                    _ if self.filtered() => "Мешают фильтры: без них совпадения есть.",
                    _ => "Совпадения есть только в архиве.",
                };
                theme::note(ui, text);
            });
        }
        if v.outside > 0 {
            ui.add_space(6.0);
            ui.vertical_centered(|ui| {
                let place = if self.filtered() { "Без фильтров" } else { "В архиве" };
                if theme::icon_text(ui, ic::FILTER, &format!("{place} нашлось ещё {}", v.outside)).clicked() {
                    acts.push(Act::DropFilters);
                }
            });
        }
        let (text, pdf) = self.index.left();
        if text || pdf > 0 {
            ui.add_space(6.0);
            let left = if pdf > 0 { format!(", осталось PDF: {pdf}") } else { String::new() };
            theme::note(ui, &format!("Ещё читаю содержимое файлов{left} — результатов может стать больше"));
        }
    }

    // ---- «Свежее»

    fn fresh_section(&self, ui: &mut egui::Ui, fill: &mut Fill, nav: &mut Nav, acts: &mut Vec<Act>) {
        let v = &self.view;
        if v.fresh.is_empty() && v.recent.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            if let Some(i) = theme::segmented(ui, "fresh", &["Свежее", "Недавно открытые"], self.home.recent as usize) {
                acts.push(Act::ShowRecent(i == 1));
            }
        });
        if self.home.recent {
            let sib: Vec<PathBuf> = v.recent.iter().map(|r| r.0.clone()).collect();
            if v.recent.is_empty() {
                theme::note(ui, "Здесь будут файлы, которые ты открывал из Верстака");
            } else {
                fill.next(ui, |ui| group(ui, |ui| {
                    for (path, kind, at) in &v.recent {
                        self.recent_row(ui, path, kind, *at, &sib, nav, acts);
                    }
                }));
            }
        } else {
            let n = if self.home.fresh_shown > 0 { self.home.fresh_shown } else { FRESH };
            for (i, f) in v.fresh.iter().take(n).enumerate() {
                fill.next(ui, |ui| self.fresh_card(ui, f, i == 0, nav, acts));
            }
            if v.fresh.is_empty() {
                theme::note(ui, "Файлов такого типа пока нет");
            }
            if v.fresh.len() > n && more(ui, "Показать ещё папки") {
                acts.push(Act::MoreFresh(n + 6));
            }
        }
        ui.add_space(6.0);
    }

    fn fresh_card(&self, ui: &mut egui::Ui, f: &Folder, first: bool, nav: &mut Nav, acts: &mut Vec<Act>) {
        let open = !self.home.folded.get(&f.dir).copied().unwrap_or(!first);
        let id = egui::Id::unique(("fresh-card", &f.dir));
        let selected = nav.item();
        theme::card(ui, id, 4, selected, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            let now = SystemTime::now();
            // у свёрнутой папки сразу видно, что именно появилось
            let what = match f.parts.len() {
                n if open => plural(n, "файл", "файла", "файлов"),
                n if n > 2 => format!("{}, {} и ещё {}", f.parts[0].stem, f.parts[1].stem, n - 2),
                _ => f.parts.iter().map(|p| p.stem.as_str()).collect::<Vec<_>>().join(", "),
            };
            let sub = if f.sub.is_empty() { what } else { format!("{}  ·  {what}", f.sub) };
            let (r, spot) = theme::row(ui, ("fresh", &f.dir), &theme::Row {
                kind: "Папка",
                title: &f.project,
                strong: true,
                sub: &sub,
                right: &fresh::ago(f.at, now),
                hot: now.duration_since(f.at).is_ok_and(|d| d < HOT),
                selected,
                actions: 88.0,
                idle: 28.0,
                height: 48.0,
                head: true,
                ..Default::default()
            });
            let menu = |ui: &mut egui::Ui, acts: &mut Vec<Act>| self.folder_menu(ui, f, acts);
            if let Some(s) = spot {
                theme::row_actions(ui, &s, |ui| {
                    if theme::fold_button(ui, id, open).on_hover_text(if open { "Свернуть" } else { "Показать файлы" }).clicked() {
                        acts.push(Act::Fold(f.dir.clone(), open));
                    }
                    if s.full {
                        theme::row_menu(ui, &r, |ui| menu(ui, acts));
                        if theme::icon_button(ui, ic::FOLDER_OPEN).on_hover_text("Открыть папку в Проводнике").clicked() {
                            acts.push(Act::Open(f.dir.clone()));
                        }
                    }
                });
            }
            r.context_menu(|ui| menu(ui, acts));
            let k = nav.keys(selected, r.rect);
            if r.clicked() || k.expand {
                acts.push(Act::Fold(f.dir.clone(), open));
            } else if k.enter || k.ctrl_enter {
                acts.push(Act::Open(f.dir.clone()));
            } else if k.shift_enter {
                if let Some(p) = f.parts.iter().map(|p| p.paths()).find(|p| p.iter().any(|f| slicer::printable(f))) {
                    acts.push(Act::Slice(p, None));
                }
            }
            if r.drag_started() {
                acts.push(Act::Drag(vec![f.dir.clone()]));
            }
            let rows = unfold(ui, id, open);
            let (secs, curve) = theme::cur().open;
            motion::reveal(ui, id, open, secs, curve, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let mut idle = Nav::idle();
                self.folder_files(ui, "fresh-file", f, IN_FOLDER, first, &rows, 0, if open { nav } else { &mut idle }, acts);
            });
        });
    }

    /// Файлы одной папки: сначала несколько, остальные — по кнопке. `rows` — как появляются, `from` — сколько строк уже выше.
    /// Возвращает, сколько строк показано
    #[allow(clippy::too_many_arguments)]
    fn folder_files(&self, ui: &mut egui::Ui, id: &str, f: &Folder, few: usize, always: bool, rows: &Cascade, from: usize, nav: &mut Nav, acts: &mut Vec<Act>) -> usize {
        let n = self.home.more.get(&f.dir).copied().unwrap_or(few);
        // одна лишняя строка занимает столько же места, сколько кнопка «ещё 1»
        let n = if f.parts.len() == n + 1 { n + 1 } else { n };
        let sib: Vec<PathBuf> = f.parts.iter().map(|p| p.main().path.clone()).collect();
        for (i, p) in f.parts.iter().take(n).enumerate() {
            motion::enter(ui, rows, from + i, |ui| self.part_row(ui, id, p, "", always, 8.0, &sib, nav, acts));
        }
        if f.parts.len() > n {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                if theme::text_button(ui, ic::DOWN, &format!("Ещё {}", f.parts.len() - n)).clicked() {
                    acts.push(Act::More(Some(f.dir.clone()), n + 20));
                }
            });
        }
        f.parts.len().min(n)
    }

    /// Строка файла: кнопки, меню, клавиши и перетаскивание одинаковы во всех списках.
    /// `paths` — форматы одной детали, лучший первым; `open` — что сделать по щелчку; `extra` — ещё одна кнопка
    /// справа (значок, подсказка, действие); `always` — главная кнопка видна и без наведения: модель — в слайсер, исходник — в редактор.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn file_line(
        &self,
        ui: &mut egui::Ui,
        id: &str,
        mut row: theme::Row,
        paths: &[PathBuf],
        open: Act,
        extra: Option<(&str, &str, Act)>,
        always: bool,
        nav: &mut Nav,
        acts: &mut Vec<Act>,
    ) {
        let main = &paths[0];
        let print = if self.slicers.is_empty() { None } else { slicer::best(paths.iter().map(|p| p.as_path())) };
        // найденная строка исходника и так открывается в редакторе по щелчку
        let edit = self.editor.as_ref().filter(|_| print.is_none() && row.kind == CODE && !matches!(open, Act::EditorAt(..)));
        // в узкой панели важнее название файла: от кнопки остаётся значок
        let label = if ui.available_width() < 330.0 { "" } else { edit.map_or("В слайсер", |e| e.name.as_str()) };
        let main_w = if label.is_empty() { theme::BTN_H } else { theme::button_width(ui, label) + 20.0 };
        let has_main = print.is_some() || edit.is_some();
        row.selected = nav.item();
        row.actions = 58.0 + if has_main { main_w + 2.0 } else { 0.0 } + if extra.is_some() { 30.0 } else { 0.0 };
        row.idle = if always && has_main { main_w } else { 0.0 };
        let (r, spot) = theme::row(ui, (id, main), &row);
        if let Some(s) = spot {
            theme::row_actions(ui, &s, |ui| {
                // главная кнопка — у самого края, остальные появляются слева от неё: под курсором она не сдвигается
                if let Some(file) = &print {
                    let name = self.slicers[0].name.as_str();
                    let hint = if crate::kompas::is_model(file) {
                        format!("В слайсер: КОМПАС сохранит STL, и он откроется в {name} (Shift+Enter)")
                    } else {
                        format!("В слайсер: открыть в {name} (Shift+Enter)")
                    };
                    if theme::icon_text(ui, ic::PRINTER, label).on_hover_text(hint).clicked() {
                        acts.push(Act::Slice(paths.to_vec(), None));
                    }
                }
                if edit.is_some_and(|e| theme::icon_text(ui, ic::CODE, label).on_hover_text(format!("Открыть в {} вместе с проектом (Shift+Enter)", e.name)).clicked()) {
                    acts.push(Act::EditorAt(main.clone(), 0));
                }
                if s.full {
                    if let Some((icon, hint, act)) = extra {
                        if theme::icon_button(ui, icon).on_hover_text(hint).clicked() {
                            acts.push(act);
                        }
                    }
                    theme::row_menu(ui, &r, |ui| self.file_menu(ui, paths, acts));
                    if theme::icon_button(ui, ic::FOLDER_OPEN).on_hover_text("Показать в папке").clicked() {
                        acts.push(Act::Reveal(main.clone()));
                    }
                }
            });
        }
        r.context_menu(|ui| self.file_menu(ui, paths, acts));
        let k = nav.keys(row.selected, r.rect);
        if r.clicked() || k.enter {
            acts.push(open);
        } else if k.ctrl_enter {
            acts.push(Act::Open(main.clone()));
        } else if k.shift_enter && (print.is_some() || (!self.slicers.is_empty() && paths.iter().any(|p| crate::kompas::is_source(p)))) {
            // у модели Fusion или SolidWorks кнопки нет, но если рядом есть её STL — откроется он
            acts.push(Act::Slice(paths.to_vec(), None));
        } else if k.shift_enter && edit.is_some() {
            acts.push(Act::EditorAt(main.clone(), 0));
        }
        if r.drag_started() {
            acts.push(Act::Drag(vec![main.clone()]));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn part_row(&self, ui: &mut egui::Ui, id: &str, p: &Part, sub: &str, always: bool, indent: f32, sib: &[PathBuf], nav: &mut Nav, acts: &mut Vec<Act>) {
        let now = SystemTime::now();
        let thumb = p.files.iter().find_map(|f| self.thumbs.borrow_mut().get(&f.path, f.at));
        let row = theme::Row {
            kind: p.main().kind,
            thumb: thumb.as_ref(),
            title: &p.stem,
            marks: self.marks(&p.stem),
            sub,
            path: true,
            badges: &p.exts(),
            right: &p.at.map(|t| fresh::ago(t, now)).unwrap_or_default(),
            hot: p.at.is_some_and(|t| now.duration_since(t).is_ok_and(|d| d < HOT)),
            height: if sub.is_empty() { 40.0 } else { 46.0 },
            indent,
            ..Default::default()
        };
        let path = p.main().path.clone();
        // страницу сайта смотрят в браузере
        let page = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
        let open = if page { Act::Open(path) } else { Act::Preview(path, sib.to_vec()) };
        self.file_line(ui, id, row, &p.paths(), open, None, always, nav, acts);
    }

    #[allow(clippy::too_many_arguments)]
    fn recent_row(&self, ui: &mut egui::Ui, path: &Path, kind: &str, at: i64, sib: &[PathBuf], nav: &mut Nav, acts: &mut Vec<Act>) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let place = self.place(path.parent().unwrap_or(path));
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(at.max(0) as u64);
        let thumb = self.thumbs.borrow_mut().get(path, None);
        let row = theme::Row {
            kind,
            thumb: thumb.as_ref(),
            title: &name,
            sub: &place,
            path: true,
            right: &fresh::ago(at, SystemTime::now()),
            height: 46.0,
            ..Default::default()
        };
        self.file_line(ui, "recent", row, &[path.to_path_buf()], Act::Preview(path.to_path_buf(), sib.to_vec()), None, false, nav, acts);
    }

    fn hit_row(&self, ui: &mut egui::Ui, h: &Hit, nav: &mut Nav, acts: &mut Vec<Act>) {
        let Some(d) = self.index.docs.get(h.doc) else { return };
        let name = d.path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let kind = doc_kind(d);
        let place = match (d.page, h.line) {
            (Some(pg), _) => format!("{} · стр. {}", d.project, pg + 1),
            (None, Some(l)) if kind == CODE && !h.snippet.is_empty() => format!("{} · строка {l}", d.project),
            _ => d.project.clone(),
        };
        let sub = if h.snippet.is_empty() { place } else { format!("{place} · {}", h.snippet) };
        let from = sub.len() - h.snippet.len();
        let sub_marks = self.marks(&h.snippet).into_iter().map(|m| from + m.start..from + m.end).collect();
        let open = match (d.page, h.line) {
            (Some(pg), _) => Act::PreviewPage(d.path.clone(), pg),
            (None, Some(l)) if kind == CODE && self.editor.is_some() => Act::EditorAt(d.path.clone(), l),
            _ => Act::Preview(d.path.clone(), Vec::new()),
        };
        let row = theme::Row { kind, title: &name, marks: self.marks(&name), sub: &sub, sub_marks, height: 46.0, ..Default::default() };
        // у PDF каждая страница — свой результат
        self.file_line(ui, &format!("hit{:?}", d.page), row, &[d.path.clone()], open, None, false, nav, acts);
    }

    fn marks(&self, text: &str) -> Vec<std::ops::Range<usize>> {
        self.view.query.as_ref().map(|q| q.highlights(text)).unwrap_or_default()
    }

    // ---- проекты

    fn projects_section(&self, ui: &mut egui::Ui, fill: &mut Fill, nav: &mut Nav, acts: &mut Vec<Act>, searching: bool) {
        let v = &self.view;
        if v.projects.is_empty() {
            if !searching && self.projects.is_empty() {
                self.welcome(ui, acts);
            } else if !searching {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    theme::note(ui, "Под фильтр не подходит ни один проект");
                    if self.filtered() && theme::ghost_button(ui, "Снять фильтры").clicked() {
                        acts.push(Act::DropFilters);
                    }
                });
            }
            return;
        }
        let rows = self.cfg.view == "rows";
        title(ui, &format!("Проекты · {}", v.projects.len()), |ui| {
            if searching {
                return;
            }
            let cur = SORTS.iter().find(|s| s.0 == self.cfg.sort).unwrap_or(&SORTS[0]).1;
            let r = theme::text_button(ui, ic::SORT, cur).on_hover_text("Порядок проектов");
            egui::Popup::menu(&r).show(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (id, name) in SORTS {
                    if theme::menu_item(ui, if self.cfg.sort == id { ic::CHECK } else { "" }, name).clicked() {
                        acts.push(Act::Sort(id));
                    }
                }
            });
            let (icon, hint, to) = if rows { (ic::CARDS, "Показать карточками, с кнопками", "cards") } else { (ic::LIST, "Показать короткими строками — больше проектов на экране", "rows") };
            if theme::icon_button(ui, icon).on_hover_text(hint).clicked() {
                acts.push(Act::View(to));
            }
        });
        // найденное — строками: там важнее увидеть больше
        let small = rows || searching;
        let mut last: Option<&str> = None;
        for &i in &v.projects {
            let Some(p) = self.projects.get(i) else { continue };
            let pinned = self.cfg.pinned.contains(&p.path);
            if !searching && self.cfg.sort == "folders" && !pinned && last != Some(p.group.as_str()) {
                ui.add_space(8.0);
                theme::section(ui, if p.group.is_empty() { "Без группы" } else { &p.group });
                last = Some(&p.group);
            }
            let id = egui::Id::unique(("project-card", small, &p.path));
            let selected = nav.item();
            // за краем экрана карточку не рисуем: место под неё известно с прошлого раза
            if let Some(h) = theme::card_height(ui, id).filter(|_| !selected && self.home.open.as_ref() != Some(&p.path)) {
                let place = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(10.0, h));
                if !ui.clip_rect().expand(60.0).y_range().intersects(place.y_range()) {
                    ui.allocate_space(egui::vec2(ui.available_width(), h));
                    continue;
                }
            }
            fill.next(ui, |ui| self.project_card(ui, id, i, pinned, small, selected, nav, acts));
        }
    }

    /// Карточка проекта: название, кнопки и файлы. `small` — короткая строка: кнопки видны, когда её раскрыли
    #[allow(clippy::too_many_arguments)]
    fn project_card(&self, ui: &mut egui::Ui, id: egui::Id, i: usize, pinned: bool, small: bool, selected: bool, nav: &mut Nav, acts: &mut Vec<Act>) {
        let p = &self.projects[i];
        let open = self.home.open.as_ref() == Some(&p.path);
        if open && self.home.to_open {
            ui.scroll_to_rect(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(10.0, 300.0)), Some(egui::Align::TOP));
        }
        let rows = unfold(ui, id, open);
        let (secs, curve) = theme::cur().open;
        theme::card(ui, id, if small { 2 } else { 4 }, selected, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            self.project_head(ui, id, i, pinned, small, selected, nav, acts);
            let mut idle = Nav::idle();
            let nav = if open { nav } else { &mut idle };
            if small {
                motion::reveal(ui, id, open, secs, curve, |ui| {
                    self.project_buttons(ui, i, open, acts);
                    self.project_files(ui, p, &rows, nav, acts);
                });
                return;
            }
            self.project_buttons(ui, i, open, acts);
            if p.count() > 0 {
                egui::Frame::new().inner_margin(egui::Margin { left: 2, right: 8, top: 2, bottom: 2 }).show(ui, |ui| {
                    if theme::disclosure(ui, id, open, &format!("Файлы · {}", p.count())).clicked() {
                        acts.push(Act::Expand((!open).then(|| p.path.clone())));
                    }
                });
                motion::reveal(ui, id, open, secs, curve, |ui| self.project_files(ui, p, &rows, nav, acts));
            } else {
                ui.add_space(6.0);
            }
        });
    }

    /// Верх карточки: значок или картинка последней детали, название, место, время, звёздочка
    #[allow(clippy::too_many_arguments)]
    fn project_head(&self, ui: &mut egui::Ui, id: egui::Id, i: usize, pinned: bool, small: bool, selected: bool, nav: &mut Nav, acts: &mut Vec<Act>) {
        let p = &self.projects[i];
        let open = self.home.open.as_ref() == Some(&p.path);
        let now = SystemTime::now();
        let name = p.title();
        let mut sub = Vec::new();
        if p.holds_projects {
            sub.push("папка с проектами".to_string());
        }
        // где лежит; последняя папка пути — обычно и есть название
        let place = match p.rel.rsplit_once(" / ") {
            Some((dir, last)) if last == p.name => dir,
            None if p.rel == p.name => "",
            _ => &p.rel,
        };
        if !place.is_empty() {
            sub.push(place.to_string());
        }
        if small && p.count() > 0 {
            sub.push(plural(p.count(), "файл", "файла", "файлов"));
        }
        for x in [&p.meta.client, &p.meta.mcu] {
            if !x.is_empty() {
                sub.push(x.clone());
            }
        }
        if !p.meta.deadline.is_empty() {
            sub.push(format!("срок {}", p.meta.deadline));
        }
        let about: Vec<&str> = p.kinds.iter().copied().filter(|k| *k != "git").collect();
        let main = about.first().copied().unwrap_or(if p.has_meta { "Папка" } else { "git" });
        if sub.is_empty() {
            // что ещё есть в проекте, кроме главного: оно уже на метке (в списке строк меток нет)
            sub.extend(match about.len() {
                0 if p.has_meta => Some("пока пусто".to_string()),
                n if n > usize::from(!small) => Some(about[usize::from(!small)..].iter().map(|k| kind_label(k)).collect::<Vec<_>>().join(", ")),
                _ => None,
            });
        }
        // у проектов с моделями вместо значка — картинка последней детали
        let thumb = (main == "3D")
            .then(|| p.files.iter().filter(|f| f.kind == "3D" && !f.old).max_by_key(|f| f.at))
            .flatten()
            .and_then(|f| self.thumbs.borrow_mut().get(&f.path, f.at));
        let badges: Vec<(String, bool)> = (!small && main != "Папка").then(|| (kind_label(main).to_string(), false)).into_iter().collect();
        let editor = self.editor.as_ref().filter(|_| small && is_code(p));
        let mark = p.meta.status == Status::Active || p.meta.status == Status::Waiting;
        let (r, spot) = theme::row(ui, ("project", &p.path), &theme::Row {
            kind: main,
            thumb: thumb.as_ref(),
            title: &name,
            marks: self.marks(&name),
            strong: true,
            sub: &sub.join("  ·  "),
            badges: &badges,
            right: &p.modified.map(|t| fresh::ago(t, now)).unwrap_or_default(),
            selected,
            actions: if !small { 58.0 } else { 88.0 + if editor.is_some() { 30.0 } else { 0.0 } },
            idle: if pinned || !small { 28.0 } else { 0.0 },
            dot: (small && mark).then(|| theme::status_color(p.meta.status)),
            height: 48.0,
            head: true,
            ..Default::default()
        });
        if let Some(s) = spot {
            theme::row_actions(ui, &s, |ui| {
                if theme::star(ui, id, pinned).on_hover_text(if pinned { "Открепить" } else { "Закрепить наверху списка" }).clicked() {
                    acts.push(Act::TogglePin(p.path.clone()));
                }
                if s.full {
                    theme::row_menu(ui, &r, |ui| self.project_menu(ui, i, acts));
                }
                // у карточки эти кнопки и так видны внизу
                if s.full && small {
                    if editor.is_some_and(|e| theme::icon_button(ui, ic::CODE).on_hover_text(format!("Открыть в {} · Alt+2", e.name)).clicked()) {
                        acts.push(Act::Editor(p.path.clone()));
                    }
                    if theme::icon_button(ui, ic::FOLDER_OPEN).on_hover_text("Открыть папку в Проводнике · Alt+1").clicked() {
                        acts.push(Act::Open(p.path.clone()));
                    }
                }
            });
        }
        r.context_menu(|ui| self.project_menu(ui, i, acts));
        let k = nav.keys(selected, r.rect);
        match k.alt {
            _ if k.enter || k.ctrl_enter => acts.push(Act::Open(p.path.clone())),
            Some(1) => acts.push(Act::Open(p.path.clone())),
            Some(2) => acts.push(Act::Editor(p.path.clone())),
            Some(3) => acts.push(Act::Terminal(p.path.clone())),
            Some(4) => acts.extend(p.kicad_pro.clone().map(Act::Open)),
            _ => {}
        }
        if r.clicked() || k.expand {
            acts.push(Act::Expand((!open).then(|| p.path.clone())));
        }
        if r.drag_started() {
            acts.push(Act::Drag(vec![p.path.clone()]));
        }
    }

    /// Кнопки проекта: только те, что ему подходят, — остальное в меню «⋯»
    fn project_buttons(&self, ui: &mut egui::Ui, i: usize, open: bool, acts: &mut Vec<Act>) {
        let p = &self.projects[i];
        egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 2, bottom: 2 }).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                if !p.holds_projects {
                    let st = p.meta.status;
                    let r = theme::status_button(ui, st.label(), theme::status_color(st)).on_hover_text("Статус проекта");
                    egui::Popup::menu(&r).show(|ui| status_items(ui, i, st, acts));
                }
                if theme::ghost_button(ui, "Папка").on_hover_text("Открыть в Проводнике · Alt+1").clicked() {
                    acts.push(Act::Open(p.path.clone()));
                }
                if is_code(p) {
                    if self.editor.as_ref().is_some_and(|e| theme::ghost_button(ui, &e.name).on_hover_text("Alt+2").clicked()) {
                        acts.push(Act::Editor(p.path.clone()));
                    }
                    if theme::ghost_button(ui, "Терминал").on_hover_text("Alt+3").clicked() {
                        acts.push(Act::Terminal(p.path.clone()));
                    }
                }
                if let Some(k) = &p.kicad_pro {
                    if theme::ghost_button(ui, "KiCad").on_hover_text("Alt+4").clicked() {
                        acts.push(Act::Open(k.clone()));
                    }
                }
                if let Some(b) = board(p) {
                    if theme::ghost_button(ui, "Плата · BOM").on_hover_text("Просмотр платы и список компонентов").clicked() {
                        acts.push(Act::Preview(b.clone(), p.files.iter().filter(|x| is_board(x)).map(|x| x.path.clone()).collect()));
                    }
                    if theme::ghost_button(ui, "Для завода").on_hover_text("Gerber ZIP + BOM + CPL для JLCPCB/PCBWay в releases/").clicked() {
                        acts.push(Act::Convert(crate::convert::Conv::Production, vec![b]));
                    }
                }
                if let Some(r) = &p.readme {
                    if theme::ghost_button(ui, "README").clicked() {
                        acts.push(Act::Preview(r.clone(), Vec::new()));
                    }
                }
                if let Some((dir, st)) = self.github.status_for(&p.path) {
                    let changed = !st.changes.is_empty() || st.ahead > 0;
                    if (changed || open) && theme::icon_text(ui, ic::GLOBE, &st.summary()).on_hover_text("Сохранить версию и отправить на GitHub").clicked() {
                        acts.push(Act::GitSave(dir.clone()));
                    }
                }
                if open {
                    let r = theme::icon_text(ui, ic::ADD, "Файл").on_hover_text("Новая таблица, документ или заметка в проекте");
                    egui::Popup::menu(&r).show(|ui| new_file_items(ui, &p.path, acts));
                }
            });
        });
    }

    /// Файлы раскрытого проекта по папкам
    fn project_files(&self, ui: &mut egui::Ui, p: &Project, rows: &Cascade, nav: &mut Nav, acts: &mut Vec<Act>) {
        let Some(inside) = self.view.inside.get(&p.path) else { return };
        ui.spacing_mut().item_spacing.y = 2.0;
        let n = self.home.more.get(&p.path).copied().unwrap_or(5);
        let mut above = 0;
        for f in inside.iter().take(n) {
            motion::enter(ui, rows, above, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    let text = |s: &str| egui::RichText::new(s).font(theme::semi(12.0)).color(theme::cur().section);
                    ui.scope(|ui| {
                        ui.set_max_width(ui.available_width() - theme::BTN_H - 16.0);
                        let name = if f.sub.is_empty() { "В самой папке" } else { &f.sub };
                        let fits = |s: &str| ui.painter().layout_no_wrap(s.into(), theme::semi(12.0), theme::text()).size().x <= ui.available_width();
                        let name = theme::short_path(name, false, &format!("  ·  {}", f.parts.len()), fits);
                        ui.add(egui::Label::new(text(&name)).truncate());
                    });
                    if !f.sub.is_empty() && theme::icon_button(ui, ic::FOLDER_OPEN).on_hover_text("Открыть эту папку").clicked() {
                        acts.push(Act::Open(f.dir.clone()));
                    }
                })
            });
            above += 1 + self.folder_files(ui, "file", f, 5, false, rows, above + 1, nav, acts);
        }
        if inside.len() > n && more(ui, &format!("Ещё {}", plural(inside.len() - n, "папка", "папки", "папок"))) {
            acts.push(Act::More(Some(p.path.clone()), n + 20));
        } else if p.sources > p.code.len() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                theme::hint(ui, &format!("Здесь последние {} исходников из {}, остальные найдёт поиск", p.code.len(), p.sources));
            });
        }
        ui.add_space(4.0);
    }

    // ------------------------------------------------------------ меню

    /// Меню файла: одна деталь может быть в нескольких форматах
    pub(super) fn file_menu(&self, ui: &mut egui::Ui, files: &[PathBuf], acts: &mut Vec<Act>) {
        let Some(first) = files.first() else { return };
        ui.spacing_mut().item_spacing.y = 2.0;
        let ext = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
        if files.iter().any(|p| slicer::printable(p)) {
            for (i, s) in self.slicers.iter().enumerate() {
                if theme::menu_item(ui, ic::PRINTER, &format!("Открыть в {}", s.name)).clicked() {
                    acts.push(Act::Slice(files.to_vec(), Some(i)));
                }
            }
            if !self.slicers.is_empty() {
                ui.separator();
            }
        }
        for p in files {
            let text = if files.len() > 1 { format!("Открыть {}", ext(p)) } else { "Открыть в программе".into() };
            if theme::menu_item(ui, ic::OPEN, &text).clicked() {
                acts.push(Act::Open(p.clone()));
            }
        }
        if theme::menu_item(ui, ic::FOLDER_OPEN, "Показать в папке").clicked() {
            acts.push(Act::Reveal(first.clone()));
        }
        ui.separator();
        if theme::menu_item(ui, ic::COPY, if files.len() > 1 { "Копировать файлы" } else { "Копировать файл" }).on_hover_text("Вставь Ctrl+V в Telegram, письмо или Проводник").clicked() {
            acts.push(Act::CopyFiles(files.to_vec()));
        }
        if theme::menu_item(ui, ic::LINK, "Скопировать путь").clicked() {
            acts.push(Act::CopyPath(first.clone()));
        }
        if !files.iter().all(|f| self.shelf.items.contains(f)) && theme::menu_item(ui, ic::PACKAGE, "Положить на полку").clicked() {
            acts.push(Act::Shelf(files.to_vec()));
        }
        let mut sep = false;
        for p in files {
            for c in crate::convert::options_for(p) {
                if !std::mem::replace(&mut sep, true) {
                    ui.separator();
                }
                if theme::menu_item(ui, ic::REFRESH, &c.label()).clicked() {
                    acts.push(Act::Convert(c, vec![p.clone()]));
                }
            }
            if crate::kompas::is_model(p) && slicer::kompas_ready() {
                if !std::mem::replace(&mut sep, true) {
                    ui.separator();
                }
                for f in [Format::Stl, Format::Step] {
                    let r = theme::menu_item(ui, ic::SAVE, &format!("Сохранить в {}", f.ext().to_uppercase()));
                    if r.on_hover_text("Через КОМПАС, в папку export проекта. Прежний файл уйдёт в копии").clicked() {
                        acts.push(Act::Export(vec![p.clone()], f));
                    }
                }
            }
        }
    }

    fn folder_menu(&self, ui: &mut egui::Ui, f: &Folder, acts: &mut Vec<Act>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        if theme::menu_item(ui, ic::FOLDER_OPEN, "Открыть папку").clicked() {
            acts.push(Act::Open(f.dir.clone()));
        }
        let print = f.parts.iter().filter(|p| p.files.iter().any(|f| slicer::printable(&f.path))).count();
        if print > 1 && !self.slicers.is_empty() && theme::menu_item(ui, ic::PRINTER, &format!("Всё в слайсер — {}", plural(print, "деталь", "детали", "деталей"))).clicked() {
            acts.push(Act::Slice(f.parts.iter().flat_map(|p| p.paths()).filter(|p| slicer::printable(p)).collect(), None));
        }
        if self.projects.iter().any(|p| p.path == f.project_dir) && theme::menu_item(ui, ic::PACKAGE, "Показать проект").clicked() {
            acts.push(Act::Goto(f.project_dir.clone()));
        }
        if theme::menu_item(ui, ic::LINK, "Скопировать путь").clicked() {
            acts.push(Act::CopyPath(f.dir.clone()));
        }
    }

    fn project_menu(&self, ui: &mut egui::Ui, i: usize, acts: &mut Vec<Act>) {
        let p = &self.projects[i];
        ui.spacing_mut().item_spacing.y = 2.0;
        if theme::menu_item(ui, ic::FOLDER_OPEN, "Открыть папку").clicked() {
            acts.push(Act::Open(p.path.clone()));
        }
        if self.editor.as_ref().is_some_and(|e| theme::menu_item(ui, ic::CODE, &format!("Открыть в {}", e.name)).clicked()) {
            acts.push(Act::Editor(p.path.clone()));
        }
        if theme::menu_item(ui, ic::TERMINAL, "Терминал здесь").clicked() {
            acts.push(Act::Terminal(p.path.clone()));
        }
        if theme::menu_item(ui, ic::LINK, "Скопировать путь").clicked() {
            acts.push(Act::CopyPath(p.path.clone()));
        }
        let on_github = self.github.status_for(&p.path).is_some_and(|(_, s)| s.remote.is_some());
        if !p.holds_projects && !on_github && theme::menu_item(ui, ic::GLOBE, "Загрузить на GitHub…").clicked() {
            acts.push(Act::GitAdd(p.path.clone()));
        }
        ui.separator();
        if !p.holds_projects {
            status_items(ui, i, p.meta.status, acts);
            ui.separator();
        }
        new_file_items(ui, &p.path, acts);
    }
}

/// Как тип называется на экране
fn kind_label(kind: &str) -> &str {
    match kind {
        "Docs" => "Документы",
        "DWG" => "Чертежи",
        k => k,
    }
}

/// Есть что открыть в редакторе кода и терминале
fn is_code(p: &Project) -> bool {
    p.kinds.iter().any(|k| matches!(*k, "git" | "Прошивка") || code::is(k))
}

/// Строки списка на общей карточке
pub(super) fn group(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    theme::card_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 2.0;
        add(ui);
    });
}

/// Плата проекта: черновики `_autosave-…` не в счёт, при нескольких — та, что названа как проект KiCad
fn board(p: &Project) -> Option<PathBuf> {
    let main = p.kicad_pro.as_ref().and_then(|k| k.file_stem());
    let mut all: Vec<&Arc<FileEntry>> = p.files.iter().filter(|f| is_board(f)).collect();
    all.sort_by_key(|f| (f.old, f.path.file_stem() != main));
    all.first().map(|f| f.path.clone())
}

fn is_board(f: &FileEntry) -> bool {
    f.name().ends_with(".kicad_pcb") && !f.name().starts_with("_autosave")
}

fn status_items(ui: &mut egui::Ui, i: usize, cur: Status, acts: &mut Vec<Act>) {
    ui.spacing_mut().item_spacing.y = 2.0;
    for s in Status::ALL {
        if theme::menu_item(ui, if s == cur { ic::CHECK } else { "" }, s.label()).clicked() && s != cur {
            acts.push(Act::Status(i, s));
        }
    }
}

fn new_file_items(ui: &mut egui::Ui, dir: &Path, acts: &mut Vec<Act>) {
    ui.spacing_mut().item_spacing.y = 2.0;
    for k in crate::editors::NewKind::ALL {
        if theme::menu_item(ui, ic::ADD, k.label()).clicked() {
            acts.push(Act::NewFile(dir.to_path_buf(), k));
        }
    }
}

/// Заголовок раздела; справа — что попросят
pub(super) fn title(ui: &mut egui::Ui, text: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.set_min_height(theme::BTN_H);
        theme::section(ui, text);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
}

fn more(ui: &mut egui::Ui, text: &str) -> bool {
    ui.vertical_centered(|ui| theme::text_button(ui, ic::DOWN, text).clicked()).inner
}

#[cfg(test)]
mod tests {
    use super::plural;

    #[test]
    fn russian_counts() {
        let f = |n| plural(n, "файл", "файла", "файлов");
        assert_eq!([1, 2, 5, 11, 12, 21, 22, 111, 101].map(f), ["1 файл", "2 файла", "5 файлов", "11 файлов", "12 файлов", "21 файл", "22 файла", "111 файлов", "101 файл"]);
    }
}
