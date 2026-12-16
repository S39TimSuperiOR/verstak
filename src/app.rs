//! Окно программы: пульт проектов, мастер нового проекта, настройки.

use crate::actions;
use crate::config::{self, Config};
use crate::project::{self, Meta, NewProject, Project, Status};
use crate::templates::{self, Template};
use crate::theme;
use crate::recent::Recent;
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use eframe::egui;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod settings_ui;
use settings_ui::SetTab;

#[derive(PartialEq, Clone, Copy)]
enum StatusFilter {
    Current, // всё, кроме архива
    All,
    Only(Status),
}

const TAB_W: f32 = 16.0;
const TAB_H: f32 = 84.0;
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

/// Быстрые фильтры по типу содержимого
const CATEGORIES: &[(&str, &[&str])] = &[
    ("Все", &[]),
    ("Код", &["ESP-IDF", "PlatformIO", "Arduino", "STM32Cube", "Make", "Rust", "Flutter"]),
    ("Платы", &["KiCad", "Sprint Layout", "Gerber", "Proteus"]),
    ("3D", &["3D"]),
    ("PDF", &["PDF"]),
    ("Corel", &["Corel"]),
    ("Фото · QR", &["Фото"]),
    ("Документы", &["Docs", "DWG"]),
];

/// Вкладки панели
#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Projects,
    Shelf,
    Clip,
}

#[derive(PartialEq, Clone, Copy)]
enum SortMode {
    Folders,
    Recent,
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
    Status(usize, Status),
    NewProject,
    /// Новый файл (таблица, документ, заметка) в папке проекта
    NewFile(PathBuf, crate::editors::NewKind),
    /// «Сохранить версию» на GitHub
    GitSave(PathBuf),
    Settings,
}

/// Что сделать после вопроса «сохранить правки?»
#[derive(Clone)]
enum Leave {
    Close,
    Step(i32),
    Act(Box<Act>),
    Quit,
}

struct Toast {
    text: String,
    error: bool,
    at: Instant,
}

type JobRx = Receiver<Result<Vec<PathBuf>, String>>;

pub struct VerstakApp {
    cfg: Config,
    templates: Vec<Template>,
    template_errors: Vec<String>,

    projects: Vec<Project>,
    groups: Vec<String>,
    scan_rx: Option<Receiver<(Vec<Project>, Vec<String>)>>,

    search: String,
    group_filter: Option<String>,
    status_filter: StatusFilter,

    new_open: bool,
    /// ждёт ответа «сохранить правки?»
    leave: Option<Leave>,
    /// окно «Новый файл»: папка проекта, тип, имя
    new_file: Option<(PathBuf, crate::editors::NewKind, String)>,
    /// окно «Переименовать»: новое имя
    rename: Option<String>,
    /// окно «Флешка»: выгрузка и загрузка проектов
    usb: crate::usb_ui::Usb,
    /// окно «GitHub»: версии и загрузка проектов
    github: crate::github_ui::GitHubUi,
    last_scan: Option<Instant>,
    np: NewProject,
    tpl_idx: usize,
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
    key_down: bool,
    key_up: bool,
    key_enter: bool,
    key_alt: Option<u8>,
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
    last_clip_poll: Instant,
    shelf_target: Option<PathBuf>,
    new_snip_key: String,
    new_snip_text: String,
    #[cfg_attr(not(windows), allow(dead_code))]
    drag_icon: Vec<u8>,
    quitting: bool,
    viewer: Option<crate::preview::Viewer>,
    ctx: Option<egui::Context>,
    siblings: Vec<PathBuf>,
    pdf: Option<crate::preview::PdfEngine>,
    gl: Option<Arc<eframe::glow::Context>>,
    width_override: Option<u32>,
    /// Идущие конвертации: (что делаем, канал с результатом)
    jobs: Vec<(String, JobRx)>,
    // ---- поиск по содержимому
    docs: Vec<crate::index::Doc>,
    index_rx: Option<Receiver<Vec<crate::index::Doc>>>,
    pdf_owner: std::collections::HashMap<PathBuf, String>,
    index_mem: usize,
    hits_key: (String, usize),
    hits: Vec<crate::index::Hit>,
    key_ctrl_enter: bool,
    key_left: bool,
    key_right: bool,
    category: usize,
    sort: SortMode,
    window: Option<crate::platform::WindowRef>,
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
    let acc = theme::accent();
    let img = image::RgbaImage::from_fn(48, 48, |x, y| {
        let (dx, dy) = (x as f32 - 23.5, y as f32 - 23.5);
        // скруглённый квадрат с диагональным градиентом
        let inside = dx.abs().max(dy.abs()) < 22.0 && (dx.abs() - 12.0).max(0.0).hypot((dy.abs() - 12.0).max(0.0)) < 10.0;
        if !inside {
            return image::Rgba([0, 0, 0, 0]);
        }
        let t = ((x + y) as f32 / 94.0).clamp(0.0, 1.0);
        let c = theme::lerp(acc.a, acc.b, t);
        image::Rgba([c.r(), c.g(), c.b(), 235])
    });
    let mut buf = std::io::Cursor::new(Vec::new());
    let _ = img.write_to(&mut buf, image::ImageFormat::Png);
    buf.into_inner()
}

fn human_size(b: u64) -> String {
    const K: f64 = 1024.0;
    let b = b as f64;
    if b < K { format!("{b:.0} Б") }
    else if b < K * K { format!("{:.0} КБ", b / K) }
    else if b < K * K * K { format!("{:.1} МБ", b / K / K) }
    else { format!("{:.1} ГБ", b / K / K / K) }
}

trait TapSort {
    fn tap_sort(self, projects: &[Project], mode: SortMode) -> Vec<usize>;
}
impl TapSort for Vec<usize> {
    fn tap_sort(mut self, projects: &[Project], mode: SortMode) -> Vec<usize> {
        match mode {
            SortMode::Recent => self.sort_by_key(|&i| std::cmp::Reverse(projects[i].modified)),
            SortMode::Folders => self.sort_by(|&a, &b| {
                let (pa, pb) = (&projects[a], &projects[b]);
                pa.group.cmp(&pb.group).then_with(|| pa.rel.to_lowercase().cmp(&pb.rel.to_lowercase()))
            }),
        }
        self
    }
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

impl VerstakApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cfg = Config::load();
        theme::set_accent(&cfg.accent);
        theme::setup_style(&cc.egui_ctx);
        use raw_window_handle::HasWindowHandle;
        let window = cc.window_handle().ok().map(|h| crate::platform::WindowRef(h.as_raw()));
        let tdir = config::templates_dir();
        let _ = templates::install_builtin(&tdir);
        let (templates, template_errors) = templates::load_all(&tdir);
        let mut app = Self {
            settings_draft: cfg.clone(),
            settings_root_text: cfg.projects_root.display().to_string(),
            cfg,
            templates,
            template_errors,
            projects: Vec::new(),
            groups: Vec::new(),
            scan_rx: None,
            search: String::new(),
            group_filter: None,
            status_filter: StatusFilter::Current,
            new_open: false,
            leave: None,
            new_file: None,
            rename: None,
            usb: Default::default(),
            github: Default::default(),
            last_scan: None,
            np: NewProject { date_prefix: true, ..Default::default() },
            tpl_idx: 0,
            focus_name: false,
            settings_open: false,
            toast: None,
            drawer: Drawer::Closed,
            recent: Recent::load(),
            sel: 0,
            nav_len: 0,
            key_down: false,
            key_up: false,
            key_enter: false,
            key_alt: None,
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
            last_clip_poll: Instant::now(),
            shelf_target: None,
            new_snip_key: String::new(),
            new_snip_text: String::new(),
            drag_icon: drag_icon_png(),
            quitting: false,
            viewer: None,
            ctx: Some(cc.egui_ctx.clone()),
            siblings: Vec::new(),
            pdf: Some(crate::preview::PdfEngine::start(&cc.egui_ctx)),
            gl: cc.gl.clone(),
            width_override: None,
            jobs: Vec::new(),
            docs: Vec::new(),
            index_rx: None,
            pdf_owner: std::collections::HashMap::new(),
            index_mem: 0,
            hits_key: (String::new(), 0),
            hits: Vec::new(),
            key_ctrl_enter: false,
            key_left: false,
            key_right: false,
            category: 0,
            sort: SortMode::Folders,
            window,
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
        // новый компьютер: стандартную папку проектов просто создаём
        if !app.cfg.projects_root.exists() && app.cfg.projects_root == Config::default().projects_root {
            let _ = std::fs::create_dir_all(&app.cfg.projects_root);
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
        app.apply_effect();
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
        // прошлый запуск упал — скажем, где журнал (один раз)
        let crash = crate::crash_log_path();
        let seen = config::app_dir().join("crash.seen");
        if let (Some(c), s) = (crate::safe::mtime(&crash), crate::safe::mtime(&seen)) {
            if s.is_none_or(|s| s < c) {
                app.notify(format!("Прошлый запуск завершился с ошибкой. Журнал: {}", crash.display()), true);
                let _ = std::fs::write(&seen, b"");
            }
        }
        app.rescan();
        app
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
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
                self.notify("Сохранено · прежняя версия — в резервных копиях (Настройки → Резервные копии)", false);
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
        let ctx = ui.ctx().clone();
        let Some(v) = &self.viewer else { return };
        let path = v.path.clone();
        let kind = v.kind;
        let info = v.info();
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let list: Vec<&PathBuf> = self.siblings.iter().filter(|p| crate::preview::kind_of(p).is_some()).collect();
        let pos = list.iter().position(|p| **p == path).map(|i| format!("{} / {}", i + 1, list.len()));
        let mut close = false;
        let mut step = 0;
        let mut wide = false;
        let mut save = false;
        let mut rename = false;
        let editable = v.editable();
        let dirty = v.dirty();
        let mut act: Option<Act> = None;
        ui.horizontal_wrapped(|ui| {
            if theme::ghost_button(ui, "‹ Назад").on_hover_text("Esc").clicked() {
                close = true;
            }
            if list.len() > 1 {
                if theme::ghost_button(ui, "←").on_hover_text("Предыдущий файл").clicked() {
                    step = -1;
                }
                if theme::ghost_button(ui, "→").on_hover_text("Следующий файл").clicked() {
                    step = 1;
                }
            }
            if theme::primary_button(ui, "Открыть").on_hover_text("В программе по умолчанию (Ctrl+Enter)").clicked() {
                act = Some(Act::Open(path.clone()));
            }
            if theme::ghost_button(ui, "В папке").clicked() {
                act = Some(Act::Reveal(path.clone()));
            }
            if editable {
                if dirty && theme::primary_button(ui, "Сохранить").on_hover_text("Ctrl+S · прежняя версия уходит в резервные копии").clicked() {
                    save = true;
                }
                if theme::ghost_button(ui, "Переименовать").clicked() {
                    rename = true;
                }
            }
            if kind == crate::preview::Kind::Text && theme::ghost_button(ui, "VS Code").clicked() {
                act = Some(Act::Editor(path.clone()));
            }
            let opts = crate::convert::options_for(&path);
            if !opts.is_empty() {
                ui.menu_button("Конвертировать", |ui| {
                    for c in opts {
                        if ui.button(c.label()).clicked() {
                            act = Some(Act::Convert(c, vec![path.clone()]));
                            ui.close();
                        }
                    }
                });
            }
            if self.cfg.dock_right {
                let label = if self.width_override.is_some() { "Уже" } else { "Шире" };
                if theme::ghost_button(ui, label).on_hover_text("Временно растянуть панель на пол-экрана").clicked() {
                    wide = true;
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let kind_label = match kind {
                crate::preview::Kind::Pdf => "PDF",
                crate::preview::Kind::Model => "3D",
                crate::preview::Kind::Image => "Фото",
                crate::preview::Kind::Pcb => "KiCad",
                crate::preview::Kind::Table => "Excel",
                crate::preview::Kind::Doc => "Word",
                crate::preview::Kind::Text => "Текст",
            };
            let col_key = match kind {
                crate::preview::Kind::Table | crate::preview::Kind::Doc => "Docs",
                crate::preview::Kind::Text => "Код",
                _ => kind_label,
            };
            theme::pill(ui, kind_label, theme::kind_color(col_key));
            ui.add(egui::Label::new(egui::RichText::new(&name).font(egui::FontId::new(15.0, theme::semibold())).color(theme::TEXT)).truncate());
        });
        let mut sub = info;
        if let Some(p) = pos {
            sub = format!("{p}  ·  {sub}");
        }
        ui.label(egui::RichText::new(sub).small().color(theme::TEXT_2));
        if !matches!(kind, crate::preview::Kind::Model | crate::preview::Kind::Pcb | crate::preview::Kind::Table) {
            ui.horizontal(|ui| {
                if let Some(v) = &mut self.viewer {
                    if theme::chip(ui, "−", false).clicked() {
                        v.zoom = (v.zoom / 1.25).max(0.4);
                    }
                    ui.label(egui::RichText::new(format!("{:.0}%", v.zoom * 100.0)).small().color(theme::TEXT_2));
                    if theme::chip(ui, "+", false).clicked() {
                        v.zoom = (v.zoom * 1.25).min(5.0);
                    }
                    // Ctrl+колесо — масштаб
                    let z = ui.input(|i| if i.modifiers.command { i.zoom_delta() } else { 1.0 });
                    if z != 1.0 {
                        v.zoom = (v.zoom * z).clamp(0.4, 5.0);
                    }
                }
            });
        }
        ui.add_space(6.0);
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
        if let Some(a) = act {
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
                let _ = tx.send(crate::convert::run(&conv, &files));
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            });
            rx
        };
        self.notify(format!("{label}…"), false);
        self.jobs.push((label, rx));
    }

    fn poll_jobs(&mut self) {
        let mut done = Vec::new();
        self.jobs.retain(|(label, rx)| match rx.try_recv() {
            Ok(r) => {
                done.push((label.clone(), r));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => {
                done.push((label.clone(), Err("конвертация прервалась".into())));
                false
            }
        });
        for (label, r) in done {
            match r {
                Ok(files) => {
                    let where_ = files.first().and_then(|f| f.parent()).and_then(|d| d.file_name()).map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                    let n = self.shelf.add(files.clone());
                    self.notify(format!("Готово: {} файл(ов) в «{where_}», на полке +{n}", files.len()), false);
                    self.rescan();
                }
                Err(e) => self.notify(format!("{label}: {e}"), true),
            }
        }
    }

    /// Меню по правому клику на файле: в папке + доступные конвертации
    fn file_menu(resp: &egui::Response, path: &std::path::Path, acts: &mut Vec<Act>) {
        resp.context_menu(|ui| {
            if ui.button("Показать в папке").clicked() {
                acts.push(Act::Reveal(path.to_path_buf()));
                ui.close();
            }
            if ui.button("Открыть в программе").clicked() {
                acts.push(Act::Open(path.to_path_buf()));
                ui.close();
            }
            let opts = crate::convert::options_for(path);
            if !opts.is_empty() {
                ui.separator();
                ui.label(egui::RichText::new("Конвертировать").small().color(theme::TEXT_2));
                for c in opts {
                    if ui.button(c.label()).clicked() {
                        acts.push(Act::Convert(c, vec![path.to_path_buf()]));
                        ui.close();
                    }
                }
            }
        });
    }

    /// Перестроить индекс содержимого (после каждого сканирования проектов)
    fn start_indexing(&mut self) {
        self.docs.clear();
        self.index_mem = 0;
        self.hits_key = (String::new(), usize::MAX);
        self.pdf_owner.clear();
        let projects: Vec<(PathBuf, String)> = self.projects.iter().map(|p| (p.path.clone(), p.name.clone())).collect();
        // PDF — в поток PDFium (он же рисует просмотр, но просмотр у него в приоритете)
        if let Some(pdf) = &self.pdf {
            for p in &self.projects {
                for f in p.files.iter().filter(|f| f.kind == "PDF") {
                    if self.pdf_owner.insert(f.path.clone(), p.name.clone()).is_none() {
                        pdf.extract(f.path.clone());
                    }
                }
            }
        }
        // текст и исходники — отдельным потоком, пачками
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            for (root, name) in projects {
                let mut batch = Vec::new();
                for f in crate::index::text_files(&root, 3000) {
                    if let Some(t) = crate::index::read_text(&f) {
                        batch.push(crate::index::Doc::new(f, name.clone(), None, t));
                    }
                    if batch.len() >= 200 && tx.send(std::mem::take(&mut batch)).is_err() {
                        return; // начали новое индексирование — этот поток больше не нужен
                    }
                }
                if !batch.is_empty() && tx.send(batch).is_err() {
                    return;
                }
                if let Some(c) = &ctx {
                    c.request_repaint();
                }
            }
        });
        self.index_rx = Some(rx);
    }

    /// Ограничение памяти под индекс (~300 МБ текста)
    fn add_docs(&mut self, docs: Vec<crate::index::Doc>) {
        for d in docs {
            if self.index_mem > 300 * 1024 * 1024 {
                break;
            }
            self.index_mem += d.size();
            self.docs.push(d);
        }
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.index_rx {
            let mut got = Vec::new();
            loop {
                match rx.try_recv() {
                    Ok(b) => got.push(b),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.index_rx = None;
                        break;
                    }
                }
            }
            for b in got {
                self.add_docs(b);
            }
            if self.index_rx.is_some() {
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }
        let mut resps = Vec::new();
        if let Some(pdf) = &self.pdf {
            while let Some(r) = pdf.try_recv() {
                resps.push(r);
            }
        }
        for r in resps {
            match r {
                crate::preview::PdfResp::Text { path, pages } => {
                    if let Some(project) = self.pdf_owner.remove(&path) {
                        let docs = pages
                            .into_iter()
                            .enumerate()
                            .filter(|(_, t)| !t.trim().is_empty())
                            .map(|(i, t)| crate::index::Doc::new(path.clone(), project.clone(), Some(i), t))
                            .collect();
                        self.add_docs(docs);
                    }
                }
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
                actions::open_path(&p)
            }
            Act::Editor(p) => {
                self.recent.push(&p);
                actions::open_in_editor(&self.cfg.editor_cmd, &p)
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
                actions::open_in_editor_at(&self.cfg.editor_cmd, &p, line)
            }
            Act::Convert(conv, files) => {
                self.start_convert(conv, files);
                Ok(())
            }
            Act::GitSave(dir) => {
                self.github.open_save(dir);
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
            Act::Settings => {
                self.open_settings(Some(SetTab::Main));
                Ok(())
            }
        };
        if let Err(e) = res {
            self.notify(e, true);
        }
    }

    /// Стекло Windows (размытие/акрил/Mica) под прозрачными частями окна
    fn apply_effect(&mut self) {
        if let Some(w) = self.window {
            if let Err(e) = crate::platform::apply_effect(w, &self.cfg.effect) {
                if self.cfg.effect != "none" && cfg!(windows) {
                    self.notify(format!("Эффект «{}» не поддерживается этой Windows: {e}", self.cfg.effect), true);
                }
            }
        }
    }

    fn notify(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast { text: text.into(), error, at: Instant::now() });
    }

    /// Сканирование в фоне, чтобы окно не подвисало на больших папках.
    fn rescan(&mut self) {
        let root = self.cfg.projects_root.clone();
        self.last_scan = Some(Instant::now());
        self.github.refresh(&root, true);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let projects = project::scan(&root, 4);
            let groups = project::list_groups(&root);
            let _ = tx.send((projects, groups));
        });
        self.scan_rx = Some(rx);
    }

    fn reload_templates(&mut self) {
        let (t, e) = templates::load_all(&config::templates_dir());
        self.templates = t;
        self.template_errors = e;
        if self.tpl_idx >= self.templates.len() {
            self.tpl_idx = 0;
        }
    }

    fn visible(&self) -> Vec<usize> {
        let q = self.search.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        self.projects
            .iter()
            .enumerate()
            .filter(|(_, p)| match &self.group_filter {
                Some(g) => &p.group == g,
                None => true,
            })
            .filter(|(_, p)| match self.status_filter {
                StatusFilter::Current => p.meta.status != Status::Archive,
                StatusFilter::All => true,
                StatusFilter::Only(s) => p.meta.status == s,
            })
            .filter(|(_, p)| {
                let cat = CATEGORIES[self.category.min(CATEGORIES.len() - 1)].1;
                cat.is_empty() || p.kinds.iter().any(|k| cat.contains(k))
            })
            .filter(|(_, p)| {
                if words.is_empty() {
                    return true;
                }
                // ищем и по именам файлов внутри: «stl», «qr», «корпус»…
                let mut hay = format!(
                    "{} {} {} {} {}",
                    p.name, p.rel, p.kinds.join(" "), p.meta.client, p.meta.mcu
                );
                for f in &p.files {
                    hay.push(' ');
                    hay.push_str(&f.rel);
                }
                let hay = hay.to_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .map(|(i, _)| i)
            .collect::<Vec<_>>()
            .tap_sort(&self.projects, self.sort)
    }

    fn set_status(&mut self, idx: usize, status: Status) {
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

    fn top_bar(&mut self, ui: &mut egui::Ui, compact: bool) {
        // узкая панель: кнопки уходят во вторую строку, иначе налезают на название
        let two_rows = ui.available_width() < 590.0;
        let secondary = |this: &mut Self, ui: &mut egui::Ui| {
            let usb_label = match this.usb.fraction() {
                Some(f) => format!("Флешка {:.0}%", f * 100.0),
                None => "Флешка".to_string(),
            };
            // в строке справа налево кнопки рисуются в обратном порядке
            let order: [u8; 3] = if two_rows { [0, 1, 2] } else { [2, 1, 0] };
            for b in order {
                match b {
                    0 => {
                        if theme::ghost_button(ui, "GitHub").on_hover_text("Версии проектов и загрузка на GitHub (приватно)").clicked() {
                            this.github.show();
                        }
                    }
                    1 => {
                        if theme::ghost_button(ui, "Настройки").on_hover_text("Папка проектов, цвет, клавиши, автозапуск").clicked() {
                            this.open_settings(None);
                        }
                    }
                    _ => {
                        if theme::ghost_button(ui, &usb_label).on_hover_text("Выгрузить все проекты на флешку с паролем или загрузить обратно").clicked() {
                            this.usb.show(false);
                        }
                    }
                }
            }
        };
        // строка 1: название и кнопки
        ui.horizontal(|ui| {
            theme::logo(ui);
            ui.heading("Верстак");
            if theme::ghost_button(ui, "?").on_hover_text("Что умеет Верстак и все клавиши").clicked() {
                self.help.show_features();
            }
            if self.scan_rx.is_some() || !self.jobs.is_empty() {
                ui.spinner();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::primary_button(ui, "+ Проект").on_hover_text("Новый проект по шаблону (Ctrl+N)").clicked() {
                    self.open_new_project(None);
                }
                if !two_rows {
                    secondary(self, ui);
                }
            });
        });
        if two_rows {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| secondary(self, ui));
        }
        // вышла новая версия — отдельной строкой, чтобы не теснить кнопки
        if let Some(rel) = self.update.available.clone() {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let label = if self.update.downloading() { "Скачиваю обновление…".to_string() } else { format!("Обновить до {}", rel.version) };
                if theme::chip(ui, &label, true).on_hover_text("Скачать и поставить новую версию с GitHub. Настройки и проекты сохранятся").clicked() {
                    if let Some((m, e)) = self.update.install() {
                        self.notify(m, e);
                    }
                }
                if ui.add(egui::Button::new(egui::RichText::new("Что нового").size(12.0).color(theme::TEXT_2)).frame(false)).clicked() {
                    let _ = actions::open_path(std::path::Path::new(&rel.page));
                }
            });
        }
        ui.add_space(4.0);
        // строка 2: поиск во всю ширину (ищет и по именам файлов)
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Поиск: проект, папка, файл…  (Ctrl+F)")
                .margin(egui::vec2(10.0, 6.0))
                .desired_width(f32::INFINITY),
        );
        if self.focus_search || ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
            search.request_focus();
            self.focus_search = false;
        }
        if search.changed() {
            self.sel = 0; // новый запрос — выбор с первого результата
        }
        // строка 3: фильтры (в просмотре не нужны)
        if self.viewer.is_some() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("status_filter")
                .width(110.0)
                .selected_text(match self.status_filter {
                    StatusFilter::Current => "Текущие".to_string(),
                    StatusFilter::All => "Все".to_string(),
                    StatusFilter::Only(s) => s.label().to_string(),
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.status_filter, StatusFilter::Current, "Текущие (без архива)");
                    ui.selectable_value(&mut self.status_filter, StatusFilter::All, "Все, с архивом");
                    for s in Status::ALL {
                        ui.selectable_value(&mut self.status_filter, StatusFilter::Only(s), s.label());
                    }
                });
            egui::ComboBox::from_id_salt("sort")
                .width(100.0)
                .selected_text(if self.sort == SortMode::Folders { "По папкам" } else { "Недавние" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.sort, SortMode::Folders, "По папкам");
                    ui.selectable_value(&mut self.sort, SortMode::Recent, "Недавние");
                });
            if compact {
                // в узком окне вместо боковой панели — выпадающий список папок
                let cur = self.group_filter.clone().unwrap_or_else(|| "Все папки".into());
                egui::ComboBox::from_id_salt("group_filter").width(130.0).selected_text(cur).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.group_filter, None, "Все папки");
                    for g in self.groups.clone() {
                        let n = self.projects.iter().filter(|p| p.group == g).count();
                        let label = if n > 0 { format!("{g}  ({n})") } else { g.clone() };
                        ui.selectable_value(&mut self.group_filter, Some(g), label);
                    }
                });
            }
        });
    }

    fn tabs_row(&mut self, ui: &mut egui::Ui) {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let shelf = format!("Полка  {}", self.shelf.items.len());
            let clip = format!("Буфер  {}", self.clips.len());
            for (t, label) in [(Tab::Projects, "Проекты"), (Tab::Shelf, shelf.as_str()), (Tab::Clip, clip.as_str())] {
                if theme::chip(ui, label, self.tab == t).clicked() {
                    self.tab = t;
                    self.sel = 0;
                }
            }
        });
    }

    fn chips_row(&mut self, ui: &mut egui::Ui) {
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (i, (name, kinds)) in CATEGORIES.iter().enumerate() {
                let n = if kinds.is_empty() {
                    self.projects.len()
                } else {
                    self.projects.iter().filter(|p| p.kinds.iter().any(|k| kinds.contains(k))).count()
                };
                if n == 0 && i != 0 {
                    continue;
                }
                if theme::chip(ui, &format!("{name}  {n}"), self.category == i).clicked() {
                    self.category = i;
                }
            }
        });
    }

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
        // кнопки «Обновить» нет: список освежается сам, когда панель выезжает (и по F5)
        if self.last_scan.is_none_or(|t| t.elapsed().as_secs() > 20) && self.scan_rx.is_none() {
            self.rescan();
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

    /// Каждый кадр: анимация выезда/заезда и свёрнутое состояние (только язычок).
    fn drawer_logic(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand as Cmd;
        let Some(g) = self.drawer_geo(ctx) else {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        let t = (self.anim_start.elapsed().as_secs_f32() / ANIM_SECS).min(1.0);
        let ease = 1.0 - (1.0 - t).powi(3); // плавное замедление в конце
        match self.drawer {
            Drawer::Closed => {
                if self.geom_dirty {
                    ctx.send_viewport_cmd(Cmd::Decorations(false));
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
                let busy = self.new_open || self.settings_open || self.help.is_open() || self.usb.open || self.github.open || self.leave.is_some();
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

    /// Язычок: в свёрнутом виде — всё окно, в раскрытом — на левой кромке панели.
    /// Графитовая «капсула» с тонким шевроном, при наведении — синяя.
    fn draw_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        // окно уже сжато до язычка — язычок на всё окно. Сразу после заезда панели окно ещё
        // во всю высоту экрана: тогда рисуем язычок на его месте, иначе на кадр мелькает полоса
        let rect = if self.drawer == Drawer::Closed && full.height() <= TAB_H + 2.0 {
            full
        } else {
            let top = self
                .drawer_geo(&ctx)
                .map(|g| g.tab_top - g.area.top())
                .unwrap_or(full.top());
            egui::Rect::from_min_size(egui::pos2(full.left(), full.top() + top), egui::vec2(TAB_W, TAB_H))
        };
        let resp = ui
            .interact(rect, ui.scope_id().with("drawer_tab"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hover = ctx.animate_bool(resp.id, resp.hovered());
        let pointing_left = matches!(self.drawer, Drawer::Closed | Drawer::Closing);
        theme::paint_tab(ui.painter(), rect, hover, pointing_left);
        if resp.clicked() {
            self.drawer_toggle(&ctx);
        }
        if resp.secondary_clicked() {
            // правый клик: открыть панель с настройками (там же «Выйти»)
            self.drawer_open(&ctx);
            self.open_settings(None);
        }
    }

    /// Переключение между выдвижной панелью и обычным окном (из настроек).
    fn apply_mode(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand as Cmd;
        if let Some(w) = self.window {
            crate::platform::set_plain_frame(w, self.cfg.dock_right);
        }
        if self.cfg.dock_right {
            ctx.send_viewport_cmd(Cmd::Resizable(false));
            self.drawer = Drawer::Closed;
            self.geom_dirty = true;
        } else {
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
            date_prefix: true,
            group: group.or_else(|| self.group_filter.clone()).unwrap_or_default(),
            ..Default::default()
        };
        self.new_open = true;
        self.focus_name = true;
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.label(egui::RichText::new("Папки").strong());
        ui.add_space(4.0);
        let total = self.projects.len();
        if ui
            .selectable_label(self.group_filter.is_none(), format!("Все проекты  ({total})"))
            .clicked()
        {
            self.group_filter = None;
        }
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let groups = self.groups.clone();
            for g in groups {
                let n = self.projects.iter().filter(|p| p.group == g).count();
                let selected = self.group_filter.as_deref() == Some(g.as_str());
                let label = if n > 0 { format!("{g}  ({n})") } else { g.clone() };
                let resp = ui.selectable_label(selected, label);
                if resp.clicked() {
                    self.group_filter = if selected { None } else { Some(g.clone()) };
                }
                resp.context_menu(|ui| {
                    if ui.button("Новый проект здесь").clicked() {
                        self.open_new_project(Some(g.clone()));
                        ui.close();
                    }
                    if ui.button("Открыть папку").clicked() {
                        let _ = actions::open_path(&self.cfg.projects_root.join(&g));
                        ui.close();
                    }
                });
            }
        });
    }

    /// Совпадения по файлам внутри проектов (для поиска «как в Spotlight»)
    fn file_matches(&self, limit: usize) -> Vec<(usize, usize)> {
        let q = self.search.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let cat = CATEGORIES[self.category.min(CATEGORIES.len() - 1)].1;
        let mut out = Vec::new();
        for (pi, p) in self.projects.iter().enumerate() {
            if let Some(g) = &self.group_filter {
                if &p.group != g {
                    continue;
                }
            }
            for (fi, f) in p.files.iter().enumerate() {
                if !cat.is_empty() && !cat.contains(&f.kind) {
                    continue;
                }
                let name = f.rel.to_lowercase();
                if words.iter().all(|w| name.contains(w)) {
                    out.push((pi, fi));
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
        }
        out
    }

    fn section_title(ui: &mut egui::Ui, text: &str) {
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(text)
                .font(egui::FontId::new(11.5, theme::semibold()))
                .color(theme::TEXT_2),
        );
        ui.add_space(2.0);
    }

    fn project_list(&mut self, ui: &mut egui::Ui) {
        if self.scan_rx.is_some() && self.projects.is_empty() {
            ui.centered_and_justified(|ui| ui.label(egui::RichText::new("Ищу проекты…").color(theme::TEXT_2)));
            return;
        }
        // навигация с клавиатуры (клавиши собраны в ui() до полей ввода)
        if self.nav_len > 0 {
            if self.key_down {
                self.sel = (self.sel + 1).min(self.nav_len - 1);
                self.scroll_to_sel = true;
            }
            if self.key_up {
                self.sel = self.sel.saturating_sub(1);
                self.scroll_to_sel = true;
            }
        }
        let searching = !self.search.trim().is_empty();
        let vis = self.visible();
        let files = self.file_matches(12);
        // поиск по содержимому — пересчитываем, только когда поменялся запрос или вырос индекс
        let key = (self.search.trim().to_lowercase(), self.docs.len());
        if key != self.hits_key {
            self.hits = if key.0.chars().count() >= 3 { crate::index::search(&self.docs, &key.0, 15) } else { Vec::new() };
            self.hits_key = key;
        }
        let content: Vec<&crate::index::Hit> = self.hits.iter().collect();
        let pinned_set: Vec<PathBuf> = self.cfg.pinned.clone();
        let recent: Vec<PathBuf> = if searching {
            Vec::new()
        } else {
            self.recent.existing(6).iter().map(|r| r.path.clone()).collect()
        };

        let mut nav: usize = 0; // счётчик пунктов для навигации стрелками
        let mut acts: Vec<Act> = Vec::new();
        let enter = self.key_enter;
        let ctrl_enter = self.key_ctrl_enter;
        let alt = self.key_alt;
        let sel = self.sel;
        let mut scroll_rect: Option<egui::Rect> = None;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // --- недавние (когда поиск пуст)
            if !recent.is_empty() {
                Self::section_title(ui, "НЕДАВНИЕ");
                for path in &recent {
                    let i = nav;
                    nav += 1;
                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let kind = if path.is_dir() {
                        "Папка"
                    } else {
                        project::file_kind(&name).unwrap_or("Файл")
                    };
                    let parent = path
                        .parent()
                        .and_then(|p| p.strip_prefix(&self.cfg.projects_root).ok())
                        .map(|p| p.to_string_lossy().replace('\\', " / "))
                        .unwrap_or_default();
                    let r = theme::file_row(ui, kind, &name, &parent, i == sel).on_hover_text(path.display().to_string());
                    if i == sel && ctrl_enter {
                        acts.push(Act::Open(path.clone()));
                    } else if r.clicked() || (i == sel && enter) {
                        acts.push(Act::Preview(path.clone(), recent.clone()));
                    }
                    Self::file_menu(&r, path, &mut acts);
                    if i == sel {
                        scroll_rect = Some(r.rect);
                    }
                }
            }
            // --- файлы, найденные поиском
            if !files.is_empty() {
                Self::section_title(ui, "ФАЙЛЫ");
                for &(pi, fi) in &files {
                    let p = &self.projects[pi];
                    let f = &p.files[fi];
                    let i = nav;
                    nav += 1;
                    let r = theme::file_row(ui, f.kind, &f.rel, &p.name, i == sel)
                        .on_hover_text("Enter — просмотр, Ctrl+Enter — открыть в программе, правый клик — меню");
                    if i == sel && ctrl_enter {
                        acts.push(Act::Open(f.path.clone()));
                    } else if r.clicked() || (i == sel && enter) {
                        let sib = p.files.iter().map(|f| f.path.clone()).collect();
                        acts.push(Act::Preview(f.path.clone(), sib));
                    }
                    Self::file_menu(&r, &f.path, &mut acts);
                    if i == sel {
                        scroll_rect = Some(r.rect);
                    }
                }
            }
            // --- совпадения внутри PDF и исходников
            if !content.is_empty() {
                Self::section_title(ui, &format!("ВНУТРИ ФАЙЛОВ · {}", content.len()));
                for h in &content {
                    let d = &self.docs[h.doc];
                    let i = nav;
                    nav += 1;
                    let name = d.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let office = crate::index::is_office(&name);
                    let (kind, title) = match (d.page, h.line) {
                        (Some(pg), _) => ("PDF", format!("{name} — стр. {}", pg + 1)),
                        _ if office => ("Docs", name.clone()),
                        (None, Some(l)) => ("Код", format!("{name} : {l}")),
                        _ => ("Файл", name.clone()),
                    };
                    let r = theme::file_row(ui, kind, &title, &d.project, i == sel).on_hover_text(d.path.display().to_string());
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        ui.add(egui::Label::new(egui::RichText::new(&h.snippet).small().color(theme::TEXT_2)).truncate());
                    });
                    if r.clicked() || (i == sel && enter) {
                        let office = d.path.file_name().map(|n| crate::index::is_office(&n.to_string_lossy())).unwrap_or(false);
                        acts.push(match (d.page, h.line) {
                            (Some(pg), _) => Act::PreviewPage(d.path.clone(), pg),
                            _ if office => Act::Preview(d.path.clone(), Vec::new()),
                            (None, Some(l)) => Act::EditorAt(d.path.clone(), l),
                            _ => Act::Open(d.path.clone()),
                        });
                    }
                    Self::file_menu(&r, &d.path, &mut acts);
                    if i == sel {
                        scroll_rect = Some(r.rect);
                    }
                }
            }
            if searching {
                let pdfs = self.docs.iter().filter(|d| d.page == Some(0)).count();
                let busy = self.index_rx.is_some() || !self.pdf_owner.is_empty();
                ui.label(
                    egui::RichText::new(format!(
                        "Поиск по содержимому: {} документов{}{}",
                        self.docs.len(),
                        if pdfs > 0 { format!(" (из них {pdfs} PDF)") } else { String::new() },
                        if busy { format!(" · индексирую… осталось PDF: {}", self.pdf_owner.len()) } else { String::new() }
                    ))
                    .small()
                    .color(theme::TEXT_2),
                );
            }
            if self.projects.is_empty() && !searching && self.scan_rx.is_none() {
                // пустая папка проектов (новый компьютер): объясняем, что делать
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new("Здесь появятся твои проекты").size(17.0).family(theme::semibold()).color(theme::TEXT));
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "Верстак показывает папки из {}.\nСоздай первый проект или перенеси туда свои папки — они появятся сами.",
                                self.cfg.projects_root.display()
                            ))
                            .color(theme::TEXT_2),
                        )
                        .wrap(),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        if theme::primary_button(ui, "+ Новый проект").clicked() {
                            acts.push(Act::NewProject);
                        }
                        if theme::ghost_button(ui, "Открыть папку").clicked() {
                            let _ = std::fs::create_dir_all(&self.cfg.projects_root);
                            acts.push(Act::Open(self.cfg.projects_root.clone()));
                        }
                        if theme::ghost_button(ui, "Другая папка…").clicked() {
                            acts.push(Act::Settings);
                        }
                    });
                });
            } else if vis.is_empty() && files.is_empty() && content.is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new("Ничего не найдено").color(theme::TEXT_2));
                    ui.add_space(6.0);
                    if theme::ghost_button(ui, "Создать новый проект").clicked() {
                        acts.push(Act::NewProject);
                    }
                });
            }

            // --- закреплённые и остальные проекты
            let (pinned, rest): (Vec<usize>, Vec<usize>) = if searching {
                (Vec::new(), vis.clone())
            } else {
                vis.iter().partition(|&&i| pinned_set.contains(&self.projects[i].path))
            };
            if !pinned.is_empty() {
                Self::section_title(ui, "ЗАКРЕПЛЁННЫЕ");
                for &idx in &pinned {
                    let i = nav;
                    nav += 1;
                    let rect = self.draw_card(ui, idx, true, i == sel, enter, alt, &mut acts);
                    if i == sel {
                        scroll_rect = Some(rect);
                    }
                }
            }
            if searching && !rest.is_empty() {
                Self::section_title(ui, &format!("ПРОЕКТЫ · {}", rest.len()));
            }
            let mut last_group: Option<String> = None;
            for &idx in &rest {
                let p = &self.projects[idx];
                if !searching && self.sort == SortMode::Folders && last_group.as_deref() != Some(p.group.as_str()) {
                    Self::section_title(ui, &p.group.to_uppercase());
                    last_group = Some(p.group.clone());
                }
                let i = nav;
                nav += 1;
                let is_pinned = pinned_set.contains(&p.path);
                let rect = self.draw_card(ui, idx, is_pinned, i == sel, enter, alt, &mut acts);
                if i == sel {
                    scroll_rect = Some(rect);
                }
            }
            // подсказка по клавишам
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(
                    "↑↓ выбрать · Enter — просмотр/папка · Ctrl+Enter — в программе · Alt+1 папка · Alt+2 редактор · Alt+3 терминал · Alt+4 KiCad · Esc спрятать",
                )
                .small()
                .color(theme::TEXT_2),
            );
            ui.add_space(24.0);
            if self.scroll_to_sel {
                if let Some(r) = scroll_rect {
                    ui.scroll_to_rect(r, Some(egui::Align::Center));
                }
            }
        });

        self.scroll_to_sel = false;
        self.nav_len = nav;
        if self.sel >= self.nav_len {
            self.sel = self.nav_len.saturating_sub(1);
        }
        for a in acts {
            self.run_act(a);
        }
    }

    /// Вкладка «Полка»
    fn shelf_ui(&mut self, ui: &mut egui::Ui) {
        let mut remove: Option<PathBuf> = None;
        let mut acts: Vec<Act> = Vec::new();
        let mut drag_out: Option<PathBuf> = None;
        if self.shelf.items.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("Полка пуста").font(egui::FontId::new(16.0, theme::semibold())).color(theme::TEXT));
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(
                        "Перетащи файлы из Проводника, Telegram или браузера на язычок или на панель.\n\
                         Отсюда их можно вытащить в любую программу или разложить по проектам.",
                    )
                    .color(theme::TEXT_2),
                );
            });
            return;
        }
        // куда раскладывать
        let names: Vec<(PathBuf, String)> =
            self.projects.iter().map(|p| (p.path.clone(), p.rel.clone())).collect();
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("В проект:").color(theme::TEXT_2));
            let cur = self
                .shelf_target
                .as_ref()
                .and_then(|t| names.iter().find(|(p, _)| p == t))
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| "выбери проект…".into());
            egui::ComboBox::from_id_salt("shelf_target")
                .width((ui.available_width() - 20.0).clamp(120.0, 320.0))
                .selected_text(cur)
                .show_ui(ui, |ui| {
                    for (p, n) in &names {
                        ui.selectable_value(&mut self.shelf_target, Some(p.clone()), n);
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            let can = self.shelf_target.is_some();
            let mv = theme::primary_button(ui, "Переместить всё");
            let cp = theme::ghost_button(ui, "Копировать");
            if can {
                if mv.on_hover_text("Файлы разложатся по папкам проекта: PDF → datasheets, фото → photos…").clicked() {
                    self.shelf_to_project(false);
                }
                if cp.clicked() {
                    self.shelf_to_project(true);
                }
            } else if mv.clicked() || cp.clicked() {
                self.notify("Сначала выбери проект", false);
            }
            if theme::ghost_button(ui, "Очистить").on_hover_text("Убрать всё с полки (файлы остаются на месте)").clicked() {
                self.shelf.clear();
            }
            // конвертировать всё подходящее с полки разом
            let items = self.shelf.items.clone();
            let mut all: Vec<crate::convert::Conv> = Vec::new();
            for f in &items {
                for c in crate::convert::options_for(f) {
                    if !all.contains(&c) {
                        all.push(c);
                    }
                }
            }
            if !all.is_empty() {
                ui.menu_button("Конвертировать всё…", |ui| {
                    for c in all {
                        let fit: Vec<PathBuf> = items.iter().filter(|f| crate::convert::options_for(f).contains(&c)).cloned().collect();
                        if ui.button(format!("{}  ({})", c.label(), fit.len())).clicked() {
                            // «Фото → один PDF» — одно задание на все фото, остальное — пачкой
                            if c == crate::convert::Conv::PdfToPng {
                                for f in fit {
                                    acts.push(Act::Convert(c.clone(), vec![f]));
                                }
                            } else {
                                acts.push(Act::Convert(c, fit));
                            }
                            ui.close();
                        }
                    }
                });
            }
        });
        ui.label(
            egui::RichText::new("Тяни файл мышкой — в Telegram, слайсер, Проводник · клик — просмотр · правый клик — меню")
                .small()
                .color(theme::TEXT_2),
        );
        ui.add_space(4.0);
        let items = self.shelf.items.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for p in &items {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let kind = if p.is_dir() { "Папка" } else { project::file_kind(&name).unwrap_or("Файл") };
                let parent = p.parent().map(|x| x.display().to_string()).unwrap_or_default();
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 30.0;
                    let r = ui
                        .allocate_ui(egui::vec2(w.max(50.0), 30.0), |ui| theme::file_row(ui, kind, &name, &parent, false))
                        .inner;
                    if r.drag_started() {
                        drag_out = Some(p.clone());
                    } else if r.clicked() {
                        acts.push(Act::Preview(p.clone(), items.clone()));
                    }
                    Self::file_menu(&r, p, &mut acts);
                    if ui.add(egui::Button::new(egui::RichText::new("×").size(18.0).color(theme::TEXT_2)).frame(false))
                        .on_hover_text("Убрать с полки (файл остаётся на месте)")
                        .clicked()
                    {
                        remove = Some(p.clone());
                    }
                });
            }
        });
        if let Some(p) = remove {
            self.shelf.remove(&p);
        }
        if let Some(p) = drag_out {
            self.start_drag_out(p);
        }
        for a in acts {
            self.run_act(a);
        }
    }

    /// Перетаскивание файла из Верстака в другую программу (Windows, через OLE)
    fn start_drag_out(&mut self, path: PathBuf) {
        #[cfg(windows)]
        {
            let Some(w) = self.window else { return };
            let r = drag::start_drag(
                &w,
                drag::DragItem::Files(vec![path]),
                drag::Image::Raw(self.drag_icon.clone()),
                |_result, _pos| {},
                drag::Options::default(),
            );
            if let Err(e) = r {
                self.notify(format!("Не удалось начать перетаскивание: {e}"), true);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = path;
            self.notify("Перетаскивание наружу работает в Windows", false);
        }
    }

    fn shelf_to_project(&mut self, copy: bool) {
        let Some(proj) = self.shelf_target.clone() else { return };
        let mut done = 0;
        let mut errors = Vec::new();
        let mut copied_instead = 0;
        for f in self.shelf.items.clone() {
            match crate::shelf::put_into_project(&f, &proj, copy) {
                Ok((_, moved)) => {
                    done += 1;
                    if !copy && !moved {
                        copied_instead += 1;
                    }
                    self.shelf.remove(&f);
                }
                Err(e) => errors.push(e),
            }
        }
        let mut msg = format!("{} {done} файл(ов) в {}", if copy { "Скопировано" } else { "Перемещено" }, proj.display());
        if copied_instead > 0 {
            msg += &format!(" · {copied_instead} с другого диска скопированы, оригиналы на месте");
        }
        if !errors.is_empty() {
            msg += &format!("\nНе получилось: {}", errors.join("; "));
        }
        self.notify(msg, !errors.is_empty());
        self.rescan();
    }

    fn copy_text(&mut self, text: &str) {
        let ok = self.clipboard.as_mut().map(|c| c.set_text(text.to_string()).is_ok()).unwrap_or(false);
        if ok {
            crate::shelf::clip_push(&mut self.clips, text);
            self.notify("Скопировано — вставь Ctrl+V", false);
        } else {
            self.notify("Не удалось записать в буфер обмена", true);
        }
    }

    /// Вкладка «Буфер»: сниппеты + история копирования
    fn clip_ui(&mut self, ui: &mut egui::Ui) {
        let q = self.search.trim().to_lowercase();
        let mut copy: Option<String> = None;
        let mut del_snip: Option<usize> = None;
        let enter = self.key_enter;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            Self::section_title(ui, "СНИППЕТЫ");
            let mut first = true;
            for (i, sn) in self.snippets.items.iter().enumerate() {
                if !q.is_empty() && !sn.key.to_lowercase().contains(&q) && !sn.text.to_lowercase().contains(&q) {
                    continue;
                }
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 30.0;
                    let r = ui
                        .allocate_ui(egui::vec2(w.max(50.0), 30.0), |ui| {
                            theme::file_row(ui, &sn.key, &crate::shelf::one_line(&sn.text, 80), "", first && enter)
                        })
                        .inner
                        .on_hover_text(&sn.text);
                    if r.clicked() || (first && enter && !q.is_empty()) {
                        copy = Some(sn.text.clone());
                    }
                    if ui.add(egui::Button::new(egui::RichText::new("×").size(18.0).color(theme::TEXT_2)).frame(false)).on_hover_text("Удалить сниппет").clicked() {
                        del_snip = Some(i);
                    }
                });
                first = false;
            }
            // добавить сниппет
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.new_snip_key).hint_text(";ключ").desired_width(80.0));
                ui.add(egui::TextEdit::singleline(&mut self.new_snip_text).hint_text("текст, который вставлять").desired_width((ui.available_width() - 110.0).max(80.0)));
                let can = !self.new_snip_key.trim().is_empty() && !self.new_snip_text.is_empty();
                if theme::ghost_button(ui, "Добавить").clicked() && can {
                    self.snippets.items.push(crate::shelf::Snippet {
                        key: self.new_snip_key.trim().to_string(),
                        text: self.new_snip_text.clone(),
                    });
                    self.snippets.save();
                    self.new_snip_key.clear();
                    self.new_snip_text.clear();
                }
            });

            Self::section_title(ui, if self.cfg.clip_history { "ИСТОРИЯ КОПИРОВАНИЯ" } else { "ИСТОРИЯ ВЫКЛЮЧЕНА В НАСТРОЙКАХ" });
            let now = chrono::Local::now();
            for c in self.clips.iter() {
                if !q.is_empty() && !c.text.to_lowercase().contains(&q) {
                    continue;
                }
                let mins = (now - c.at).num_minutes();
                let when = if mins < 1 { "только что".to_string() } else if mins < 60 { format!("{mins} мин") } else { c.at.format("%H:%M").to_string() };
                let kind = if c.text.starts_with("http") { "Ссылка" } else if c.text.contains('\n') { "Текст" } else { "Строка" };
                let r = theme::file_row(ui, kind, &crate::shelf::one_line(&c.text, 90), &when, false)
                    .on_hover_text(crate::shelf::one_line(&c.text, 400));
                if r.clicked() {
                    copy = Some(c.text.clone());
                }
            }
            if self.clips.is_empty() && self.cfg.clip_history {
                ui.label(egui::RichText::new("Скопируй что-нибудь (Ctrl+C) — появится здесь. Хранится только пока Верстак запущен.").small().color(theme::TEXT_2));
            }
            ui.add_space(20.0);
        });
        if let Some(i) = del_snip {
            self.snippets.items.remove(i);
            self.snippets.save();
        }
        if let Some(t) = copy {
            self.copy_text(&t);
        }
    }

    /// Карточка проекта. Возвращает её прямоугольник (для прокрутки к выбранной).
    #[allow(clippy::too_many_arguments)]
    fn draw_card(
        &self,
        ui: &mut egui::Ui,
        idx: usize,
        pinned: bool,
        selected: bool,
        enter: bool,
        alt: Option<u8>,
        acts: &mut Vec<Act>,
    ) -> egui::Rect {
        let p = &self.projects[idx];
        if selected {
            // клавиши для выбранного проекта
            match (enter, alt) {
                (true, _) | (_, Some(1)) => acts.push(Act::Open(p.path.clone())),
                (_, Some(2)) => acts.push(Act::Editor(p.path.clone())),
                (_, Some(3)) => acts.push(Act::Terminal(p.path.clone())),
                (_, Some(4)) => {
                    if let Some(k) = &p.kicad_pro {
                        acts.push(Act::Open(k.clone()));
                    }
                }
                _ => {}
            }
        }
        let (_, rect) = theme::glass_card(ui, selected, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width((ui.available_width() - 30.0).max(0.0));
                    ui.label(
                        egui::RichText::new(&p.name)
                            .font(egui::FontId::new(15.5, theme::semibold()))
                            .color(theme::TEXT),
                    );
                    for k in p.kinds.iter().filter(|k| **k != "git") {
                        theme::pill(ui, theme::kind_name(k), theme::kind_color(k));
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if theme::star_button(ui, pinned).on_hover_text(if pinned { "Открепить" } else { "Закрепить наверху списка" }).clicked() {
                        acts.push(Act::TogglePin(p.path.clone()));
                    }
                });
            });
            let mut info = p.rel.clone();
            if !p.meta.client.is_empty() {
                info += &format!("  ·  {}", p.meta.client);
            }
            if !p.meta.mcu.is_empty() {
                info += &format!("  ·  {}", p.meta.mcu);
            }
            if !p.meta.deadline.is_empty() {
                info += &format!("  ·  срок {}", p.meta.deadline);
            }
            if let Some(t) = p.modified {
                let dt: chrono::DateTime<chrono::Local> = t.into();
                info += &format!("  ·  {}", dt.format("%d.%m.%Y"));
            }
            ui.label(egui::RichText::new(info).small().color(theme::TEXT_2));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let mut st = p.meta.status;
                theme::dot(ui, theme::status_color(st));
                egui::ComboBox::from_id_salt(("status", &p.path))
                    .width(104.0)
                    .selected_text(st.label())
                    .show_ui(ui, |ui| {
                        for s in Status::ALL {
                            ui.selectable_value(&mut st, s, s.label());
                        }
                    });
                if st != p.meta.status {
                    acts.push(Act::Status(idx, st));
                }
                ui.add_space(4.0);
                if theme::ghost_button(ui, "Папка").on_hover_text("Открыть в Проводнике · Alt+1").clicked() {
                    acts.push(Act::Open(p.path.clone()));
                }
                if theme::ghost_button(ui, actions::editor_label(&self.cfg.editor_cmd)).on_hover_text("Открыть в редакторе кода (меняется в Настройках) · Alt+2").clicked() {
                    acts.push(Act::Editor(p.path.clone()));
                }
                if theme::ghost_button(ui, "Терминал").on_hover_text("Командная строка в папке проекта · Alt+3").clicked() {
                    acts.push(Act::Terminal(p.path.clone()));
                }
                if let Some(k) = &p.kicad_pro {
                    if theme::ghost_button(ui, "KiCad").on_hover_text("Открыть плату в KiCad · Alt+4").clicked() {
                        acts.push(Act::Open(k.clone()));
                    }
                }
                // плата + интерактивный BOM прямо в панели
                if let Some(f) = p.files.iter().find(|f| f.rel.ends_with(".kicad_pcb")) {
                    if theme::ghost_button(ui, "Для завода").on_hover_text("Gerber ZIP + BOM + CPL для JLCPCB/PCBWay в releases/").clicked() {
                        acts.push(Act::Convert(crate::convert::Conv::Production, vec![f.path.clone()]));
                    }
                    if theme::ghost_button(ui, "Плата · BOM").clicked() {
                        let sib = p.files.iter().filter(|x| x.rel.ends_with(".kicad_pcb")).map(|x| x.path.clone()).collect();
                        acts.push(Act::Preview(f.path.clone(), sib));
                    }
                }
                let readme = p.path.join("README.md");
                if readme.exists() && theme::ghost_button(ui, "README").clicked() {
                    acts.push(Act::Preview(readme, Vec::new()));
                }
                if let Some((dir, st)) = self.github.status_for(&p.path) {
                    let label = format!("GitHub · {}", st.summary());
                    if theme::chip(ui, &label, !st.changes.is_empty() || st.ahead > 0).on_hover_text("Сохранить версию и отправить на GitHub").clicked() {
                        let d = dir.clone();
                        acts.push(Act::GitSave(d));
                    }
                }
                ui.menu_button("+ Файл", |ui| {
                    for k in crate::editors::NewKind::ALL {
                        if ui.button(k.label()).clicked() {
                            acts.push(Act::NewFile(p.path.clone(), k));
                            ui.close();
                        }
                    }
                });
            });
            if !p.files.is_empty() {
                ui.add_space(2.0);
                egui::CollapsingHeader::new(
                    egui::RichText::new(format!("Файлы · {}", p.files.len())).small().color(theme::TEXT_2),
                )
                .id_salt(("files", &p.path))
                .show(ui, |ui| {
                    for f in p.files.iter().take(150) {
                        let r = theme::file_row(ui, f.kind, &f.rel, &human_size(f.size), false)
                            .on_hover_text("Клик — просмотр, правый клик — меню (в папке, конвертировать)");
                        if r.clicked() {
                            let sib = p.files.iter().map(|f| f.path.clone()).collect();
                            acts.push(Act::Preview(f.path.clone(), sib));
                        }
                        Self::file_menu(&r, &f.path, acts);
                    }
                    if p.files.len() > 150 {
                        ui.label(egui::RichText::new(format!("…и ещё {}", p.files.len() - 150)).small().color(theme::TEXT_2));
                    }
                });
            }
        });
        ui.add_space(8.0);
        rect
    }

    // ------------------------------------------------------------ окна

    fn leave_window(&mut self, ctx: &egui::Context) {
        let Some(l) = self.leave.clone() else { return };
        let name = self.viewer.as_ref().and_then(|v| v.path.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut choice = 0; // 1 — сохранить, 2 — не сохранять, 3 — отмена
        egui::Window::new("Несохранённые правки")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("В «{name}» есть несохранённые правки."));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Сохранить").clicked() {
                        choice = 1;
                    }
                    if ui.add(egui::Button::new(egui::RichText::new("Не сохранять").color(theme::RED))).on_hover_text("Правки пропадут, файл останется как был").clicked() {
                        choice = 2;
                    }
                    if theme::ghost_button(ui, "Отмена").clicked() {
                        choice = 3;
                    }
                });
            });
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
        let mut open = true;
        egui::Window::new("Новый файл")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(format!("В проекте «{}»", dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())).color(theme::TEXT_2));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for k in crate::editors::NewKind::ALL {
                        if theme::chip(ui, k.label(), k == kind).clicked() {
                            kind = k;
                        }
                    }
                });
                ui.add_space(6.0);
                let r = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Название, например «BOM v2» или «Паспорт»").desired_width(320.0));
                if !r.has_focus() && name.is_empty() {
                    r.request_focus();
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    create = true;
                }
                ui.label(egui::RichText::new("Файл появится в папке docs/ проекта (если она есть). Занятое имя не перезапишется").small().color(theme::TEXT_2));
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
        let mut open = true;
        egui::Window::new("Переименовать")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(320.0));
                if !r.has_focus() && !go {
                    r.request_focus();
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    go = true;
                }
                ui.label(egui::RichText::new("Расширение сохранится. Занятое имя не перезапишется").small().color(theme::TEXT_2));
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
        let mut open = true;
        let mut created: Option<PathBuf> = None;
        let mut error: Option<String> = None;
        egui::Window::new("Новый проект")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::Grid::new("np_grid").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                    ui.label("Шаблон");
                    let cur = self.templates.get(self.tpl_idx).map(|t| t.name.clone()).unwrap_or_default();
                    egui::ComboBox::from_id_salt("tpl").width(260.0).selected_text(cur).show_ui(ui, |ui| {
                        for (i, t) in self.templates.iter().enumerate() {
                            ui.selectable_value(&mut self.tpl_idx, i, &t.name).on_hover_text(&t.description);
                        }
                    });
                    ui.end_row();

                    ui.label("");
                    if let Some(t) = self.templates.get(self.tpl_idx) {
                        ui.label(egui::RichText::new(&t.description).weak().small());
                    }
                    ui.end_row();

                    ui.label("Название *");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.np.name)
                            .hint_text("Aquabox Cooler")
                            .desired_width(260.0),
                    );
                    if self.focus_name {
                        r.request_focus();
                        self.focus_name = false;
                    }
                    ui.end_row();

                    ui.label("Папка");
                    egui::ComboBox::from_id_salt("grp")
                        .width(260.0)
                        .selected_text(if self.np.group.is_empty() { "(в корень)".to_string() } else { self.np.group.clone() })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.np.group, String::new(), "(в корень)");
                            for g in &self.groups {
                                ui.selectable_value(&mut self.np.group, g.clone(), g);
                            }
                        });
                    ui.end_row();

                    ui.label("");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.np.group)
                            .hint_text("…или впишите новую папку")
                            .desired_width(260.0),
                    );
                    ui.end_row();

                    ui.label("Клиент");
                    ui.add(egui::TextEdit::singleline(&mut self.np.client).desired_width(260.0));
                    ui.end_row();

                    ui.label("МК / компонент");
                    ui.add(egui::TextEdit::singleline(&mut self.np.mcu).hint_text("ESP32-S3, STM32F103…").desired_width(260.0));
                    ui.end_row();

                    ui.label("Срок");
                    ui.add(egui::TextEdit::singleline(&mut self.np.deadline).hint_text("до 25.12").desired_width(260.0));
                    ui.end_row();

                    ui.label("Описание");
                    ui.add(egui::TextEdit::multiline(&mut self.np.description).desired_rows(3).desired_width(260.0));
                    ui.end_row();
                });
                ui.checkbox(&mut self.np.date_prefix, "Дата в начале имени папки (2026-12_…)");
                ui.checkbox(&mut self.cfg.git_init, "Сделать git init");

                ui.separator();
                let path = project::target_path(&self.cfg.projects_root, &self.np, &today());
                let exists = path.exists();
                ui.label(egui::RichText::new(path.display().to_string()).monospace().small());
                if exists {
                    ui.colored_label(ui.visuals().error_fg_color, "Такая папка уже есть — выберите другое название");
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let can = !self.np.name.trim().is_empty() && !exists && !self.templates.is_empty();
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command);
                    let btn = ui.add_enabled(can, egui::Button::new("Создать")).on_hover_text("Ctrl+Enter");
                    if btn.clicked() || (can && enter) {
                        let tpl = self.templates[self.tpl_idx].clone();
                        match project::create(&self.cfg.projects_root, &self.np, &tpl, self.cfg.git_init, &today()) {
                            Ok(p) => created = Some(p),
                            Err(e) => error = Some(e),
                        }
                    }
                    if ui.button("Отмена").clicked() {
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
            let _ = self.cfg.save(); // запомнить галочку git init
            let _ = actions::open_path(&p);
            self.notify(format!("Создан: {}", p.display()), false);
            self.rescan();
        }
    }

    fn toast_area(&mut self, ctx: &egui::Context) {
        let Some(t) = &self.toast else { return };
        let ttl = if t.error { 8 } else { 4 };
        if t.at.elapsed() > Duration::from_secs(ttl) {
            self.toast = None;
            return;
        }
        let (text, error) = (t.text.clone(), t.error);
        #[allow(deprecated)]
        let toast_id = egui::Id::new("toast");
        egui::Area::new(toast_id)
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -16.0])
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(560.0);
                    if error {
                        ui.colored_label(ui.visuals().error_fg_color, text);
                    } else {
                        ui.label(text);
                    }
                });
            });
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}

impl eframe::App for VerstakApp {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.cfg.dock_right {
            [0.0, 0.0, 0.0, 0.0] // прозрачное окно: видно только язычок и панель
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        // результаты фонового сканирования
        if let Some(rx) = &self.scan_rx {
            match rx.try_recv() {
                Ok((p, g)) => {
                    self.projects = p;
                    self.groups = g;
                    self.scan_rx = None;
                    self.start_indexing();
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(mpsc::TryRecvError::Disconnected) => self.scan_rx = None,
            }
        }
        self.poll_background(ctx);
        self.poll_jobs();
        if !self.jobs.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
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
                // Ctrl+Alt+V — сразу во вкладку «Буфер»
                self.tab = Tab::Clip;
                if self.cfg.dock_right && self.drawer != Drawer::Open && self.drawer != Drawer::Opening {
                    self.drawer_open(ctx);
                }
            } else if self.cfg.dock_right {
                self.drawer_toggle(ctx);
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.focus_search = true;
            }
        }
        // ---- история буфера: опрашиваем текст раз в ~0.7 с (и когда панель свёрнута)
        if self.cfg.clip_history && self.last_clip_poll.elapsed() > Duration::from_millis(700) {
            self.last_clip_poll = Instant::now();
            if let Some(cb) = &mut self.clipboard {
                if let Ok(t) = cb.get_text() {
                    crate::shelf::clip_push(&mut self.clips, &t);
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
        if hovering {
            self.tab = Tab::Shelf;
            if self.cfg.dock_right && self.drawer == Drawer::Closed {
                self.drawer_open(ctx);
            }
        }
        if !dropped.is_empty() {
            let n = self.shelf.add(dropped);
            self.tab = Tab::Shelf;
            self.notify(format!("На полке +{n}"), false);
        }
        // повторный запуск Verstak.exe просит показать панель
        if self.drawer == Drawer::Closed {
            let req = crate::show_request_path();
            if req.exists() {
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
        let dialogs = self.new_open
            || self.settings_open
            || self.leave.is_some()
            || self.new_file.is_some()
            || self.rename.is_some()
            || self.usb.open
            || self.github.open
            || self.help.is_open();
        // в редакторе (таблица, Word, текст) стрелки и Enter нужны самому редактору
        let editing = self.viewer.as_ref().is_some_and(|v| v.editable());
        self.key_left = false;
        self.key_right = false;
        self.key_ctrl_enter = false;
        (self.key_down, self.key_up, self.key_enter, self.key_alt) = if dialogs {
            (false, false, false, None)
        } else if editing {
            self.key_ctrl_enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
            (false, false, false, None)
        } else {
            ctx.input_mut(|i| {
                use egui::{Key, Modifiers};
                self.key_ctrl_enter = i.consume_key(Modifiers::COMMAND, Key::Enter);
                if self.viewer.is_some() {
                    self.key_left = i.consume_key(Modifiers::NONE, Key::ArrowLeft);
                    self.key_right = i.consume_key(Modifiers::NONE, Key::ArrowRight);
                }
                let d = i.consume_key(Modifiers::NONE, Key::ArrowDown);
                let u = i.consume_key(Modifiers::NONE, Key::ArrowUp);
                let e = i.consume_key(Modifiers::NONE, Key::Enter);
                let mut alt = None;
                for (n, k) in [(1u8, Key::Num1), (2, Key::Num2), (3, Key::Num3), (4, Key::Num4)] {
                    if i.consume_key(Modifiers::ALT, k) {
                        alt = Some(n);
                    }
                }
                (d, u, e, alt)
            })
        };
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
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !settings_ui::recording_hotkey(ctx) {
            if self.help.is_open() {
                if let Some(crate::help::HelpAct::TourDone) = self.help.close() {
                    self.tour_done();
                }
            } else if self.github.open && !self.github.busy() {
                self.github.open = false;
            } else if self.usb.open && !self.usb.busy() {
                self.usb.open = false;
            } else if self.leave.is_some() || self.new_file.is_some() || self.rename.is_some() {
                self.leave = None;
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
            egui::Panel::left("drawer_tab")
                .exact_size(TAB_W)
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| self.draw_tab(ui));
            if self.drawer == Drawer::Closed {
                return; // свёрнуто: в окне только язычок
            }
        }
        // фон: стекло + градиент + свечение
        let mut bg_rect = ui.max_rect();
        if self.cfg.dock_right {
            // фон начинается за колонкой язычка: язычок остаётся виден ручкой на краю панели
            bg_rect.min.x += TAB_W;
        }
        let t = if self.cfg.live_background {
            // ~20 кадров/с только пока панель видна — фон медленно «дышит»
            ctx.request_repaint_after(Duration::from_millis(50));
            ctx.input(|i| i.time) as f32
        } else {
            0.0
        };
        theme::paint_background(ui.painter(), bg_rect, self.cfg.opacity_pct as f32 / 100.0, self.cfg.dock_right, t);
        let compact = ui.available_width() < 860.0;
        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(6.0);
            self.top_bar(ui, compact);
            // в просмотре фильтры и вкладки прячем — место отдаём файлу
            if self.viewer.is_none() {
                self.tabs_row(ui);
                if self.tab == Tab::Projects {
                    self.chips_row(ui);
                }
            }
            ui.add_space(6.0);
        });
        if !compact {
            egui::Panel::left("groups").resizable(true).default_size(210.0).show(ui, |ui| {
                self.side_panel(ui);
            });
        }
        if self.viewer.is_some() {
            if self.key_left {
                self.request_leave(Leave::Step(-1));
            }
            if self.key_right {
                self.request_leave(Leave::Step(1));
            }
            if self.key_ctrl_enter {
                if let Some(v) = &self.viewer {
                    let p = v.path.clone();
                    self.run_act(Act::Open(p));
                }
            }
        }
        egui::CentralPanel::default().show(ui, |ui| {
            if self.viewer.is_some() {
                self.viewer_ui(ui);
            } else {
                match self.tab {
                    Tab::Projects => self.project_list(ui),
                    Tab::Shelf => self.shelf_ui(ui),
                    Tab::Clip => self.clip_ui(ui),
                }
            }
            // подсветка, пока над окном тащат файлы
            if ui.ctx().input(|i| !i.raw.hovered_files.is_empty()) {
                let r = ui.max_rect().shrink(6.0);
                let acc = theme::accent();
                ui.painter().rect_filled(r, 16.0, egui::Color32::from_black_alpha(150));
                ui.painter().rect_stroke(r, 16.0, egui::Stroke::new(2.0, acc.a), egui::StrokeKind::Inside);
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    "Отпусти — файлы лягут на полку",
                    egui::FontId::new(18.0, theme::semibold()),
                    theme::TEXT,
                );
            }
        });
        self.new_project_window(ctx);
        self.settings_window(ctx);
        self.leave_window(ctx);
        self.new_file_window(ctx);
        self.rename_window(ctx);
        self.usb.poll();
        let root = self.cfg.projects_root.clone();
        self.github.ui(ctx, &root);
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
        match self.help.ui(ctx) {
            Some(crate::help::HelpAct::TourDone) => self.tour_done(),
            Some(crate::help::HelpAct::SetPassword) => {
                self.tour_done();
                self.open_settings(Some(SetTab::Data));
                self.lock_form = Some(settings_ui::LockForm::new(!self.cfg.usb_lock.is_empty()));
            }
            None => {}
        }
        if let Some((m, e)) = self.update.tick(self.cfg.check_updates) {
            self.notify(m, e);
        }
        self.toast_area(ctx);
    }
}
