//! Окно программы: пульт проектов, мастер нового проекта, настройки.

use crate::actions;
use crate::config::{self, Config};
use crate::project::{self, Meta, NewProject, Project, Status};
use crate::templates::{self, Template};
use crate::theme;
use crate::recent::Recent;
use crate::work::{Work, Works};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

mod home;
mod settings_ui;
mod shelf_ui;
use home::Keys;
use settings_ui::SetTab;

#[derive(PartialEq, Clone, Copy)]
enum StatusFilter {
    Current, // всё, кроме архива
    All,
    Only(Status),
}

const TAB_W: f32 = 16.0;
const TAB_H: f32 = 84.0;
/// Панель «плавает»: отступ от краёв экрана, в нём же помещается тень
const INSET: f32 = 10.0;
const ANIM_SECS: f32 = 0.25;

#[derive(PartialEq, Clone, Copy)]
enum Drawer {
    Closed,
    Opening,
    Open,
    Closing,
}

struct DrawerGeo {
    area: egui::Rect,
    panel_w: f32,
    tab_top: f32,
    x_open: f32,
    x_closed: f32,
}

/// Вкладки панели
#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Projects,
    Shelf,
    Clip,
}

/// Действия из списка — выполняются после отрисовки (чтобы не держать заимствование)
#[derive(Clone)]
enum Act {
    Open(PathBuf),
    Editor(PathBuf),
    Terminal(PathBuf),
    Reveal(PathBuf),
    TogglePin(PathBuf),
    /// Быстрый просмотр (PDF/STL/картинка); второй аргумент — соседние файлы для ←/→
    Preview(PathBuf, Vec<PathBuf>),
    /// PDF сразу на странице (из поиска по содержимому)
    PreviewPage(PathBuf, usize),
    /// Файл в редакторе на строке
    EditorAt(PathBuf, usize),
    /// Конвертировать файл(ы)
    Convert(crate::convert::Conv, Vec<PathBuf>),
    /// модели КОМПАСа → STL или STEP
    Export(Vec<PathBuf>, crate::kompas::Format),
    Status(usize, Status),
    /// Отправить модели в слайсер; номер — не в основной, а в другой из найденных
    Slice(Vec<PathBuf>, Option<usize>),
    /// Файлы в буфер обмена — вставить в Telegram, письмо, Проводник
    CopyFiles(Vec<PathBuf>),
    CopyPath(PathBuf),
    Shelf(Vec<PathBuf>),
    Unshelf(PathBuf),
    ShelfClear,
    /// Разложить полку по папкам проекта; true — копией
    ShelfTo(PathBuf, bool),
    CopyText(String),
    AddSnippet(String, String),
    DelSnippet(usize),
    /// Потащили мышкой в другую программу
    Drag(Vec<PathBuf>),
    NewProject,
    /// Новый файл (таблица, документ, заметка) в папке проекта
    NewFile(PathBuf, crate::editors::NewKind),
    /// «Сохранить версию» на GitHub
    GitSave(PathBuf),
    /// Первая загрузка проекта на GitHub
    GitAdd(PathBuf),
    /// Выбрать папку проектов
    PickRoot,
    // ---- вид главного экрана
    ShowRecent(bool),
    MoreFresh(usize),
    /// Раскрыть или свернуть папку в «Свежем»
    Fold(PathBuf, bool),
    /// Показать больше строк в папке (None — в результатах поиска)
    More(Option<PathBuf>, usize),
    /// Раскрыть проект в списке (None — свернуть)
    Expand(Option<PathBuf>),
    /// Перейти к проекту
    Goto(PathBuf),
    Sort(&'static str),
    /// Проекты карточками или строками
    View(&'static str),
    DropFilters,
}

/// Что сделать после вопроса «сохранить правки?»
#[derive(Clone)]
enum Leave {
    Close,
    Step(i32),
    Act(Box<Act>),
    Quit,
    Update,
}

struct Toast {
    text: String,
    error: bool,
    at: Instant,
}

/// Готовые файлы и, если получилось не всё, — что не вышло
pub type JobResult = Result<(Vec<PathBuf>, Option<String>), String>;
type JobRx = Receiver<JobResult>;

/// Что сделать с результатом фоновой работы
enum Then {
    Shelf,
    /// открыть в слайсере вместе с этими уже готовыми файлами
    Slice(crate::slicer::Slicer, Vec<PathBuf>),
}

struct Job {
    label: String,
    /// с чего начать сообщение, если не вышло
    fail: String,
    rx: JobRx,
    then: Then,
    /// какие файлы сейчас сохраняет КОМПАС
    outs: Vec<PathBuf>,
}

struct Scan {
    projects: Vec<Project>,
    groups: Vec<String>,
    /// «Загрузки» и рабочий стол
    places: Vec<Project>,
}

pub struct VerstakApp {
    cfg: Config,
    templates: Vec<Template>,
    template_errors: Vec<String>,

    projects: Vec<Project>,
    groups: Vec<String>,
    places: Vec<Project>,
    scan_rx: Option<Receiver<Scan>>,
    /// номер сканирования: по нему видно, что список устарел
    scan_gen: u64,
    /// слежение за папками: приходят изменившиеся файлы
    /// за чем следим: папка и её изменения
    watch: Vec<(PathBuf, Receiver<crate::watch::Change>)>,
    /// что перенесли, пока Верстак работает: даты у таких файлов старые, а появились они сейчас
    moves: HashMap<PathBuf, SystemTime>,
    /// какие типы файлов вообще есть (по номерам `CATEGORIES`) — остальные фильтры не показываем
    have: Vec<bool>,
    /// когда на диске что-то изменилось после последнего сканирования
    changed: Option<Instant>,
    /// появилось новое, а панель ещё не открывали — точка на язычке
    news: bool,
    /// когда панель спрятали
    closed_at: Option<Instant>,
    slicers: Vec<crate::slicer::Slicer>,
    slicers_rx: Option<Receiver<Vec<crate::slicer::Slicer>>>,
    /// редактор кода, если он нужен и есть на компьютере
    editor: Option<actions::Editor>,
    /// все найденные редакторы — для списка в настройках
    editors: Vec<actions::Editor>,

    search: String,
    group_filter: Option<String>,
    status_filter: StatusFilter,

    new_open: bool,
    /// ждёт ответа «сохранить правки?»
    leave: Option<Leave>,
    /// ждёт ответа «модель новее выгрузки — что печатать?»
    outdated: Option<(crate::slicer::Slicer, crate::slicer::Plan)>,
    /// что и когда отправили в слайсер последним
    sliced: Option<(Vec<PathBuf>, Option<usize>, Instant)>,
    /// окно «Новый файл»: папка проекта, тип, имя
    new_file: Option<(PathBuf, crate::editors::NewKind, String)>,
    /// окно «Переименовать»: новое имя
    rename: Option<String>,
    /// окно «Флешка»: выгрузка и загрузка проектов
    usb: crate::usb_ui::Usb,
    /// окно «GitHub»: версии и загрузка проектов
    github: crate::github_ui::GitHubUi,
    last_scan: Option<Instant>,
    /// сколько длился последний просмотр папки проектов
    scan_cost: Duration,
    np: NewProject,
    tpl_idx: usize,
    /// в списке шаблонов — и те, что для других занятий
    tpl_all: bool,
    /// чем человек занимается: выбрал сам или видно по его проектам
    works: Works,
    has_git: bool,
    focus_name: bool,

    settings_open: bool,
    settings_draft: Config,
    settings_root_text: String,

    toast: Option<Toast>,

    drawer: Drawer,
    recent: Recent,
    /// выбранный с клавиатуры пункт
    sel: usize,
    nav_len: usize,
    keys: Keys,
    scroll_to_sel: bool,
    focus_search: bool,
    hotkey_mgr: Option<GlobalHotKeyManager>,
    hotkey: Option<HotKey>,
    clip_hotkey: Option<HotKey>,
    /// id нажатой глобальной клавиши (0 — нет)
    hotkey_flag: Arc<AtomicU32>,
    tab: Tab,
    shelf: crate::shelf::Shelf,
    snippets: crate::shelf::Snippets,
    clips: Vec<crate::shelf::ClipItem>,
    clipboard: Option<arboard::Clipboard>,
    /// какое содержимое буфера уже просмотрено
    clip_seq: u32,
    last_clip_poll: Instant,
    new_snip_key: String,
    new_snip_text: String,
    #[cfg_attr(not(windows), allow(dead_code))]
    drag_icon: Vec<u8>,
    /// когда закончили тащить файл наружу: его же не ловим обратно на полку
    dragged_at: Option<Instant>,
    /// после перетаскивания egui не видел, что кнопку мыши отпустили, — сообщить ему
    release_mouse: bool,
    quitting: bool,
    viewer: Option<crate::preview::Viewer>,
    ctx: Option<egui::Context>,
    siblings: Vec<PathBuf>,
    pdf: Option<crate::preview::PdfEngine>,
    gl: Option<Arc<eframe::glow::Context>>,
    width_override: Option<u32>,
    /// Идущие конвертации и выгрузки
    jobs: Vec<Job>,
    /// поиск по содержимому
    index: crate::index::Index,
    key_left: bool,
    key_right: bool,
    category: usize,
    home: home::Home,
    view: home::View,
    thumbs: std::cell::RefCell<crate::thumbs::Thumbs>,
    /// фон панели в этом кадре
    backdrop: Option<theme::Backdrop>,
    /// насколько прокручен список: свет на фоне отстаёт от него
    scrolled: f32,
    /// окно активно
    active: bool,
    window: Option<crate::platform::WindowRef>,
    /// почему сейчас нельзя выключать компьютер — это уже сказано Windows
    hold: Option<String>,
    open_on_start: bool,
    anim_start: Instant,
    seen_focus: bool,
    anim_armed: bool,
    /// нужно (пере)выставить геометрию свёрнутого язычка
    geom_dirty: bool,
    /// когда последний раз сверяли, что окно действительно сжалось до язычка
    geom_check: Instant,
    settings_tab: SetTab,
    /// автозапуск на момент открытия настроек (реальный, из реестра)
    settings_autostart_was: bool,
    reload_pending: bool,
    lock_form: Option<settings_ui::LockForm>,
    help: crate::help::Help,
    update: crate::update::Updater,
    mode_applied: bool,
}

/// Маленькая PNG-картинка, которую Windows показывает под курсором при перетаскивании
fn drag_icon_png() -> Vec<u8> {
    let f = &theme::cur().flap;
    let img = image::RgbaImage::from_fn(48, 48, |x, y| {
        let (dx, dy) = (x as f32 - 23.5, y as f32 - 23.5);
        // скруглённый квадрат с диагональным градиентом
        let inside = dx.abs().max(dy.abs()) < 22.0 && (dx.abs() - 12.0).max(0.0).hypot((dy.abs() - 12.0).max(0.0)) < 10.0;
        if !inside {
            return image::Rgba([0, 0, 0, 0]);
        }
        let t = ((x + y) as f32 / 94.0).clamp(0.0, 1.0);
        let c = theme::lerp(f.a, f.b, t);
        image::Rgba([c.r(), c.g(), c.b(), 235])
    });
    let mut buf = std::io::Cursor::new(Vec::new());
    let _ = img.write_to(&mut buf, image::ImageFormat::Png);
    buf.into_inner()
}

/// «рычаг.stl» или «рычаг.stl и ещё 3»
fn names(files: &[PathBuf]) -> String {
    let first = files.first().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if files.len() > 1 { format!("{first} и ещё {}", files.len() - 1) } else { first }
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// Рабочая область экрана в точках egui (без панели задач).
fn work_area(ctx: &egui::Context, screen: &str) -> Option<egui::Rect> {
    // пока система не сообщила масштаб (125 %, 150 %…), не считаем — иначе язычок уедет мимо края
    let ppp = ctx.input(|i| i.viewport().native_pixels_per_point)?;
    if let Some((l, t, r, b)) = crate::platform::work_area_px(screen) {
        return Some(egui::Rect::from_min_max(
            egui::pos2(l as f32 / ppp, t as f32 / ppp),
            egui::pos2(r as f32 / ppp, b as f32 / ppp),
        ));
    }
    let m = ctx.input(|i| i.viewport().monitor_size)?;
    Some(egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(m.x, m.y - 48.0)))
}

/// Поле окна «Новый проект»
fn np_edit<'a>(text: &'a mut String, hint: &str, width: f32) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text).hint_text(hint.to_string()).desired_width(width)
}

impl VerstakApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cfg = Config::load();
        theme::set(&cfg.accent);
        theme::setup_style(&cc.egui_ctx);
        theme::motion::set_calm(!crate::platform::animations());
        use raw_window_handle::HasWindowHandle;
        let window = cc.window_handle().ok().map(|h| crate::platform::WindowRef(h.as_raw()));
        let tdir = config::templates_dir();
        let _ = templates::install_builtin(&tdir);
        let (templates, template_errors) = templates::load_all(&tdir);
        let mut app = Self {
            settings_draft: cfg.clone(),
            settings_root_text: cfg.projects_root.display().to_string(),
            editor: actions::editor(&cfg.editor_cmd),
            editors: Vec::new(),
            cfg,
            templates,
            template_errors,
            projects: Vec::new(),
            groups: Vec::new(),
            places: Vec::new(),
            scan_rx: None,
            scan_gen: 0,
            watch: Vec::new(),
            moves: HashMap::new(),
            have: Vec::new(),
            changed: None,
            news: false,
            closed_at: None,
            slicers: Vec::new(),
            slicers_rx: None,
            search: String::new(),
            group_filter: None,
            status_filter: StatusFilter::Current,
            new_open: false,
            leave: None,
            outdated: None,
            sliced: None,
            new_file: None,
            rename: None,
            usb: Default::default(),
            github: Default::default(),
            last_scan: None,
            scan_cost: Duration::ZERO,
            np: NewProject::default(),
            tpl_idx: 0,
            tpl_all: false,
            works: Works::default(),
            has_git: false,
            focus_name: false,
            settings_open: false,
            toast: None,
            drawer: Drawer::Closed,
            recent: Recent::load(),
            sel: 0,
            nav_len: 0,
            keys: Keys::default(),
            scroll_to_sel: false,
            focus_search: false,
            hotkey_mgr: None,
            hotkey: None,
            clip_hotkey: None,
            hotkey_flag: Arc::new(AtomicU32::new(0)),
            tab: Tab::Projects,
            shelf: crate::shelf::Shelf::load(),
            snippets: crate::shelf::Snippets::load(),
            clips: Vec::new(),
            clipboard: arboard::Clipboard::new().ok(),
            clip_seq: 0,
            last_clip_poll: Instant::now(),
            new_snip_key: String::new(),
            new_snip_text: String::new(),
            drag_icon: drag_icon_png(),
            dragged_at: None,
            release_mouse: false,
            quitting: false,
            viewer: None,
            ctx: Some(cc.egui_ctx.clone()),
            siblings: Vec::new(),
            pdf: Some(crate::preview::PdfEngine::start(&cc.egui_ctx)),
            gl: cc.gl.clone(),
            width_override: None,
            jobs: Vec::new(),
            index: Default::default(),
            key_left: false,
            key_right: false,
            category: 0,
            home: Default::default(),
            view: Default::default(),
            thumbs: std::cell::RefCell::new(crate::thumbs::Thumbs::start(&cc.egui_ctx)),
            backdrop: None,
            scrolled: 0.0,
            active: false,
            window,
            hold: None,
            open_on_start: false,
            anim_start: Instant::now(),
            seen_focus: false,
            anim_armed: true,
            geom_dirty: true,
            geom_check: Instant::now(),
            settings_tab: SetTab::default(),
            settings_autostart_was: false,
            reload_pending: false,
            lock_form: None,
            help: Default::default(),
            update: Default::default(),
            mode_applied: false,
        };
        if app.cfg.welcome_seen {
            app.make_default_root();
        }
        if !app.cfg.welcome_seen {
            // первый запуск: панель выезжает сама и показывает знакомство
            app.help.start_tour();
            app.open_on_start = true;
        } else if !app.cfg.projects_root.exists() {
            app.open_settings(Some(SetTab::Main));
            app.open_on_start = true;
            app.notify(
                format!("Папка проектов не найдена: {}. Выбери её в настройках.", app.cfg.projects_root.display()),
                true,
            );
        }
        // глобальная клавиша: обработчик будит окно, даже когда оно ничего не рисует
        {
            let ctx = cc.egui_ctx.clone();
            let flag = app.hotkey_flag.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
                if e.state == HotKeyState::Pressed {
                    flag.store(e.id, Ordering::SeqCst);
                    ctx.request_repaint();
                }
            }));
        }
        app.hotkey_mgr = GlobalHotKeyManager::new().ok();
        app.register_hotkey();
        // автозапуск всегда указывает на текущий exe (после переустановки путь мог поменяться)
        // (но копия с флешки не перехватывает автозапуск у установленной)
        if app.cfg.autostart && actions::autostart_enabled() != Some(false) && !actions::is_foreign_copy() {
            let _ = actions::set_autostart(true);
        }
        // открылись снова после сбоя или в журнале появилось что-то ещё — скажем об этом один раз
        let seen = config::app_dir().join("crash.seen");
        let crash = crate::safe::mtime(&crate::crash_log_path());
        let missed = crash.is_some_and(|c| crate::safe::mtime(&seen).is_none_or(|s| s < c));
        let old = "В прошлый раз в Верстаке случилась ошибка. Журнал ошибок — в «Настройки → Данные»";
        if let Some(m) = crate::reopen::after_fall().or(missed.then(|| old.to_string())) {
            app.notify(m, true);
            let _ = std::fs::write(&seen, b"");
        }
        app.find_works();
        app.watch_folders();
        app.find_slicers();
        app.rescan();
        app
    }

    /// Чем человек занимается: что выбрал, а если не выбирал — судим по его проектам
    fn find_works(&mut self) {
        self.works = match &self.cfg.work {
            Some(ids) => Works::from_ids(ids),
            None => Works::guess(&self.projects),
        };
        self.snippets.suit(self.works);
    }

    fn set_works(&mut self, works: Works) {
        self.cfg.work = Some(works.ids());
        if let Err(e) = self.cfg.save() {
            self.notify(e, true);
        }
        self.find_works();
    }

    /// Что отметить заранее, пока человек не выбрал сам: по проектам, а если их ещё нет — по программам
    fn likely_works(&self) -> Works {
        if self.cfg.work.is_some() || !self.works.is_empty() {
            return self.works;
        }
        let models = (!self.slicers.is_empty()).then_some(Work::Models);
        let code = self.editor.is_some().then_some(Work::Code);
        [models, code].into_iter().flatten().fold(Works::default(), Works::with)
    }

    /// Следить за папкой проектов и «Загрузками»: новые файлы появляются в списке сами
    fn watch_folders(&mut self) {
        let Some(ctx) = self.ctx.clone() else { return };
        let mut dirs = vec![self.cfg.projects_root.clone()];
        dirs.extend(self.places_dirs().into_iter().map(|d| d.1));
        self.watch = dirs
            .iter()
            .filter_map(|d| {
                let ctx = ctx.clone();
                crate::watch::start(d, move || ctx.request_repaint()).map(|rx| (d.clone(), rx))
            })
            .collect();
    }

    fn places_dirs(&self) -> Vec<(&'static str, PathBuf)> {
        if !self.cfg.fresh_places {
            return Vec::new();
        }
        [("Загрузки", dirs::download_dir()), ("Рабочий стол", dirs::desktop_dir())]
            .into_iter()
            .filter_map(|(n, d)| Some((n, d.filter(|d| d.is_dir() && !d.starts_with(&self.cfg.projects_root))?)))
            .collect()
    }

    /// Найти слайсеры (в фоне); первый в списке — основной
    fn find_slicers(&mut self) {
        let (tx, rx) = mpsc::channel();
        let (ctx, want) = (self.ctx.clone(), self.cfg.slicer.trim().to_string());
        std::thread::spawn(move || {
            let mut all = crate::slicer::detect();
            crate::slicer::prefer(&mut all, &want);
            let _ = tx.send(all);
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
        self.slicers_rx = Some(rx);
    }

    /// Изменения на диске: обновить список, а при спрятанной панели — ещё и поставить точку на язычок
    fn poll_watch(&mut self, ctx: &egui::Context) {
        if let Some(v) = self.slicers_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.slicers = v;
            self.slicers_rx = None;
        }
        let hidden = self.cfg.dock_right && self.drawer == Drawer::Closed;
        for (root, rx) in &self.watch {
            for c in rx.try_iter() {
                self.changed = Some(Instant::now());
                if c.moved {
                    if self.moves.len() > 1000 {
                        self.moves.clear();
                    }
                    self.moves.insert(c.path.clone(), SystemTime::now());
                }
                let rel = c.path.strip_prefix(root).unwrap_or(&c.path);
                self.news |= hidden && crate::watch::notable(rel, *root == self.cfg.projects_root) && c.path.is_file();
            }
        }
        let Some(at) = self.changed else { return };
        // ждём, пока программа допишет файлы; спрятанной панели спешить некуда
        let (quiet, pause) = if hidden { (3000, 20) } else { (500, 2) };
        // папка проектов огромная или сетевая: просмотр долгий — и делаем его реже
        let pause = Duration::from_secs(pause).max((self.scan_cost * 5).min(Duration::from_secs(120)));
        let due = at.elapsed() >= Duration::from_millis(quiet) && self.last_scan.is_none_or(|t| t.elapsed() >= pause);
        if due && self.scan_rx.is_none() {
            self.scan(false);
        } else {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    fn open_viewer(&mut self, path: PathBuf) {
        let Some(ctx) = self.ctx.clone() else { return };
        if self.pdf.is_none() {
            // поток PDF запускаем при первом просмотре; PDFium грузится только в нём
            self.pdf = Some(crate::preview::PdfEngine::start(&ctx));
        }
        if let Some(old) = self.viewer.take() {
            old.close(self.gl.as_ref());
        }
        if let Some(pdf) = &self.pdf {
            self.viewer = crate::preview::Viewer::open(path, pdf, &ctx);
        }
    }

    fn close_viewer(&mut self, ctx: &egui::Context) {
        if let Some(v) = self.viewer.take() {
            v.close(self.gl.as_ref());
        }
        if self.width_override.take().is_some() {
            self.apply_open_geometry(ctx);
        }
        self.focus_search = true;
    }

    fn viewer_dirty(&self) -> bool {
        self.viewer.as_ref().is_some_and(|v| v.dirty())
    }

    /// Уйти из просмотра: если есть несохранённые правки — сначала спросить
    fn request_leave(&mut self, l: Leave) {
        if self.viewer_dirty() {
            self.leave = Some(l);
        } else {
            self.do_leave(l);
        }
    }

    fn do_leave(&mut self, l: Leave) {
        let Some(ctx) = self.ctx.clone() else { return };
        match l {
            Leave::Close => self.close_viewer(&ctx),
            Leave::Step(d) => self.step_viewer(d),
            Leave::Act(a) => {
                if let Some(v) = self.viewer.take() {
                    v.close(self.gl.as_ref());
                }
                self.run_act(*a);
            }
            Leave::Quit => {
                self.quitting = true;
                crate::reopen::quit();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Leave::Update => {
                if let Some((m, e)) = self.update.run() {
                    self.notify(m, e);
                }
            }
        }
    }

    /// Ctrl+S / «Сохранить»
    fn save_viewer(&mut self) -> bool {
        let Some(v) = &mut self.viewer else { return false };
        if !v.dirty() {
            return true;
        }
        let path = v.path.clone();
        match v.save() {
            Ok(p) if p == path => {
                self.notify("Сохранено · прежняя версия — в копиях правок (Настройки → Данные)", false);
                true
            }
            Ok(copy) => {
                let name = copy.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                self.notify(format!("Файл успели изменить в другой программе — твои правки сохранены копией «{name}»"), true);
                self.open_viewer(copy);
                self.rescan();
                true
            }
            Err(e) => {
                self.notify(e, true);
                false
            }
        }
    }

    /// ←/→ — соседний файл
    fn step_viewer(&mut self, dir: i32) {
        let Some(v) = &self.viewer else { return };
        let list: Vec<PathBuf> =
            self.siblings.iter().filter(|p| crate::preview::kind_of(p).is_some()).cloned().collect();
        if list.len() < 2 {
            return;
        }
        let i = list.iter().position(|p| *p == v.path).unwrap_or(0) as i32;
        let n = list.len() as i32;
        let next = list[((i + dir) % n + n) as usize % list.len()].clone();
        self.open_viewer(next);
    }

    /// Переставить открытую панель под текущую ширину (после «Шире»/«Уже»)
    fn apply_open_geometry(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand as Cmd;
        if !self.cfg.dock_right || self.drawer != Drawer::Open {
            return;
        }
        if let Some(g) = self.drawer_geo(ctx) {
            ctx.send_viewport_cmd(Cmd::InnerSize(egui::vec2(g.panel_w, g.area.height())));
            ctx.send_viewport_cmd(Cmd::OuterPosition(egui::pos2(g.x_open, g.area.top())));
        }
    }

    fn viewer_ui(&mut self, ui: &mut egui::Ui) {
        use crate::preview::Kind;
        use theme::ic;
        let ctx = ui.ctx().clone();
        let Some(v) = &self.viewer else { return };
        let path = v.path.clone();
        let kind = v.kind;
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let list: Vec<&PathBuf> = self.siblings.iter().filter(|p| crate::preview::kind_of(p).is_some()).collect();
        let mut close = false;
        let mut step = 0;
        let mut wide = false;
        let mut save = false;
        let mut rename = false;
        let (editable, dirty) = (v.editable(), v.dirty());
        let mut acts: Vec<Act> = Vec::new();
        let mut sub = v.info();
        if let Some(i) = list.iter().position(|p| **p == path).filter(|_| list.len() > 1) {
            sub = format!("{} из {}  ·  {sub}", i + 1, list.len());
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if theme::icon_text(ui, ic::LEFT, "Назад").on_hover_text("К списку (Esc)").clicked() {
                close = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let m = theme::icon_button(ui, ic::MORE);
                egui::Popup::menu(&m).show(|ui| {
                    self.file_menu(ui, std::slice::from_ref(&path), &mut acts);
                    if editable && theme::menu_item(ui, ic::RENAME, "Переименовать").clicked() {
                        rename = true;
                    }
                });
                if self.cfg.dock_right {
                    let on = self.width_override.is_some();
                    let r = theme::icon_button(ui, if on { ic::NARROW } else { ic::WIDE });
                    wide = r.on_hover_text(if on { "Вернуть обычную ширину" } else { "Растянуть панель на пол-экрана" }).clicked();
                }
                if theme::icon_button(ui, ic::FOLDER_OPEN).on_hover_text("Показать в папке").clicked() {
                    acts.push(Act::Reveal(path.clone()));
                }
                if list.len() > 1 {
                    if theme::icon_button(ui, ic::RIGHT).on_hover_text("Следующий файл (→)").clicked() {
                        step = 1;
                    }
                    if theme::icon_button(ui, ic::LEFT).on_hover_text("Предыдущий файл (←)").clicked() {
                        step = -1;
                    }
                }
                if dirty {
                    save = theme::primary_icon(ui, ic::SAVE, "Сохранить").on_hover_text("Ctrl+S · прежняя версия уходит в копии правок").clicked();
                } else if !self.slicers.is_empty() && crate::slicer::accepts(&path) {
                    if theme::primary_icon(ui, ic::PRINTER, "В слайсер").on_hover_text(format!("Открыть в {} (Shift+Enter)", self.slicers[0].name)).clicked() {
                        acts.push(Act::Slice(vec![path.clone()], None));
                    }
                } else if theme::icon_text(ui, ic::OPEN, "Открыть").on_hover_text("В программе по умолчанию (Ctrl+Enter)").clicked() {
                    acts.push(Act::Open(path.clone()));
                }
                if let (Kind::Text, Some(e)) = (kind, &self.editor) {
                    if theme::icon_button(ui, ic::CODE).on_hover_text(format!("Открыть в {}", e.name)).clicked() {
                        acts.push(Act::EditorAt(path.clone(), 0));
                    }
                }
            });
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let key = match kind {
                Kind::Pdf => "PDF",
                Kind::Model => "3D",
                Kind::Image => "Фото",
                Kind::Pcb => "KiCad",
                Kind::Table | Kind::Doc => "Docs",
                Kind::Text => "Код",
            };
            let (rect, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
            theme::tile(ui, rect, key, None);
            let zoom = !matches!(kind, Kind::Model | Kind::Pcb | Kind::Table);
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width() - if zoom { 128.0 } else { 0.0 });
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(egui::Label::new(egui::RichText::new(&name).font(theme::semi(14.0))).truncate());
                let at = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), 16.0));
                ui.add(egui::Label::new(egui::RichText::new(sub).small().color(theme::over_light(ui, at, theme::text_2()))).truncate());
            });
            if zoom {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let Some(v) = &mut self.viewer else { return };
                    if theme::text_button(ui, "", "+").on_hover_text("Крупнее (Ctrl+колесо)").clicked() {
                        v.zoom = (v.zoom * 1.25).min(5.0);
                    }
                    if theme::text_button(ui, "", &format!("{:.0} %", v.zoom * 100.0)).on_hover_text("Вернуть 100 %").clicked() {
                        v.zoom = 1.0;
                    }
                    if theme::text_button(ui, "", "−").on_hover_text("Мельче (Ctrl+колесо)").clicked() {
                        v.zoom = (v.zoom / 1.25).max(0.4);
                    }
                    let z = ui.input(|i| if i.modifiers.command { i.zoom_delta() } else { 1.0 });
                    if z != 1.0 {
                        v.zoom = (v.zoom * z).clamp(0.4, 5.0);
                    }
                });
            }
        });
        ui.add_space(4.0);
        if let (Some(v), Some(pdf)) = (&mut self.viewer, &self.pdf) {
            v.ui(ui, pdf);
        }
        if save {
            self.save_viewer();
        }
        if rename {
            self.rename = Some(path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        }
        if let Some(next) = self.viewer.as_mut().and_then(|v| v.take_open_request()) {
            self.notify(format!("Сделал копию: {}", next.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()), false);
            self.open_viewer(next);
            self.rescan();
        }
        if close {
            self.request_leave(Leave::Close);
        }
        if step != 0 {
            self.request_leave(Leave::Step(step));
        }
        if wide {
            self.width_override = if self.width_override.is_some() { None } else { Some(50) };
            self.apply_open_geometry(&ctx);
        }
        for a in acts {
            self.run_act(a);
        }
    }

    /// Запустить конвертацию в фоне; результат ляжет на полку
    fn start_convert(&mut self, conv: crate::convert::Conv, files: Vec<PathBuf>) {
        use crate::convert::Conv;
        let label = conv.label();
        let rx = if conv == Conv::PdfToPng {
            let Some(pdf) = &self.pdf else { return };
            let Some(f) = files.first() else { return };
            pdf.to_png(f.clone())
        } else {
            let (tx, rx) = mpsc::channel();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(crate::convert::run(&conv, &files).map(|v| (v, None)));
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            });
            rx
        };
        self.jobs.push(Job { fail: label.clone(), label, rx, then: Then::Shelf, outs: Vec::new() });
    }

    /// Отправить в слайсер. `files` — любые форматы одной или нескольких деталей: что печатать, решает `slicer::plan`.
    /// Модели КОМПАСа слайсер не читает — сначала КОМПАС сохраняет их в STL
    fn slice(&mut self, files: Vec<PathBuf>, with: Option<usize>) {
        // двойной щелчок по кнопке — не два слайсера
        let again = self.sliced.as_ref().is_some_and(|(f, w, at)| *f == files && *w == with && at.elapsed() < Duration::from_millis(1500));
        if again || self.outdated.is_some() {
            return;
        }
        let Some(s) = self.slicers.get(with.unwrap_or(0)).cloned() else {
            self.notify("Слайсер не найден. Укажи программу: Настройки → Основное → Слайсер", true);
            return;
        };
        let plan = crate::slicer::plan(&files, crate::slicer::kompas_ready(), |f| self.files_near(f));
        if plan.ready.is_empty() && plan.tasks.is_empty() && plan.behind.is_empty() {
            self.notify(format!("{} не читает «{}». Сохрани деталь в STL или 3MF — она появится в «Свежем»", s.name, names(&files)), true);
            return;
        }
        self.sliced = Some((files, with, Instant::now()));
        if plan.behind.is_empty() {
            self.print(s, plan);
        } else {
            self.outdated = Some((s, plan));
        }
    }

    /// Всё решено: готовое — сразу в слайсер, модели — через КОМПАС
    fn print(&mut self, s: crate::slicer::Slicer, plan: crate::slicer::Plan) {
        for f in plan.ready.iter().chain(plan.tasks.iter().map(|t| &t.model)) {
            self.recent.push(f);
        }
        if plan.tasks.is_empty() {
            match crate::slicer::open(&s, &plan.ready) {
                Ok(()) => self.notify(format!("Открываю в {}: {}", s.name, names(&plan.ready)), false),
                Err(e) => self.notify(e, true),
            }
            return;
        }
        let models: Vec<PathBuf> = plan.tasks.iter().map(|t| t.model.clone()).collect();
        self.start_export(format!("КОМПАС сохраняет STL: {}", names(&models)), plan.tasks, crate::kompas::Format::Stl, Then::Slice(s, plan.ready));
    }

    /// Сохранить модели КОМПАСа в STL или STEP — в папку export проекта и на полку
    fn export(&mut self, models: Vec<PathBuf>, fmt: crate::kompas::Format) {
        let label = format!("КОМПАС сохраняет {}: {}", fmt.ext().to_uppercase(), names(&models));
        let tasks = models
            .iter()
            .map(|m| {
                let near = self.files_near(m);
                crate::kompas::Models::of(near.iter().map(|p| p.as_path())).task(m, crate::kompas::default_out(m, fmt))
            })
            .collect();
        self.start_export(label, tasks, fmt, Then::Shelf);
    }

    fn start_export(&mut self, label: String, mut tasks: Vec<crate::kompas::Task>, fmt: crate::kompas::Format, then: Then) {
        // эту же модель КОМПАС уже сохраняет
        tasks.retain(|t| !self.jobs.iter().any(|j| j.outs.contains(&t.out)));
        if tasks.is_empty() {
            self.notify("Эту модель КОМПАС уже сохраняет — ещё несколько секунд", false);
            return;
        }
        let outs = tasks.iter().map(|t| t.out.clone()).collect();
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::kompas::export(&tasks, fmt));
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
        self.jobs.push(Job { fail: "Не вышло".into(), label, rx, then, outs });
    }

    fn project_of(&self, file: &Path) -> Option<&Project> {
        self.projects.iter().filter(|p| file.starts_with(&p.path)).max_by_key(|p| p.path.components().count())
    }

    /// Путь для показа: внутри папки проектов — от неё
    fn place(&self, p: &Path) -> String {
        match p.strip_prefix(&self.cfg.projects_root) {
            Ok(r) => r.to_string_lossy().replace('\\', " / "),
            Err(_) => p.display().to_string(),
        }
    }

    /// Файлы того же проекта: среди них ищем модель и её выгрузки. Отложенное (`_старое`, архив) — само по себе
    fn files_near(&self, file: &Path) -> Vec<PathBuf> {
        let own = || std::fs::read_dir(file.parent().unwrap_or(file)).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        match self.project_of(file) {
            Some(p) if !p.files.iter().any(|f| f.old && f.path == file) => p.files.iter().filter(|f| !f.old).map(|f| f.path.clone()).collect(),
            _ => own(),
        }
    }

    /// Отдали наружу выгрузку, после которой модель поправили, — сказать об этом
    fn warn_outdated(&mut self, files: &[PathBuf]) {
        let old = files.iter().find_map(|f| {
            let near = if crate::slicer::accepts(f) { self.files_near(f) } else { Vec::new() };
            let own = crate::kompas::Models::of(near.iter().map(|p| p.as_path())).newer(f).map(crate::kompas::is_model)?;
            Some((names(std::slice::from_ref(f)), own && crate::slicer::kompas_ready()))
        });
        if let Some((name, own)) = old {
            let how = if own { "Кнопка «В слайсер» сохранит новый STL" } else { "Сохрани его заново из модели" };
            self.notify(format!("«{name}» устарел: модель поправили после выгрузки. {how}"), true);
        }
    }

    /// Вопрос перед слайсером: выгрузка есть, но модель с тех пор поправили
    fn outdated_window(&mut self, ctx: &egui::Context) {
        let Some((s, plan)) = &self.outdated else { return };
        let ago = |p: &Path| {
            let s = crate::safe::mtime(p).map(|t| crate::fresh::ago(t, SystemTime::now())).unwrap_or_default();
            if s.ends_with("мин") || s.ends_with("дн") { s + " назад" } else { s }
        };
        let own = plan.behind.iter().all(|b| crate::kompas::is_model(&b.1.model));
        let kompas = own && crate::slicer::kompas_ready();
        // чужую модель Верстак не выгрузит, но откроет её в своей программе
        let source = (!own && plan.behind.len() == 1).then(|| plan.behind[0].1.model.clone());
        let (mut renew, mut as_is, mut edit) = (false, false, false);
        let open = theme::dialog(ctx, if plan.behind.len() > 1 { "Модели новее выгрузок" } else { "Модель новее выгрузки" }, 440.0, None, |ui| {
            for (file, task) in plan.behind.iter().take(6) {
                ui.add(egui::Label::new(egui::RichText::new(names(std::slice::from_ref(file))).font(theme::semi(14.0))).truncate());
                theme::hint(ui, &format!("Выгрузка: {} · модель: {}", ago(file), ago(&task.model)));
                theme::hint(ui, &self.place(&task.model));
                ui.add_space(6.0);
            }
            if plan.behind.len() > 6 {
                theme::hint(ui, &format!("И ещё {}", plan.behind.len() - 6));
            }
            theme::hint(ui, match (own, kompas) {
                (_, true) => "Новый STL сохранит КОМПАС — это несколько секунд. Прежний останется в копиях правок.",
                (true, _) => "КОМПАС-3D на этом компьютере не найден, поэтому сделать новый STL нечем.",
                _ => "Сохрани деталь из модели заново — новая выгрузка сразу появится в «Свежем». Или открой прежнюю.",
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if kompas {
                    renew = theme::primary_button(ui, "Сохранить новый и открыть").clicked();
                } else if let Some(m) = &source {
                    edit = theme::primary_button(ui, "Открыть модель").on_hover_text(self.place(m)).clicked();
                }
                as_is = theme::ghost_button(ui, "Открыть как есть").on_hover_text(format!("Прежняя версия откроется в {}", s.name)).clicked();
            });
        });
        let enter = |e: &egui::Event| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, .. });
        let enter = ctx.memory(|m| m.focused().is_none()) && ctx.input(|i| i.events.iter().any(enter));
        renew |= kompas && enter;
        edit |= source.is_some() && enter;
        if !(open && !renew && !as_is && !edit) {
            let Some((s, mut plan)) = self.outdated.take() else { return };
            if let Some(m) = source.filter(|_| edit) {
                self.run_act(Act::Open(m));
                return;
            }
            for (file, task) in std::mem::take(&mut plan.behind) {
                if renew { plan.tasks.push(task) } else { plan.ready.push(file) }
            }
            if renew || as_is {
                self.print(s, plan);
            }
        }
    }

    fn poll_jobs(&mut self) {
        let mut done = Vec::new();
        let mut i = 0;
        while i < self.jobs.len() {
            match self.jobs[i].rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => i += 1,
                r => done.push((self.jobs.remove(i), r.unwrap_or_else(|_| Err("работа прервалась".into())))),
            }
        }
        for (job, r) in done {
            match (r, job.then) {
                (Ok((files, failed)), Then::Shelf) => {
                    let dir = files.first().and_then(|f| f.parent()).and_then(|d| d.file_name()).map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                    self.shelf.add(files.clone());
                    let made = format!("Готово: {} — в папке «{dir}» и на полке", names(&files));
                    match failed {
                        None => self.notify(made, false),
                        Some(e) => self.notify(format!("{made}. Не вышло: {e}"), true),
                    }
                    self.rescan();
                }
                (Ok((mut files, failed)), Then::Slice(s, ready)) => {
                    let made = names(&files);
                    files.extend(ready);
                    match (crate::slicer::open(&s, &files), failed) {
                        (Ok(()), None) => self.notify(format!("Сохранено: {made}. Открываю в {}", s.name), false),
                        (Ok(()), Some(e)) => self.notify(format!("Открываю в {} то, что получилось. Не вышло: {e}", s.name), true),
                        (Err(e), _) => self.notify(e, true),
                    }
                    self.rescan();
                }
                (Err(e), then) => {
                    // готовое открываем в любом случае
                    let opened = match then {
                        Then::Slice(s, ready) if !ready.is_empty() && crate::slicer::open(&s, &ready).is_ok() => format!(". Остальное открыто: {}", names(&ready)),
                        _ => String::new(),
                    };
                    self.notify(format!("{}: {e}{opened}", job.fail), true)
                }
            }
        }
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        if self.index.poll() {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        self.thumbs.borrow_mut().poll(ctx);
        let resps: Vec<_> = self.pdf.iter().flat_map(|pdf| std::iter::from_fn(|| pdf.try_recv())).collect();
        for r in resps {
            match r {
                crate::preview::PdfResp::Text { path, pages } => self.index.pdf_text(path, pages),
                other => {
                    if let Some(v) = &mut self.viewer {
                        v.on_pdf(other, ctx);
                    }
                }
            }
        }
    }

    /// Знакомство пройдено — больше не показывать
    fn tour_done(&mut self) {
        if !self.cfg.welcome_seen {
            self.cfg.welcome_seen = true;
            let _ = self.cfg.save();
        }
        if !self.cfg.work_asked {
            self.cfg.work_asked = true;
            let _ = self.cfg.save();
        }
        if self.make_default_root() {
            self.watch_folders();
            self.rescan();
        }
    }

    /// Новый компьютер: стандартную папку проектов просто создаём. Выбранную самим и пропавшую — нет, о ней спросим
    fn make_default_root(&self) -> bool {
        let root = &self.cfg.projects_root;
        !root.exists() && *root == config::first_root() && std::fs::create_dir_all(root).is_ok()
    }

    /// Выбрать папку проектов прямо из знакомства или с пустого экрана
    fn pick_root(&mut self) {
        if let Some(p) = crate::platform::pick_folder("Папка проектов", &self.cfg.projects_root) {
            self.set_root(p);
        }
    }

    fn set_root(&mut self, root: PathBuf) {
        let root: PathBuf = root.components().collect();
        self.settings_root_text = root.display().to_string();
        self.cfg.projects_root = root;
        if let Err(e) = self.cfg.save() {
            self.notify(format!("Не удалось сохранить настройки: {e}"), true);
        }
        self.group_filter = None;
        self.watch_folders();
        self.rescan();
    }

    /// Отпустить глобальные клавиши (пока открыты настройки — чтобы их можно было переназначить)
    fn unregister_hotkeys(&mut self) {
        let Some(mgr) = &self.hotkey_mgr else { return };
        for old in [self.hotkey.take(), self.clip_hotkey.take()].into_iter().flatten() {
            let _ = mgr.unregister(old);
        }
    }

    fn register_hotkey(&mut self) {
        let Some(mgr) = &self.hotkey_mgr else { return };
        for old in [self.hotkey.take(), self.clip_hotkey.take()].into_iter().flatten() {
            let _ = mgr.unregister(old);
        }
        let mut errors = Vec::new();
        let mut reg = |text: &str| -> Option<HotKey> {
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            match text.parse::<HotKey>() {
                Ok(hk) => match mgr.register(hk) {
                    Ok(()) => Some(hk),
                    Err(_) => {
                        errors.push(format!(
                            "{text} уже занята другой программой. Панель открывается и язычком у правого края; клавишу можно сменить: Настройки → Клавиши"
                        ));
                        None
                    }
                },
                Err(e) => {
                    errors.push(format!("Не понял сочетание «{text}»: {e}"));
                    None
                }
            }
        };
        self.hotkey = reg(&self.cfg.hotkey.clone());
        self.clip_hotkey = reg(&self.cfg.clip_hotkey.clone());
        if !errors.is_empty() {
            self.notify(errors.join("\n"), true);
        }
    }

    fn run_act(&mut self, act: Act) {
        if matches!(act, Act::Preview(..) | Act::PreviewPage(..)) && self.viewer_dirty() {
            self.leave = Some(Leave::Act(Box::new(act)));
            return;
        }
        let res = match act {
            Act::Open(p) => {
                self.recent.push(&p);
                let r = actions::open_path(&p);
                self.warn_outdated(&[p]);
                r
            }
            Act::Editor(p) => {
                self.recent.push(&p);
                match &self.editor {
                    Some(e) => actions::open_in_editor(&e.cmd, &p),
                    None => actions::open_path(&p),
                }
            }
            Act::Terminal(p) => actions::open_terminal(&p),
            Act::Reveal(p) => actions::reveal(&p),
            Act::TogglePin(p) => {
                if let Some(i) = self.cfg.pinned.iter().position(|x| *x == p) {
                    self.cfg.pinned.remove(i);
                } else {
                    self.cfg.pinned.push(p);
                }
                self.cfg.save()
            }
            Act::Status(i, st) => {
                self.set_status(i, st);
                Ok(())
            }
            Act::Preview(p, sib) => {
                if crate::preview::kind_of(&p).is_some() {
                    self.recent.push(&p);
                    self.siblings = sib;
                    self.open_viewer(p);
                    Ok(())
                } else {
                    self.recent.push(&p);
                    actions::open_path(&p)
                }
            }
            Act::PreviewPage(p, page) => {
                self.recent.push(&p);
                self.siblings = Vec::new();
                self.open_viewer(p);
                if let Some(v) = &mut self.viewer {
                    v.goto_page = Some(page);
                }
                Ok(())
            }
            Act::EditorAt(p, line) => {
                self.recent.push(&p);
                // вместе с проектом: без папки редактор не видит ни соседних файлов, ни настроек
                let own = self.projects.iter().filter(|x| !x.holds_projects && p.starts_with(&x.path)).max_by_key(|x| x.path.as_os_str().len());
                let folder = own.and_then(|x| project::code_root(x, &p));
                match &self.editor {
                    Some(e) => actions::open_in_editor_at(&e.cmd, folder.as_deref(), &p, line),
                    None => actions::open_path(&p),
                }
            }
            Act::Convert(conv, files) => {
                self.start_convert(conv, files);
                Ok(())
            }
            Act::Export(models, fmt) => {
                self.export(models, fmt);
                Ok(())
            }
            Act::GitSave(dir) => {
                self.github.open_save(dir);
                Ok(())
            }
            Act::GitAdd(dir) => {
                self.github.open_add(&self.cfg.projects_root, dir);
                Ok(())
            }
            Act::NewFile(dir, kind) => {
                self.new_file = Some((dir, kind, String::new()));
                Ok(())
            }
            Act::NewProject => {
                self.open_new_project(None);
                Ok(())
            }
            Act::PickRoot => {
                self.pick_root();
                Ok(())
            }
            Act::Slice(files, with) => {
                self.slice(files, with);
                Ok(())
            }
            Act::CopyFiles(files) => match self.clipboard.as_mut().map(|c| c.set().file_list(&files)) {
                Some(Ok(())) => {
                    self.notify(format!("Скопировано: {} — вставь Ctrl+V", names(&files)), false);
                    Ok(())
                }
                _ => Err("Не удалось записать в буфер обмена".into()),
            },
            Act::CopyPath(p) => {
                self.copy_text(&p.display().to_string());
                Ok(())
            }
            Act::Shelf(files) => {
                let n = self.shelf.add(files);
                self.notify(format!("На полке +{n}"), false);
                Ok(())
            }
            Act::Unshelf(p) => {
                self.shelf.remove(&p);
                Ok(())
            }
            Act::ShelfClear => {
                self.shelf.clear();
                Ok(())
            }
            Act::ShelfTo(p, copy) => {
                self.shelf_to_project(&p, copy);
                Ok(())
            }
            Act::CopyText(t) => {
                self.copy_text(&t);
                Ok(())
            }
            Act::AddSnippet(key, text) => {
                self.snippets.items.push(crate::shelf::Snippet { key, text });
                self.snippets.save();
                Ok(())
            }
            Act::DelSnippet(i) => {
                if i < self.snippets.items.len() {
                    self.snippets.items.remove(i);
                    self.snippets.save();
                }
                Ok(())
            }
            Act::Drag(files) => {
                self.start_drag_out(files.clone());
                self.warn_outdated(&files);
                Ok(())
            }
            view => {
                self.view_act(view);
                Ok(())
            }
        };
        if let Err(e) = res {
            self.notify(e, true);
        }
    }

    /// Стекло Windows (размытие/акрил/Mica) — только у обычного окна: у панели Windows размывала бы
    /// весь прямоугольник окна вместе с прозрачными полями и углами
    fn apply_effect(&mut self) {
        if let Some(w) = self.window {
            let effect = if self.cfg.dock_right { "none" } else { self.cfg.effect.as_str() };
            if let Err(e) = crate::platform::apply_effect(w, effect, theme::cur().light) {
                if effect != "none" && cfg!(windows) {
                    self.notify(format!("Эффект «{}» не поддерживается этой Windows: {e}", self.cfg.effect), true);
                }
            }
        }
    }

    fn notify(&mut self, text: impl Into<String>, error: bool) {
        // «Настройки → Данные» не рвём между строками
        let text = text.into().replace(" → ", "\u{a0}→\u{a0}");
        self.toast = Some(Toast { text, error, at: Instant::now() });
        // панель спрятана — об ошибке напомнит точка на язычке
        self.news |= error && self.cfg.dock_right && self.drawer == Drawer::Closed;
    }

    fn rescan(&mut self) {
        self.scan(true);
    }

    /// Сканирование в фоне, чтобы окно не подвисало на больших папках. `git` — заодно спросить git о правках
    fn scan(&mut self, git: bool) {
        let root = self.cfg.projects_root.clone();
        self.last_scan = Some(Instant::now());
        self.changed = None;
        self.github.refresh(&root, git);
        let places = self.places_dirs();
        let (ctx, moves) = (self.ctx.clone(), self.moves.clone());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut places: Vec<Project> = places.iter().filter_map(|(name, d)| project::scan_place(d, name, &root)).collect();
            let mut projects = project::scan(&root, 4);
            project::apply_moves(&mut projects, &moves);
            project::apply_moves(&mut places, &moves);
            // проект прямо в папке проектов — не группа: в него новые проекты не кладут
            let mut groups = project::list_groups(&root);
            groups.retain(|g| !projects.iter().any(|p| p.rel == *g && !p.holds_projects));
            let _ = tx.send(Scan { projects, groups, places });
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
        self.scan_rx = Some(rx);
    }

    /// Что показывать на главном экране
    fn view_act(&mut self, a: Act) {
        match a {
            Act::ShowRecent(on) => {
                self.home.set_recent(on);
                self.sel = 0;
            }
            Act::MoreFresh(n) => self.home.show_fresh(n),
            Act::Fold(dir, folded) => self.home.fold(dir, folded),
            Act::More(dir, n) => self.home.show_more(dir, n),
            Act::Expand(p) => self.home.expand(p),
            Act::Goto(p) => {
                self.search.clear();
                self.sel = 0;
                self.home.go_to(p);
            }
            Act::View(id) => {
                self.cfg.view = id.into();
                if let Err(e) = self.cfg.save() {
                    self.notify(e, true);
                }
            }
            Act::Sort(id) => {
                self.cfg.sort = id.into();
                if let Err(e) = self.cfg.save() {
                    self.notify(e, true);
                }
            }
            Act::DropFilters => {
                self.drop_filters();
                if !self.search.trim().is_empty() {
                    self.status_filter = StatusFilter::All; // искали и не нашли — значит, показать и архив
                }
            }
            _ => {}
        }
    }

    fn reload_templates(&mut self) {
        let (t, e) = templates::load_all(&config::templates_dir());
        self.templates = t;
        self.template_errors = e;
        if self.tpl_idx >= self.templates.len() {
            self.tpl_idx = 0;
        }
    }

    fn set_status(&mut self, idx: usize, status: Status) {
        if self.projects[idx].holds_projects {
            // со статусом папка сама стала бы проектом, и проекты внутри неё пропали бы из списка
            return self.notify("Это папка с проектами — статус ставится проектам внутри неё", true);
        }
        let p = &mut self.projects[idx];
        let mut meta: Meta = p.meta.clone();
        if meta.name.is_empty() {
            meta.name = p.name.clone();
        }
        meta.status = status;
        match project::write_meta(&p.path, &meta) {
            Ok(()) => {
                p.meta = meta;
                p.has_meta = true;
            }
            Err(e) => self.notify(format!("Не удалось сохранить статус: {e}"), true),
        }
    }

    // ------------------------------------------------------------ панели

    /// Геометрия выдвижной панели в точках экрана.
    fn drawer_geo(&self, ctx: &egui::Context) -> Option<DrawerGeo> {
        let area = work_area(ctx, &self.cfg.dock_screen)?;
        let max_w = area.width() * 0.5;
        let pct = self.width_override.unwrap_or(self.cfg.dock_width_pct).clamp(20, 50) as f32 / 100.0;
        let panel_w = (area.width() * pct).clamp(380.0_f32.min(max_w), max_w);
        let tab_pct = self.cfg.tab_pos_pct.clamp(5, 95) as f32 / 100.0;
        let tab_top = area.top() + (area.height() - TAB_H) * tab_pct;
        Some(DrawerGeo {
            area,
            panel_w,
            tab_top,
            x_open: area.right() - panel_w,
            x_closed: area.right() - TAB_W,
        })
    }

    fn drawer_open(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand as Cmd;
        if self.drawer != Drawer::Closed {
            return;
        }
        // список освежается сам: при изменениях на диске, при открытии панели и по F5
        if (self.changed.is_some() || self.last_scan.is_none_or(|t| t.elapsed().as_secs() > 20)) && self.scan_rx.is_none() {
            self.rescan();
        }
        self.news = false;
        if let Some(t) = self.toast.as_mut().filter(|t| t.error) {
            t.at = Instant::now(); // ошибка случилась при спрятанной панели — её увидят только сейчас
        }
        self.home.by_keys = false;
        self.active = false; // перечитать «Эффекты анимации»
        self.sel = 0;
        // вернулся через минуту — это новое дело: начинаем со «Свежего», а не с прошлого поиска
        if let Some(away) = self.closed_at.take().map(|t| t.elapsed().as_secs()) {
            if away > 600 && !self.viewer_dirty() {
                if let Some(v) = self.viewer.take() {
                    v.close(self.gl.as_ref());
                }
                self.width_override = None;
            }
            if away > 60 && self.viewer.is_none() {
                self.search.clear();
                self.tab = Tab::Projects;
                self.drop_filters();
                self.sel = 0;
                self.home.reset();
            }
        }
        let Some(g) = self.drawer_geo(ctx) else { return };
        // окно сразу нужного размера, но спрятано за краем; дальше двигаем только позицию
        ctx.send_viewport_cmd(Cmd::MaxInnerSize(egui::vec2(g.area.width() * 0.5, g.area.height())));
        ctx.send_viewport_cmd(Cmd::InnerSize(egui::vec2(g.panel_w, g.area.height())));
        ctx.send_viewport_cmd(Cmd::OuterPosition(egui::pos2(g.x_closed, g.area.top())));
        ctx.send_viewport_cmd(Cmd::Focus);
        self.drawer = Drawer::Opening;
        self.focus_search = true;
        self.anim_start = Instant::now();
        self.anim_armed = false; // часы анимации пойдут со следующего кадра, после смены размера
        self.seen_focus = false;
        ctx.request_repaint();
    }

    fn drawer_close(&mut self, ctx: &egui::Context) {
        if matches!(self.drawer, Drawer::Open | Drawer::Opening) {
            self.drawer = Drawer::Closing;
            // обычное сообщение уже видели; только что появившаяся ошибка подождёт: о ней напомнит точка на язычке
            self.toast = self.toast.take().filter(|t| t.error && t.at.elapsed() < Duration::from_secs(4));
            self.news |= self.toast.is_some();
            self.closed_at = Some(Instant::now());
            self.anim_start = Instant::now();
            ctx.request_repaint();
        }
    }

    fn drawer_toggle(&mut self, ctx: &egui::Context) {
        match self.drawer {
            Drawer::Closed | Drawer::Closing => {
                if self.drawer == Drawer::Closing {
                    self.drawer = Drawer::Closed;
                }
                self.drawer_open(ctx)
            }
            Drawer::Open | Drawer::Opening => self.drawer_close(ctx),
        }
    }

    /// Ctrl+Alt+V — сразу вкладка «Буфер», даже если открыт файл, а окно свёрнуто
    fn show_clip(&mut self, ctx: &egui::Context) {
        if self.viewer.is_some() {
            self.request_leave(Leave::Close); // до выезда: без просмотра панель может быть уже
        }
        if !self.cfg.dock_right {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        } else if matches!(self.drawer, Drawer::Closed | Drawer::Closing) {
            self.drawer_toggle(ctx);
        }
        self.tab = Tab::Clip;
        self.sel = 0;
        self.home.by_keys = true;
    }

    /// Каждый кадр: анимация выезда/заезда и свёрнутое состояние (только язычок).
    fn drawer_logic(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand as Cmd;
        let Some(g) = self.drawer_geo(ctx) else {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        let t = if theme::motion::calm() { 1.0 } else { (self.anim_start.elapsed().as_secs_f32() / ANIM_SECS).min(1.0) };
        let ease = 1.0 - (1.0 - t).powi(3); // плавное замедление в конце
        match self.drawer {
            Drawer::Closed => {
                if self.geom_dirty {
                    ctx.send_viewport_cmd(Cmd::WindowLevel(egui::WindowLevel::AlwaysOnTop));
                    ctx.send_viewport_cmd(Cmd::MinInnerSize(egui::vec2(TAB_W, TAB_H)));
                    ctx.send_viewport_cmd(Cmd::InnerSize(egui::vec2(TAB_W, TAB_H)));
                    ctx.send_viewport_cmd(Cmd::OuterPosition(egui::pos2(g.x_closed, g.tab_top)));
                    self.geom_dirty = false;
                    self.geom_check = Instant::now();
                }
                // раз в секунду сверяемся: Windows мог не принять размер или место (первый запуск,
                // смена масштаба или разрешения, переехала панель задач) — тогда выставляем заново
                if self.geom_check.elapsed() > Duration::from_millis(900) {
                    self.geom_check = Instant::now();
                    let (inner, outer) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().outer_rect));
                    let wrong_size = inner.is_some_and(|r| r.width() > TAB_W + 1.5 || (r.height() - TAB_H).abs() > 1.5);
                    let wrong_place = outer.is_some_and(|r| (r.left() - g.x_closed).abs() > 2.0 || (r.top() - g.tab_top).abs() > 2.0);
                    if wrong_size || wrong_place {
                        self.geom_dirty = true;
                        ctx.request_repaint();
                    }
                }
            }
            Drawer::Opening => {
                if !self.anim_armed {
                    // ждём, пока окно реально увеличится (этот кадр может рисоваться долго),
                    // и только потом запускаем часы анимации
                    let w = ctx.input(|i| i.viewport().inner_rect.map(|r| r.width()));
                    let resized = w.is_none_or(|w| w >= g.panel_w - 2.0);
                    if resized || self.anim_start.elapsed() > Duration::from_millis(500) {
                        self.anim_armed = true;
                        self.anim_start = Instant::now();
                    }
                    ctx.request_repaint();
                    return;
                }
                let x = g.x_closed + (g.x_open - g.x_closed) * ease;
                ctx.send_viewport_cmd(Cmd::OuterPosition(egui::pos2(x, g.area.top())));
                if t >= 1.0 {
                    self.drawer = Drawer::Open;
                    self.anim_start = Instant::now();
                } else {
                    ctx.request_repaint();
                }
            }
            Drawer::Open => {
                let focused = ctx.input(|i| i.viewport().focused);
                if focused == Some(true) {
                    self.seen_focus = true;
                }
                // открыт диалог — не прятать панель, даже если фокус ушёл (например, в окно выбора папки)
                let busy = self.dialog_open();
                let settled = self.anim_start.elapsed() > Duration::from_millis(300);
                if self.cfg.hide_on_blur && !busy && settled && self.seen_focus && focused == Some(false) {
                    self.drawer_close(ctx);
                }
            }
            Drawer::Closing => {
                let x = g.x_open + (g.x_closed - g.x_open) * ease;
                ctx.send_viewport_cmd(Cmd::OuterPosition(egui::pos2(x, g.area.top())));
                if t >= 1.0 {
                    self.drawer = Drawer::Closed;
                    self.geom_dirty = true; // сжаться до язычка
                }
                ctx.request_repaint();
            }
        }
    }

    /// Язычок: в свёрнутом виде — всё окно, в раскрытом — ручка на левой кромке панели
    fn draw_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        // окно уже сжато до язычка — язычок на всё окно. Сразу после заезда панели окно ещё
        // во всю высоту экрана: тогда рисуем язычок на его месте, иначе на кадр мелькает полоса
        let rect = if self.drawer == Drawer::Closed && full.height() <= TAB_H + 2.0 {
            full
        } else {
            let top = self.drawer_geo(&ctx).map(|g| g.tab_top - g.area.top()).unwrap_or(full.top());
            let r = egui::Rect::from_min_size(egui::pos2(full.left(), full.top() + top), egui::vec2(TAB_W, TAB_H));
            // у плавающей панели скруглены углы — ручка держится за её прямую часть
            let span = (full.top() + INSET + theme::R_PANEL, full.bottom() - INSET - theme::R_PANEL - TAB_H);
            if self.drawer == Drawer::Closed { r } else { r.translate(egui::vec2(0.0, r.top().clamp(span.0, span.1.max(span.0)) - r.top())) }
        };
        let resp = ui.interact(rect, ui.scope_id().with("drawer_tab"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let hover = ctx.animate_bool(resp.id, resp.hovered());
        let pointing_left = matches!(self.drawer, Drawer::Closed | Drawer::Closing);
        theme::paint_tab(ui.painter(), rect, hover, pointing_left, self.news || self.viewer_dirty());
        if resp.clicked() {
            self.drawer_toggle(&ctx);
        }
        if resp.secondary_clicked() {
            // правый клик: открыть панель с настройками (там же «Выйти»)
            self.drawer_open(&ctx);
            self.open_settings(None);
        }
    }

    /// Открыт какой-нибудь диалог: панель не прячем, список под ним не трогаем
    fn dialog_open(&self) -> bool {
        self.new_open
            || self.settings_open
            || self.leave.is_some()
            || self.outdated.is_some()
            || self.new_file.is_some()
            || self.rename.is_some()
            || self.usb.open
            || self.github.open
            || self.help.is_open()
    }

    /// Начатая работа, которую нельзя оборвать: недописанная флешка, отправка на GitHub, КОМПАС с открытой моделью
    fn working(&self) -> Option<String> {
        if self.usb.busy() {
            Some("идёт работа с флешкой".into())
        } else if self.github.busy() {
            Some("идёт работа с GitHub".into())
        } else {
            self.jobs.first().map(|j| j.label.clone())
        }
    }

    /// Предупредить Windows, что выключать компьютер рано: правки не сохранены или работа не закончена
    fn hold_shutdown(&mut self) {
        let dirty = self.viewer.as_ref().filter(|v| v.dirty()).and_then(|v| v.path.file_name()).map(|n| format!("не сохранены правки в файле «{}»", n.to_string_lossy()));
        let why = dirty.or_else(|| self.working());
        if why != self.hold {
            if let Some(w) = self.window {
                crate::platform::hold_shutdown(w, why.as_deref());
            }
            self.hold = why;
        }
    }

    /// Выйти совсем: сначала закончить начатое и спросить о правках
    fn quit(&mut self) {
        match self.working() {
            Some(what) => {
                self.notify(format!("Пока не выйти: {what}. Дождись окончания"), true);
                if self.usb.busy() {
                    self.usb.show(false); // там же можно отменить
                }
            }
            None => self.request_leave(Leave::Quit),
        }
    }

    /// Нажали «Обновить», а когда скачалось — «Поставить обновление»
    fn install_update(&mut self) {
        if !self.update.ready() {
            if let Some((m, e)) = self.update.download() {
                self.notify(m, e);
            }
            return;
        }
        match self.working() {
            Some(what) => self.notify(format!("Обновление подождёт: {what}"), false),
            None => self.request_leave(Leave::Update),
        }
    }

    /// Переключение между выдвижной панелью и обычным окном (из настроек).
    fn apply_mode(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand as Cmd;
        if let Some(w) = self.window {
            crate::platform::set_plain_frame(w, self.cfg.dock_right);
        }
        if self.cfg.dock_right {
            ctx.send_viewport_cmd(Cmd::Decorations(false));
            ctx.send_viewport_cmd(Cmd::Resizable(false));
            self.drawer = Drawer::Closed;
            self.geom_dirty = true;
            self.apply_effect();
        } else {
            self.apply_effect();
            ctx.send_viewport_cmd(Cmd::Resizable(true));
            ctx.send_viewport_cmd(Cmd::Decorations(true));
            ctx.send_viewport_cmd(Cmd::MinInnerSize(egui::vec2(380.0, 360.0)));
            ctx.send_viewport_cmd(Cmd::MaxInnerSize(egui::vec2(f32::INFINITY, f32::INFINITY)));
            ctx.send_viewport_cmd(Cmd::InnerSize(egui::vec2(1000.0, 700.0)));
            self.apply_window_level(ctx);
        }
    }

    fn apply_window_level(&self, ctx: &egui::Context) {
        let level = if self.cfg.always_on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
    }

    fn open_new_project(&mut self, group: Option<String>) {
        self.reload_templates();
        self.np = NewProject {
            date_prefix: self.cfg.date_prefix,
            group: group.or_else(|| self.group_filter.clone()).unwrap_or_default(),
            ..Default::default()
        };
        // каждый обычно делает проекты одного рода: прошлый шаблон — первым. Ещё не было или занятие сменилось — первый из своих
        let own = templates::grouped(&self.templates, self.works, false);
        let last = own.iter().flat_map(|g| g.1.iter().copied()).find(|&i| self.templates[i].id == self.cfg.template);
        let main = self.works.main(&self.projects).map_or("", Work::name);
        let first = own.iter().find(|g| g.0 == main).or(own.first()).and_then(|g| g.1.first().copied());
        self.tpl_idx = last.or(first).unwrap_or(0);
        self.tpl_all = false;
        self.has_git = crate::git::git_exe().is_some();
        self.new_open = true;
        self.focus_name = true;
    }

    // ------------------------------------------------------------ окна

    fn leave_window(&mut self, ctx: &egui::Context) {
        let Some(l) = self.leave.clone() else { return };
        let name = self.viewer.as_ref().and_then(|v| v.path.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut choice = 0; // 1 — сохранить, 2 — не сохранять, 3 — отмена
        let open = theme::dialog(ctx, "Несохранённые правки", 400.0, None, |ui| {
            ui.add(egui::Label::new(format!("В «{name}» есть несохранённые правки.")).wrap());
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if theme::primary_button(ui, "Сохранить").clicked() {
                    choice = 1;
                }
                if theme::danger_button(ui, "Не сохранять").on_hover_text("Правки пропадут, файл останется как был").clicked() {
                    choice = 2;
                }
                if theme::ghost_button(ui, "Отмена").clicked() {
                    choice = 3;
                }
            });
        });
        if !open {
            choice = 3;
        }
        match choice {
            1 => {
                if self.save_viewer() {
                    self.leave = None;
                    self.do_leave(l);
                }
            }
            2 => {
                self.leave = None;
                if let Some(v) = self.viewer.take() {
                    // правки выбрасываем вместе с просмотром
                    let path = v.path.clone();
                    v.close(self.gl.as_ref());
                    match l {
                        Leave::Step(d) => {
                            self.open_viewer(path);
                            self.step_viewer(d);
                        }
                        other => self.do_leave(other),
                    }
                }
            }
            3 => self.leave = None,
            _ => {}
        }
    }

    fn new_file_window(&mut self, ctx: &egui::Context) {
        let Some((dir, mut kind, mut name)) = self.new_file.clone() else { return };
        let mut create = false;
        let open = theme::dialog(ctx, "Новый файл", 400.0, None, |ui| {
            theme::hint(ui, &format!("В проекте «{}»", dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for k in crate::editors::NewKind::ALL {
                    if theme::chip(ui, k.label(), k == kind).clicked() {
                        kind = k;
                    }
                }
            });
            ui.add_space(6.0);
            let r = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Название, например «Заметки» или «План»").desired_width(f32::INFINITY));
            if !r.has_focus() && name.is_empty() {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                create = true;
            }
            theme::hint(ui, "Файл появится в папке docs/ проекта (если она есть). Занятое имя не перезапишется");
            ui.add_space(6.0);
            if theme::primary_button(ui, "Создать и открыть").clicked() {
                create = true;
            }
        });
        self.new_file = if open { Some((dir.clone(), kind, name.clone())) } else { None };
        if create {
            self.new_file = None;
            match crate::editors::create_file(&dir, kind, &name) {
                Ok(p) => {
                    self.recent.push(&p);
                    self.siblings = Vec::new();
                    self.open_viewer(p.clone());
                    if let Some(v) = &mut self.viewer {
                        v.start_editing = kind == crate::editors::NewKind::Docx;
                    }
                    self.notify(format!("Создан {}", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()), false);
                    self.rescan();
                }
                Err(e) => self.notify(e, true),
            }
        }
    }

    fn rename_window(&mut self, ctx: &egui::Context) {
        let Some(mut name) = self.rename.clone() else { return };
        let Some(path) = self.viewer.as_ref().map(|v| v.path.clone()) else {
            self.rename = None;
            return;
        };
        let mut go = false;
        let open = theme::dialog(ctx, "Переименовать", 400.0, None, |ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
            if !r.has_focus() && !go {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                go = true;
            }
            theme::hint(ui, "Расширение сохранится. Занятое имя не перезапишется");
            ui.add_space(6.0);
            if theme::primary_button(ui, "Переименовать").clicked() {
                go = true;
            }
        });
        self.rename = if open { Some(name.clone()) } else { None };
        if go {
            if self.viewer_dirty() {
                self.notify("Сначала сохрани правки (Ctrl+S)", true);
                return;
            }
            match crate::editors::rename(&path, &name) {
                Ok(p) => {
                    self.rename = None;
                    for s in self.siblings.iter_mut() {
                        if *s == path {
                            *s = p.clone();
                        }
                    }
                    self.recent.push(&p);
                    self.open_viewer(p);
                    self.rescan();
                }
                Err(e) => self.notify(e, true),
            }
        }
    }

    fn new_project_window(&mut self, ctx: &egui::Context) {
        if !self.new_open {
            return;
        }
        let mut created: Option<PathBuf> = None;
        let mut error: Option<String> = None;
        let open = theme::dialog(ctx, "Новый проект", 440.0, None, |ui| {
            // подпись слева, поле справа — на всю оставшуюся ширину
            let field = (ui.available_width() - 118.0).max(140.0);
            let line = |ui: &mut egui::Ui, label: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(egui::vec2(110.0, theme::BTN_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_width(110.0);
                        ui.label(egui::RichText::new(label).color(theme::text_2()));
                    });
                    add(ui);
                });
            };
            line(ui, "Шаблон", &mut |ui| {
                let cur = self.templates.get(self.tpl_idx).map(|t| t.name.clone()).unwrap_or_default();
                // полный список — отдельный: иначе он остался бы высотой с короткий. `full` — его имя, как его составляет ComboBox
                let name = if self.tpl_all { "tpl_all" } else { "tpl" };
                let full = ui.make_persistent_id(egui::IdSalt::new("tpl_all")).with("popup");
                theme::combo(name, field, cur).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let groups = templates::grouped(&self.templates, self.works, self.tpl_all);
                    for (head, list) in &groups {
                        if !head.is_empty() {
                            ui.add_space(4.0);
                            theme::section(ui, head);
                        }
                        for &i in list {
                            let t = &self.templates[i];
                            if ui.selectable_label(i == self.tpl_idx, &t.name).on_hover_text(&t.description).clicked() {
                                self.tpl_idx = i;
                                ui.close();
                            }
                        }
                    }
                    let more = self.templates.len() - groups.iter().map(|g| g.1.len()).sum::<usize>();
                    if more > 0 {
                        ui.separator();
                        let r = ui.selectable_label(false, format!("Все шаблоны · ещё {more}"));
                        if r.on_hover_text("Остальные — для других занятий. Чем занимаешься, можно поменять в Настройках → Основное").clicked() {
                            self.tpl_all = true;
                            egui::Popup::open_id(ui.ctx(), full);
                        }
                    }
                });
            });
            let tpl = self.templates.get(self.tpl_idx).cloned().unwrap_or_default();
            theme::hint(ui, &tpl.description);
            // клиента и срок спрашиваем у тех, кто работает на заказ, остальное — если это есть в шаблоне
            let asks = |key: &str| tpl.asks(key) || (key != "mcu" && self.works.has(Work::Orders));
            let [client, mcu, deadline] = ["client", "mcu", "deadline"].map(asks);
            line(ui, "Название *", &mut |ui| {
                let r = ui.add(np_edit(&mut self.np.name, &tpl.example, field));
                if std::mem::take(&mut self.focus_name) {
                    r.request_focus();
                }
            });
            if self.groups.is_empty() {
                line(ui, "Папка", &mut |ui| {
                    ui.add(np_edit(&mut self.np.group, "не обязательно: общая для похожих", field));
                });
            } else {
                line(ui, "Папка", &mut |ui| {
                    let cur = if self.np.group.is_empty() { "Без группы" } else { self.np.group.as_str() }.to_string();
                    theme::combo("grp", field, cur).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.np.group, String::new(), "Без группы");
                        for g in &self.groups {
                            ui.selectable_value(&mut self.np.group, g.clone(), g);
                        }
                    });
                });
                line(ui, "", &mut |ui| {
                    ui.add(np_edit(&mut self.np.group, "…или впиши новую папку", field));
                });
            }
            if client {
                line(ui, "Клиент", &mut |ui| {
                    ui.add(np_edit(&mut self.np.client, "", field));
                });
            }
            if mcu {
                line(ui, "Контроллер", &mut |ui| {
                    ui.add(np_edit(&mut self.np.mcu, "ATmega328, ESP32, STM32…", field));
                });
            }
            if deadline {
                line(ui, "Срок", &mut |ui| {
                    ui.add(np_edit(&mut self.np.deadline, "до 25.12", field));
                });
            }
            line(ui, "Описание", &mut |ui| {
                ui.add(egui::TextEdit::multiline(&mut self.np.description).desired_rows(2).desired_width(field));
            });
            ui.checkbox(&mut self.np.date_prefix, "Дата в начале имени папки (2026-12_…)");
            if self.has_git {
                ui.checkbox(&mut self.cfg.git_init, "Сразу вести версии (git)");
            }
            ui.separator();
            let path = project::target_path(&self.cfg.projects_root, &self.np, &today());
            let exists = path.exists();
            let named = !self.np.name.trim().is_empty();
            if exists && named {
                ui.label(egui::RichText::new("Такая папка уже есть — выбери другое название").color(theme::orange()));
            } else {
                theme::hint(ui, &if named { path.display().to_string() } else { "Впиши название — покажу, где появится папка".into() });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let can = named && !exists && !self.templates.is_empty();
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command);
                let btn = ui.add_enabled_ui(can, |ui| theme::primary_button(ui, "Создать")).inner.on_hover_text("Ctrl+Enter");
                if btn.clicked() || (can && enter) {
                    // вписали, а потом выбрали шаблон, где об этом не спрашиваем
                    for (asked, text) in [(client, &mut self.np.client), (mcu, &mut self.np.mcu), (deadline, &mut self.np.deadline)] {
                        if !asked {
                            text.clear();
                        }
                    }
                    match project::create(&self.cfg.projects_root, &self.np, &tpl, self.cfg.git_init, &today()) {
                        Ok(p) => {
                            self.cfg.template = tpl.id.clone();
                            self.cfg.date_prefix = self.np.date_prefix;
                            created = Some(p);
                        }
                        Err(e) => error = Some(e),
                    }
                }
                if theme::ghost_button(ui, "Отмена").clicked() {
                    self.new_open = false;
                }
            });
        });
        if !open {
            self.new_open = false;
        }
        if let Some(e) = error {
            self.notify(e, true);
        }
        if let Some(p) = created {
            self.new_open = false;
            let _ = self.cfg.save(); // запомнить шаблон и галочки
            let _ = actions::open_path(&p);
            self.notify(format!("Создан: {}", p.display()), false);
            self.rescan();
        }
    }

    /// Сообщение внизу панели: что сейчас делается и чем кончилось. Поверх списка — строки под курсором не прыгают
    fn toast_area(&mut self, ctx: &egui::Context) {
        if self.toast.as_ref().is_some_and(|t| t.at.elapsed().as_secs() >= if t.error { 8 } else { 4 }) {
            self.toast = None;
        }
        if self.toast.is_none() && self.jobs.is_empty() {
            return;
        }
        let panel = theme::panel(ctx);
        let mut close = false;
        #[allow(deprecated)]
        egui::Area::new(egui::Id::new("toast"))
            .order(egui::Order::Foreground)
            .constrain_to(panel)
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -14.0])
            .show(ctx, |ui| {
                let r = egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
                    ui.set_max_width((panel.width() - 48.0).min(520.0));
                    for j in &self.jobs {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0).color(theme::accent()));
                            ui.add(egui::Label::new(&j.label).truncate());
                        });
                    }
                    if let Some(t) = &self.toast {
                        ui.horizontal(|ui| {
                            let (icon, color) = if t.error { (theme::ic::WARN, theme::orange()) } else { (theme::ic::CHECK, theme::green()) };
                            ui.label(egui::RichText::new(icon).font(theme::icon_font(14.0)).color(color));
                            ui.add(egui::Label::new(&t.text).wrap());
                        });
                    }
                });
                close = r.response.interact(egui::Sense::click()).clicked();
            });
        if close {
            self.toast = None;
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}

impl VerstakApp {
    /// Содержимое панели: шапка и список или просмотр файла
    fn panel_ui(&mut self, ui: &mut egui::Ui, panel: egui::Rect) {
        let gutter = theme::GUTTER as i8;
        if self.viewer.is_some() {
            if self.key_left {
                self.request_leave(Leave::Step(-1));
            }
            if self.key_right {
                self.request_leave(Leave::Step(1));
            }
            if let Some(p) = self.viewer.as_ref().map(|v| v.path.clone()) {
                if self.keys.ctrl_enter {
                    self.run_act(Act::Open(p));
                } else if self.keys.shift_enter && crate::slicer::accepts(&p) {
                    self.run_act(Act::Slice(vec![p], None));
                }
            }
            egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(gutter)).show(ui, |ui| self.viewer_ui(ui));
        } else {
            let top = egui::Margin { left: gutter, right: gutter, top: gutter, bottom: 6 };
            egui::Panel::top("top").frame(egui::Frame::new().inner_margin(top)).show_separator_line(false).show(ui, |ui| self.header(ui));
            if self.tab == Tab::Projects && panel.width() >= 860.0 {
                egui::Panel::left("groups")
                    .resizable(true)
                    .default_size(220.0)
                    .show_separator_line(false)
                    .frame(egui::Frame::new().inner_margin(egui::Margin { left: gutter, ..Default::default() }))
                    .show(ui, |ui| self.side_panel(ui));
            }
            // снизу список не доходит до кромки панели на пиксель, чтобы её не закрыть
            let edge = egui::Margin { bottom: 1, ..Default::default() };
            egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(edge)).show(ui, |ui| match self.tab {
                Tab::Projects => self.home_ui(ui),
                Tab::Shelf => self.shelf_ui(ui),
                Tab::Clip => self.clip_ui(ui),
            });
        }
        // подсветка, пока над окном тащат файлы
        if ui.input(|i| !i.raw.hovered_files.is_empty()) {
            let r = panel.shrink(8.0);
            let cr = egui::CornerRadius::same(theme::R_CARD as u8);
            ui.painter().rect_filled(r, cr, theme::with_alpha(theme::cur().pane, 0.88));
            ui.painter().rect_stroke(r, cr, egui::Stroke::new(2.0, theme::accent()), egui::StrokeKind::Inside);
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "Отпусти — файлы лягут на полку", theme::semi(16.0), theme::text());
        }
    }
}

impl eframe::App for VerstakApp {
    /// Пока файл тащили в другую программу, отпускание кнопки мыши получила она — сообщаем о нём egui
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if std::mem::take(&mut self.release_mouse) {
            raw.events.push(egui::Event::PointerButton {
                pos: egui::pos2(-100.0, -100.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            raw.events.push(egui::Event::PointerGone);
        }
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.cfg.dock_right {
            [0.0, 0.0, 0.0, 0.0] // прозрачное окно: видно только язычок и панель
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        if self.cfg.dock_right {
            crate::platform::no_shadow(frame);
        }
        // результаты фонового сканирования
        if let Some(rx) = &self.scan_rx {
            match rx.try_recv() {
                Ok(scan) => {
                    (self.projects, self.groups, self.places) = (scan.projects, scan.groups, scan.places);
                    self.scan_cost = self.last_scan.map_or(Duration::ZERO, |t| t.elapsed());
                    self.have = home::kinds_present(self.projects.iter().chain(&self.places));
                    self.find_works();
                    self.scan_gen += 1;
                    self.scan_rx = None;
                    let c = ctx.clone();
                    self.index.refresh(&self.projects, self.pdf.as_ref(), move || c.request_repaint());
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(mpsc::TryRecvError::Disconnected) => self.scan_rx = None,
            }
        }
        self.poll_background(ctx);
        self.poll_watch(ctx);
        self.poll_jobs();
        if !self.jobs.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.hold_shutdown();
        // ---- фоновый режим: не даём случайно закрыть или свернуть
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.cfg.dock_right {
                self.drawer_close(ctx);
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }
        if self.cfg.dock_right && ctx.input(|i| i.viewport().minimized) == Some(true) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            self.drawer = Drawer::Closed;
            self.geom_dirty = true;
        }
        // глобальная клавиша
        let pressed = self.hotkey_flag.swap(0, Ordering::SeqCst);
        if pressed != 0 {
            let clip = self.clip_hotkey.map(|h| h.id()) == Some(pressed);
            if clip {
                self.show_clip(ctx);
            } else if self.cfg.dock_right {
                self.drawer_toggle(ctx);
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.focus_search = true;
            }
        }
        // ---- история буфера: раз в ~0.7 с смотрим, не скопировали ли что-то новое (и когда панель свёрнута)
        if self.cfg.clip_history && self.last_clip_poll.elapsed() > Duration::from_millis(700) {
            self.last_clip_poll = Instant::now();
            let seq = crate::platform::clip_seq();
            if seq != self.clip_seq {
                // пароли из менеджеров паролей не запоминаем; буфер занят другой программой — спросим в следующий раз
                let read = match (crate::platform::clip_private(), &mut self.clipboard) {
                    (Some(false), Some(cb)) => cb.get_text(),
                    (None, _) => Err(arboard::Error::ClipboardOccupied),
                    _ => Err(arboard::Error::ContentNotAvailable),
                };
                if let Ok(t) = &read {
                    crate::shelf::clip_push(&mut self.clips, t);
                }
                if !matches!(read, Err(arboard::Error::ClipboardOccupied)) {
                    self.clip_seq = seq;
                }
            }
        }
        if self.cfg.clip_history {
            ctx.request_repaint_after(Duration::from_millis(750));
        }
        // ---- файлы, которые тащат на окно (на язычок или на панель) — на полку
        let (hovering, dropped): (bool, Vec<PathBuf>) = ctx.input(|i| {
            (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect())
        });
        // то, что тащили отсюда же и не донесли, на полку не кладём
        let own = self.dragged_at.is_some_and(|t| t.elapsed() < Duration::from_millis(600));
        let (hovering, dropped) = if own { (false, Vec::new()) } else { (hovering, dropped) };
        if hovering {
            if self.cfg.dock_right && self.drawer == Drawer::Closed {
                self.drawer_open(ctx);
            }
            self.tab = Tab::Shelf;
        }
        if !dropped.is_empty() {
            let n = self.shelf.add(dropped);
            self.tab = Tab::Shelf;
            self.notify(format!("На полке +{n}"), false);
        }
        // упадём — сторож откроет Верстак таким же: с панелью, если с ней работали, или одним язычком
        crate::reopen::shown(ctx.input(|i| i.focused) && (!self.cfg.dock_right || self.drawer != Drawer::Closed));
        // повторный запуск Verstak.exe просит показать панель
        if self.drawer == Drawer::Closed {
            let req = crate::show_request_path();
            // первый кадр ставит окно на место, а размер экрана Windows сообщает не сразу: до этого панель не выдвинуть
            if req.exists() && self.mode_applied && (!self.cfg.dock_right || self.drawer_geo(ctx).is_some()) {
                let _ = std::fs::remove_file(&req);
                if self.cfg.dock_right {
                    self.drawer_open(ctx);
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(800));
            }
        }
        // ---- клавиши навигации забираем до того, как их увидит поле поиска
        let dialogs = self.dialog_open();
        // в редакторе (таблица, Word, текст) стрелки и Enter нужны самому редактору
        let editing = self.viewer.as_ref().is_some_and(|v| v.editable());
        let menu = egui::Popup::is_any_open(ctx);
        // в полях нового сниппета Enter — это «дальше» и «добавить», а не выбор строки
        let snippet = ctx.memory(|m| m.focused()).is_some_and(|f| shelf_ui::SNIPPET_FIELDS.map(egui::Id::unique).contains(&f));
        self.key_left = false;
        self.key_right = false;
        self.keys = Keys::default();
        if !dialogs && !menu && !snippet {
            ctx.input_mut(|i| {
                use egui::{Key, Modifiers};
                let k = &mut self.keys;
                k.ctrl_enter = i.consume_key(Modifiers::COMMAND, Key::Enter);
                if editing {
                    return;
                }
                k.shift_enter = i.consume_key(Modifiers::SHIFT, Key::Enter);
                if self.viewer.is_some() {
                    self.key_left = i.consume_key(Modifiers::NONE, Key::ArrowLeft);
                    self.key_right = i.consume_key(Modifiers::NONE, Key::ArrowRight);
                }
                k.expand = i.consume_key(Modifiers::ALT, Key::ArrowRight);
                k.down = i.consume_key(Modifiers::NONE, Key::ArrowDown);
                k.up = i.consume_key(Modifiers::NONE, Key::ArrowUp);
                k.enter = i.consume_key(Modifiers::NONE, Key::Enter);
                for (n, key) in [(1u8, Key::Num1), (2, Key::Num2), (3, Key::Num3), (4, Key::Num4)] {
                    if i.consume_key(Modifiers::ALT, key) {
                        k.alt = Some(n);
                    }
                }
            });
        }
        // горячие клавиши
        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            self.rescan();
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::N)) && !self.new_open {
            self.open_new_project(None);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) && self.viewer.is_some() {
            self.save_viewer();
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !settings_ui::recording_hotkey(ctx) && !menu {
            if self.help.is_open() {
                if let Some(crate::help::HelpAct::TourDone) = self.help.close() {
                    self.tour_done();
                }
            } else if self.github.open && !self.github.busy() {
                self.github.close();
            } else if self.usb.open && !self.usb.busy() {
                self.usb.close();
            } else if self.leave.is_some() || self.outdated.is_some() || self.new_file.is_some() || self.rename.is_some() {
                self.leave = None;
                self.outdated = None;
                self.new_file = None;
                self.rename = None;
            } else if self.settings_open {
                self.close_settings(ctx);
            } else if self.new_open {
                self.new_open = false;
            } else if typing && self.viewer.as_ref().is_some_and(|v| v.editable()) {
                // Esc в поле ввода только снимает фокус, следующий Esc — выход из просмотра
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            } else if self.viewer.is_some() {
                self.request_leave(Leave::Close);
            } else if !self.search.is_empty() {
                self.search.clear(); // первый Esc — очистить поиск, второй — спрятать
                self.sel = 0;
            } else if self.cfg.dock_right {
                self.drawer_close(ctx);
            }
        }

        if !self.mode_applied {
            self.apply_mode(ctx);
            self.mode_applied = true;
        }
        if self.cfg.dock_right {
            if self.open_on_start && self.drawer_geo(ctx).is_some() {
                self.open_on_start = false;
                self.drawer_open(ctx);
            }
            self.drawer_logic(ctx);
            self.draw_tab(ui);
            if self.drawer == Drawer::Closed {
                return; // свёрнуто: в окне только язычок
            }
            if ui.max_rect().width() < 200.0 {
                return; // открывается: окно ещё не раздвинулось до ширины панели
            }
        }
        // панель «плавает» со скруглёнными углами; обычное окно занято целиком
        let full = ui.max_rect();
        let (panel, radius) = if self.cfg.dock_right {
            (egui::Rect::from_min_max(full.min + egui::vec2(TAB_W, INSET), full.max - egui::Vec2::splat(INSET)), theme::R_PANEL)
        } else {
            (full, 0.0)
        };
        let active = ctx.input(|i| i.focused);
        if active && !self.active {
            theme::motion::set_calm(!crate::platform::animations()); // настройку Windows могли поменять, пока нас не было
        }
        self.active = active;
        // свет на фоне плывёт, только пока панелью пользуются: окно неактивно — стоит и он, и видеокарта
        let clock = theme::motion::tick(ctx, active && self.cfg.live_background && !theme::motion::calm());
        if clock.run {
            // чаще незачем: свет проходит пару точек в секунду, а процессор и батарея тратятся на каждый кадр
            ctx.request_repaint_after(Duration::from_millis(66));
        }
        let slip = ctx.animate_value_with_time(egui::Id::unique("slip"), theme::slip(self.scrolled, panel.height()), 0.15);
        let time = self.cfg.live_background.then_some(clock.t);
        let backdrop = theme::Backdrop::new(ctx, panel, self.cfg.opacity_pct as f32 / 100.0, time, slip);
        backdrop.paint(ui.painter(), radius);
        theme::set_backdrop(ctx, &backdrop);
        self.backdrop = Some(backdrop);
        theme::set_panel(ctx, panel);
        // открыт диалог — колесо листает его, а не список под ним
        let wheel = self.dialog_open().then(|| ctx.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta)));
        ui.scope_builder(egui::UiBuilder::new().max_rect(panel), |ui| {
            ui.set_clip_rect(panel);
            self.panel_ui(ui, panel);
        });
        if let Some(wheel) = wheel {
            ctx.input_mut(|i| i.smooth_scroll_delta = wheel);
        }
        if self.dialog_open() {
            // диалог открыт: список под ним приглушён и не ловит щелчки
            ui.interact(panel, ui.scope_id().with("dim"), egui::Sense::click_and_drag());
            ui.painter().rect_filled(panel, radius, theme::scrim());
        }
        self.new_project_window(ctx);
        self.settings_window(ctx);
        self.leave_window(ctx);
        self.outdated_window(ctx);
        self.new_file_window(ctx);
        self.rename_window(ctx);
        self.usb.poll();
        let root = self.cfg.projects_root.clone();
        self.github.ui(ctx, &root, &self.projects);
        if let Some((m, err)) = self.github.msg.take() {
            self.notify(m, err);
        }
        self.usb.lock = self.cfg.usb_lock.clone();
        if let Some((m, err)) = self.usb.ui(ctx, &root) {
            self.notify(m, err);
        }
        if let Some(h) = self.usb.new_lock.take() {
            self.cfg.usb_lock = h;
            match self.cfg.save() {
                Ok(()) => self.notify("Пароль Верстака задан: теперь без него проекты на флешку не выгрузить", false),
                Err(e) => self.notify(format!("Пароль не сохранился: {e}"), true),
            }
        }
        if std::mem::take(&mut self.usb.rescan) {
            self.rescan();
        }
        let found = self.scan_rx.is_none().then(|| self.projects.iter().filter(|p| !p.holds_projects).count());
        // пользовался Верстаком ещё до выбора занятий — один раз спросим, когда панель открыта и ничем не занята
        let shown = !self.cfg.dock_right || self.drawer == Drawer::Open;
        let idle = self.viewer.is_none() && self.search.is_empty() && !self.dialog_open();
        if self.cfg.welcome_seen && !self.cfg.work_asked && shown && idle && self.last_scan.is_some() && self.scan_rx.is_none() {
            self.help.ask_work();
        }
        let facts = crate::help::Facts { root: &self.cfg.projects_root, found, works: self.likely_works(), chosen: self.cfg.work.is_some() };
        for act in self.help.ui(ctx, &facts) {
            match act {
                crate::help::HelpAct::TourDone => self.tour_done(),
                crate::help::HelpAct::Work(works) => self.set_works(works),
                crate::help::HelpAct::PickFolder => self.pick_root(),
                crate::help::HelpAct::Folder(p) => self.set_root(p),
                crate::help::HelpAct::SetPassword => {
                    self.tour_done();
                    self.open_settings(Some(SetTab::Data));
                    self.lock_form = Some(settings_ui::LockForm::new(!self.cfg.usb_lock.is_empty()));
                }
            }
        }
        let was_ready = self.update.ready();
        if let Some((m, e)) = self.update.tick(self.cfg.check_updates) {
            self.notify(m, e);
        }
        if self.update.ready() && !was_ready {
            // установщик закроет Верстак в ту же секунду — не посреди работы
            if self.working().is_none() && !self.viewer_dirty() && !self.dialog_open() {
                self.do_leave(Leave::Update);
            } else {
                self.notify("Обновление скачано. Закончишь — нажми «Поставить обновление» над списком", false);
            }
        }
        self.toast_area(ctx);
    }
}
