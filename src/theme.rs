//! Внешний вид: темы, одна сетка отступов и скруглений, значки Windows, общие виджеты.
//! Палитры — в `palette`, логотип — в `logo`, градиенты и свет — в `paint`, движение — в `motion`. Шрифт — системный Segoe UI.

mod logo;
pub mod motion;
mod paint;
mod palette;

pub use logo::SIDE as LOGO;
pub use paint::{gradient, slip, Backdrop, Ramp};
pub use palette::{Theme, THEMES};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Mesh, Pos2, Rect, Response, Sense, Shadow,
    Shape, Stroke, StrokeKind, TextStyle, Ui, Vec2,
};
use motion::{ease, OUT, SETTLE};
use palette::Fill;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// Скругления: панель и окна · карточки и меню · строки и поля · пункты меню. Кнопки и метки — «таблетки»
pub const R_PANEL: f32 = 16.0;
pub const R_CARD: f32 = 14.0;
pub const R_CTRL: f32 = 10.0;
const R_ITEM: f32 = 8.0;
/// Отступ содержимого от края панели
pub const GUTTER: f32 = 12.0;

/// Значки из системного шрифта: Segoe Fluent Icons, в Windows 10 — Segoe MDL2. Коды одинаковые, а рисунки не всегда:
/// взяты те, что понятны в обоих (папка E8B7 в Windows 10 похожа на дверцу, F12B — папка и там и там)
pub mod ic {
    pub const SEARCH: &str = "\u{E721}";
    pub const CLOSE: &str = "\u{E711}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const HELP: &str = "\u{E897}";
    pub const ADD: &str = "\u{E710}";
    pub const FOLDER: &str = "\u{F12B}";
    pub const FOLDER_OPEN: &str = "\u{ED25}";
    pub const MORE: &str = "\u{E712}";
    pub const FILTER: &str = "\u{E71C}";
    pub const STAR: &str = "\u{E734}";
    pub const STAR_FILL: &str = "\u{E735}";
    pub const DOWN: &str = "\u{E70D}";
    pub const RIGHT: &str = "\u{E76C}";
    pub const LEFT: &str = "\u{E76B}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const COPY: &str = "\u{E8C8}";
    pub const DOC: &str = "\u{E7C3}";
    pub const PAGE: &str = "\u{E7C3}";
    pub const PHOTO: &str = "\u{EB9F}";
    pub const CODE: &str = "\u{E943}";
    pub const TERMINAL: &str = "\u{E756}";
    pub const PACKAGE: &str = "\u{E7B8}";
    pub const PRINTER: &str = "\u{E914}";
    pub const CUBE: &str = "\u{F158}";
    pub const GLOBE: &str = "\u{E774}";
    pub const USB: &str = "\u{E88E}";
    pub const OPEN: &str = "\u{E8A7}";
    pub const SORT: &str = "\u{E8CB}";
    pub const RENAME: &str = "\u{E8AC}";
    pub const DELETE: &str = "\u{E74D}";
    pub const CHECK: &str = "\u{E73E}";
    pub const WARN: &str = "\u{E7BA}";
    pub const SAVE: &str = "\u{E74E}";
    pub const LINK: &str = "\u{E71B}";
    pub const ZIP: &str = "\u{F012}";
    pub const PDF: &str = "\u{EA90}";
    pub const CHIP: &str = "\u{E950}";
    pub const DRAWING: &str = "\u{EB3C}";
    pub const PALETTE: &str = "\u{E790}";
    pub const DOWNLOAD: &str = "\u{E896}";
    pub const FLASH: &str = "\u{E945}";
    pub const WIDE: &str = "\u{E740}";
    pub const NARROW: &str = "\u{E73F}";
    pub const POWER: &str = "\u{E7E8}";
    pub const TEXT: &str = "\u{E8D2}";
    pub const CARDS: &str = "\u{ECA5}";
    pub const LIST: &str = "\u{E8FD}";
    pub const CASE: &str = "\u{E821}";
    pub const VIDEO: &str = "\u{E714}";
    pub const MUSIC: &str = "\u{E8D6}";
}

// ------------------------------------------------------------------ тема

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Включить тему; незнакомая — первая из списка
pub fn set(id: &str) {
    let i = THEMES.iter().position(|t| t.id == id).unwrap_or(0);
    CURRENT.store(i as u8, Ordering::Relaxed);
}

pub fn cur() -> &'static Theme {
    &THEMES[CURRENT.load(Ordering::Relaxed) as usize % THEMES.len()]
}

pub fn text() -> Color32 {
    cur().text
}
/// Второстепенный текст
pub fn text_2() -> Color32 {
    cur().text_2
}
/// Ссылки, совпадения поиска, рамка выбранного
pub fn accent() -> Color32 {
    cur().accent
}
/// Получилось
pub fn green() -> Color32 {
    palette::signal(cur())[0]
}
/// Внимание
pub fn orange() -> Color32 {
    palette::signal(cur())[1]
}
/// Ошибка
pub fn red() -> Color32 {
    palette::signal(cur())[2]
}

/// Чуть выделить место на любом фоне: в тёмной теме — светлее, в светлой — темнее
pub fn film(a: u8) -> Color32 {
    palette::film(cur(), a)
}

/// Затемнение всего, что под диалогом
pub fn scrim() -> Color32 {
    if cur().light { with_alpha(cur().text, 0.30) } else { Color32::from_black_alpha(120) }
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    // Color32 хранит premultiplied — смешивать так корректно
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Контраст двух непрозрачных цветов по WCAG: для мелкого текста нужно не меньше 4,5
fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    };
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Тот же цвет, но не бледнее, чем нужно для чтения на `bg`: приближаем к основному тексту
fn readable(c: Color32, bg: Color32) -> Color32 {
    (0..8).map(|i| lerp(c, text(), i as f32 / 8.0)).find(|c| contrast(*c, bg) >= 4.5).unwrap_or(text())
}

#[allow(deprecated)]
fn backdrop_id() -> egui::Id {
    egui::Id::new("verstak_backdrop")
}

/// Фон этого кадра: по нему подписи подбирают яркость
pub fn set_backdrop(ctx: &egui::Context, b: &Backdrop) {
    ctx.data_mut(|d| d.insert_temp(backdrop_id(), Arc::new(b.clone())));
}

/// Цвет подписи, которая лежит прямо на фоне панели: проходит над светом — становится чуть ярче
pub fn over_light(ui: &Ui, rect: Rect, c: Color32) -> Color32 {
    if ui.layer_id().order != egui::Order::Background {
        return c;
    }
    let Some(b) = ui.data(|d| d.get_temp::<Arc<Backdrop>>(backdrop_id())) else { return c };
    let points = [rect.left_center(), rect.center(), rect.right_center()].map(|p| b.at(p));
    let worst = points.into_iter().min_by(|x, y| contrast(c, *x).total_cmp(&contrast(c, *y)));
    worst.map_or(c, |bg| readable(c, bg))
}

/// Значок типа
pub fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "3D" => ic::CUBE,
        "G-code" => ic::PRINTER,
        "PDF" => ic::PDF,
        "Макет" => ic::PALETTE,
        "DWG" => ic::DRAWING,
        "KiCad" | "Плата" | "Sprint Layout" | "Gerber" | "Proteus" => ic::CHIP,
        k if crate::code::is(k) => ic::CODE,
        "Docs" => ic::DOC,
        "Фото" => ic::PHOTO,
        "Видео" | "Монтаж" => ic::VIDEO,
        "Звук" | "Музыка" => ic::MUSIC,
        "Прошивка" => ic::FLASH,
        "Архив" => ic::ZIP,
        "Папка" => ic::FOLDER,
        "git" => ic::CODE,
        "Ссылка" => ic::LINK,
        "Текст" | "Строка" => ic::TEXT,
        _ => ic::PAGE,
    }
}

pub fn status_color(s: crate::project::Status) -> Color32 {
    use crate::project::Status;
    let [ok, wait, _, off] = palette::signal(cur());
    match s {
        Status::Active => ok,
        Status::Waiting => wait,
        Status::Archive => off,
        Status::None => with_alpha(off, 0.7),
    }
}

// ------------------------------------------------------------------ шрифты

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Полужирный нужного размера: названия и заголовки
pub fn semi(size: f32) -> FontId {
    FontId::new(size, semibold())
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

fn font_dirs() -> Vec<PathBuf> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let mut v = vec![PathBuf::from(windir).join("Fonts")];
    if let Some(local) = dirs::data_local_dir() {
        v.push(local.join("Microsoft").join("Windows").join("Fonts"));
    }
    v.push(PathBuf::from("/usr/share/fonts/opentype/inter"));
    v.push(PathBuf::from("/usr/share/fonts/truetype/dejavu"));
    v
}

fn load_font(names: &[&str]) -> Option<Vec<u8>> {
    font_dirs()
        .iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find_map(|p| std::fs::read(p).ok())
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Some(b) = load_font(&["segoeui.ttf", "Inter-Regular.otf"]) {
        fonts.font_data.insert("ui".into(), Arc::new(FontData::from_owned(b)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "ui".into());
    }
    let plain = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut family = |name: &str, key: &str, files: &[&str]| {
        let mut list = Vec::new();
        if let Some(b) = load_font(files) {
            fonts.font_data.insert(key.into(), Arc::new(FontData::from_owned(b)));
            list.push(key.to_string());
        }
        list.extend(plain.clone());
        fonts.families.insert(FontFamily::Name(name.into()), list);
    };
    family("semibold", "ui_semibold", &["seguisb.ttf", "Inter-SemiBold.otf"]);
    family("icons", "ui_icons", &["SegoeIcons.ttf", "segmdl2.ttf"]);
    if let Some(b) = load_font(&["CascadiaMono.ttf", "consola.ttf", "DejaVuSansMono.ttf"]) {
        fonts.font_data.insert("mono".into(), Arc::new(FontData::from_owned(b)));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "mono".into());
    }
    ctx.set_fonts(fonts);
}

// ------------------------------------------------------------------ стиль

pub fn setup_style(ctx: &egui::Context) {
    // Ctrl с плюсом и минусом egui сам увеличивает всё окно — панель уехала бы за край экрана
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    setup_fonts(ctx);
    apply_visuals(ctx);
}

/// Вызывать заново при смене темы
pub fn apply_visuals(ctx: &egui::Context) {
    let t = cur();
    // тему выбирают здесь, а не в Windows: иначе её переключение подменило бы весь стиль стандартным
    ctx.set_theme(if t.light { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.global_style_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, semi(16.0)),
            (TextStyle::Body, FontId::proportional(13.0)),
            (TextStyle::Button, FontId::proportional(13.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(8.0, 8.0);
        s.button_padding = egui::vec2(10.0, 5.0);
        s.interact_size.y = 28.0;
        s.window_margin = Margin::same(16);
        s.menu_margin = Margin::same(6);
        s.icon_width = 16.0;
        // тонкая полоса прокрутки в поле у края: на карточки не налезает
        s.scroll = egui::style::ScrollStyle {
            bar_width: 6.0,
            floating_width: 3.0,
            bar_inner_margin: 3.0,
            bar_outer_margin: 3.0,
            handle_min_length: 32.0,
            dormant_handle_opacity: if t.light { 0.22 } else { 0.12 },
            active_handle_opacity: if t.light { 0.38 } else { 0.25 },
            interact_handle_opacity: 0.5,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            ..egui::style::ScrollStyle::floating()
        };
        s.scroll.fade.strength = 0.0; // края списка гасим сами: у панели фон не одноцветный
        style.animation_time = 0.12;

        let field = t.btn.a;
        let v = &mut style.visuals;
        *v = if t.light { egui::Visuals::light() } else { egui::Visuals::dark() };
        v.panel_fill = Color32::TRANSPARENT; // фон рисуем сами
        v.window_fill = t.pane;
        v.extreme_bg_color = field;
        v.text_edit_bg_color = Some(field);
        v.faint_bg_color = film(8);
        v.hyperlink_color = t.accent;
        v.warn_fg_color = orange();
        v.error_fg_color = red();
        v.window_corner_radius = CornerRadius::same(R_PANEL as u8);
        v.menu_corner_radius = CornerRadius::same(R_CARD as u8);
        v.window_stroke = Stroke::new(1.0, if t.light { t.edge } else { lerp(t.edge, Color32::from_white_alpha(30), 0.5) });
        let ink = |a: u8| if t.light { with_alpha(t.text, a as f32 / 255.0 * 0.35) } else { Color32::from_black_alpha(a) };
        v.window_shadow = Shadow { offset: [0, 8], blur: 32, spread: 0, color: ink(130) };
        v.popup_shadow = Shadow { offset: [0, 4], blur: 16, spread: 0, color: ink(120) };
        v.selection.bg_fill = with_alpha(t.accent, 0.24);
        v.selection.stroke = Stroke::new(1.0, t.accent);
        v.text_cursor.stroke = Stroke::new(1.5, t.accent);
        v.collapsing_header_frame = false;
        v.indent_has_left_vline = false;

        let r = CornerRadius::same(R_CTRL as u8);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = Color32::TRANSPARENT;
        w.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
        w.noninteractive.bg_stroke = Stroke::new(1.0, film(20));
        w.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
        w.noninteractive.corner_radius = r;
        let (rest, hover) = (&t.btn, &t.btn_hi);
        for (wv, f) in [(&mut w.inactive, rest), (&mut w.hovered, hover), (&mut w.active, hover), (&mut w.open, hover)] {
            wv.bg_fill = f.a;
            wv.weak_bg_fill = f.a;
            wv.bg_stroke = Stroke::new(1.0, f.edge);
            wv.fg_stroke = Stroke::new(1.5, f.text);
            wv.corner_radius = r;
            wv.expansion = 0.0;
        }
    });
}

// ------------------------------------------------------------------ панель и диалоги

#[allow(deprecated)]
fn panel_id() -> egui::Id {
    egui::Id::new("verstak_panel")
}

/// Где сейчас панель внутри окна: по ней центрируются диалоги и сообщения
pub fn set_panel(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(panel_id(), rect));
}

pub fn panel(ctx: &egui::Context) -> Rect {
    ctx.data(|d| d.get_temp(panel_id())).unwrap_or_else(|| ctx.content_rect())
}

/// Основа диалога: окно по центру панели, без заголовка egui — у того своя плашка, и углы выходили двойными
pub fn dialog_window<'a>(ctx: &egui::Context, id: &'a str, width: f32, height: Option<f32>) -> egui::Window<'a> {
    let panel = panel(ctx).shrink(8.0);
    egui::Window::new(id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .constrain_to(panel)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([width.min(panel.width()), height.unwrap_or(0.0).min(panel.height())])
}

/// Диалог: название слева, крестик справа. Высота — по содержимому или `height`. Возвращает false, если нажали крестик.
pub fn dialog(ctx: &egui::Context, title: &str, width: f32, height: Option<f32>, add: impl FnOnce(&mut Ui)) -> bool {
    let mut open = true;
    dialog_window(ctx, title, width, height).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(title).font(semi(16.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                open = !icon_button(ui, ic::CLOSE).on_hover_text("Закрыть (Esc)").clicked();
            });
        });
        ui.add_space(4.0);
        match height {
            Some(_) => add(ui), // прокрутку устраивает сам диалог
            // окно растёт вместе с содержимым, но не выше панели: дальше — прокрутка
            None => scroll(ui, "body", panel(ctx).height() - 90.0, true, add),
        }
    });
    open
}

/// Прокрутка внутри диалога: полоса — в поле окна, а не поверх содержимого, края гаснут, пока есть что листать.
/// `shrink` — занять меньше `height`, если содержимое короче.
pub fn scroll(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, height: f32, shrink: bool, add: impl FnOnce(&mut Ui)) {
    let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), height));
    let wide = rect.with_max_x(rect.right() + 12.0);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(wide));
    child.set_clip_rect(wide.expand2(Vec2::new(2.0, 0.0)));
    let out = egui::ScrollArea::vertical().id_salt(id).max_height(height).auto_shrink([false, shrink]).show(&mut child, |ui| {
        ui.set_width(rect.width());
        add(ui);
    });
    // egui сообщает размер окошка до ужимания
    let h = if shrink { height.min(out.content_size.y) } else { height };
    let view = rect.with_max_y(rect.top() + h);
    ui.allocate_space(view.size());
    let offset = out.state.clamped_offset().y;
    let fill = ui.visuals().window_fill;
    let edge = |r: Rect, top: bool| {
        let (a, b) = if top { (fill, Color32::TRANSPARENT) } else { (Color32::TRANSPARENT, fill) };
        let mut m = Mesh::default();
        for (p, c) in [(r.left_top(), a), (r.right_top(), a), (r.right_bottom(), b), (r.left_bottom(), b)] {
            m.colored_vertex(p, c);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        ui.painter().add(Shape::mesh(m));
    };
    if offset > 1.0 {
        edge(view.with_max_y(view.top() + 12.0), true);
    }
    if out.content_size.y - view.height() - offset > 1.0 {
        edge(view.with_min_y(view.bottom() - 22.0), false);
    }
}

// ------------------------------------------------------------------ виджеты

/// Градиент `a` → `b` под углом 135°, кромка и блик
fn plate(ui: &Ui, rect: Rect, r: f32, f: &Fill) {
    let (p, ppp) = (ui.painter(), ui.pixels_per_point());
    if f.a == f.b {
        p.rect_filled(rect, CornerRadius::same(r as u8), f.a);
    } else {
        gradient(p, rect, r, &Ramp::two(rect, 135.0, f.a, f.b));
        p.add(paint::gloss_shape(ppp, rect, r, f.edge));
        return;
    }
    p.rect_stroke(rect, CornerRadius::same(r as u8), Stroke::new(1.0, f.edge), StrokeKind::Inside);
}

fn blend(a: &Fill, b: &Fill, k: f32) -> Fill {
    Fill { a: lerp(a.a, b.a, k), b: lerp(a.b, b.b, k), edge: lerp(a.edge, b.edge, k), text: lerp(a.text, b.text, k) }
}

/// Логотип-кнопка; `name` — рядом ещё и название, `busy` — ищем проекты: верхняя дуга «дышит»
pub fn logo(ui: &mut Ui, name: bool, busy: bool) -> Response {
    let t = cur();
    let name = name.then(|| ui.painter().layout_no_wrap("Верстак".into(), semi(17.0), t.text));
    let width = LOGO + name.as_ref().map_or(0.0, |n| n.size().x + 14.0);
    // плитка чуть выше кнопок, но строку не раздвигает
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, BTN_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Верстак"));
    let h = ease(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.22, OUT);
    let breath = motion::breath(ui.ctx(), resp.id.with("busy"), busy, 1.5, 0.38);
    let tile = Rect::from_center_size(egui::pos2(rect.left() + LOGO / 2.0, rect.center().y), Vec2::splat(LOGO));
    let from = motion::mark(ui);
    logo::paint(ui, tile, t, h, breath);
    motion::move_from(ui, from, motion::lift(ui, 1.0, h) * motion::squeeze(tile, 1.0 + 0.03 * h));
    if let Some(n) = name {
        ui.painter().galley(egui::pos2(tile.right() + 9.0, rect.center().y - n.size().y / 2.0), n, t.text);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Ширина логотипа с названием
pub fn logo_width(ui: &Ui) -> f32 {
    ui.painter().layout_no_wrap("Верстак".into(), semi(17.0), Color32::PLACEHOLDER).size().x + 14.0 + LOGO
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// главное действие
    Primary,
    /// обычная кнопка
    Ghost,
    /// красный текст: действие, после которого что-то пропадёт
    Danger,
    /// кнопка без фона, пока на неё не навели
    Bare,
    /// переключатель-фильтр
    Chip(bool),
}

pub const BTN_H: f32 = 28.0;

fn button(ui: &mut Ui, icon: &str, text: &str, look: Look) -> Response {
    button_with(ui, icon, 0.0, text, look)
}

/// «Платы 13» → «Платы» и «13»: счётчик рисуем тише, чем название
fn split_count(text: &str) -> (&str, &str) {
    match text.rsplit_once(' ') {
        Some((name, n)) if !n.is_empty() && n.len() < 5 && n.bytes().all(|c| c.is_ascii_digit()) => (name, n),
        _ => (text, ""),
    }
}

/// `lead` — пустое место слева от текста: там рисуют своё
fn button_with(ui: &mut Ui, icon: &str, lead: f32, text: &str, look: Look) -> Response {
    let t = cur();
    let text_font = if look == Look::Primary { semi(13.0) } else { FontId::proportional(13.0) };
    let (name, count) = if matches!(look, Look::Chip(_)) { split_count(text) } else { (text, "") };
    let line = |s: &str, f: FontId| (!s.is_empty()).then(|| ui.painter().layout_no_wrap(s.to_string(), f, Color32::PLACEHOLDER));
    let parts = [line(icon, icon_font(if look == Look::Primary && !text.is_empty() { 12.0 } else { 14.0 })), line(name, text_font.clone()), line(count, text_font)];
    let gaps = [if parts[1].is_some() { 6.0 } else { 0.0 }, if parts[2].is_some() { 4.0 } else { 0.0 }, 0.0];
    let lead_gap = if lead > 0.0 && parts[1].is_some() { 6.0 } else { 0.0 };
    let content = lead + lead_gap + parts.iter().zip(gaps).map(|(g, gap)| g.as_ref().map_or(0.0, |g| g.size().x + gap)).sum::<f32>();
    let width = if text.is_empty() { BTN_H } else { content + if look == Look::Primary { 24.0 } else { 20.0 } };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, BTN_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    // недоступная главная кнопка — без акцента: видно, что нажать её пока нельзя
    let look = if look == Look::Primary && !ui.is_enabled() { Look::Ghost } else { look };
    let main = look == Look::Primary;
    let (ctx, painter) = (ui.ctx(), ui.painter());
    let h = ease(ctx, resp.id.with("h"), resp.hovered(), if main { t.main_secs } else { t.btn_secs }, OUT);
    let down = resp.is_pointer_button_down_on();
    let r = if main { t.main.radius } else { BTN_H / 2.0 };
    let from = motion::mark(ui);
    let mut moved = egui::emath::TSTransform::IDENTITY;
    let col = match look {
        Look::Primary => {
            let p = ease(ctx, resp.id.with("p"), down, 0.085, OUT);
            moved = motion::lift(ui, 1.0, h * (1.0 - p)) * motion::squeeze(rect, 1.0 - (1.0 - t.main.press) * p);
            main_plate(ui, rect, h, p);
            t.main.text
        }
        Look::Chip(true) => {
            plate(ui, rect, r, &t.chip);
            if h > 0.0 {
                painter.rect_filled(rect, CornerRadius::same(r as u8), Color32::from_white_alpha((22.0 * h) as u8));
            }
            t.chip.text
        }
        Look::Ghost | Look::Danger | Look::Chip(false) => {
            let f = blend(&t.btn, &t.btn_hi, if down { 1.0 } else { h });
            plate(ui, rect, r, &f);
            if down {
                painter.rect_filled(rect, CornerRadius::same(r as u8), film(16));
            }
            if look == Look::Danger { red() } else { f.text }
        }
        Look::Bare => {
            painter.rect_filled(rect, CornerRadius::same(r as u8), film(if down { 38 } else { (28.0 * h) as u8 }));
            lerp(over_light(ui, rect, t.text_2), t.text, h)
        }
    };
    if resp.has_focus() {
        painter.rect_stroke(rect, CornerRadius::same(r as u8), Stroke::new(1.5, t.accent), StrokeKind::Inside);
    }
    let col = if ui.is_enabled() { col } else { with_alpha(t.text_2, 0.5) };
    let mut x = rect.center().x - content / 2.0 + lead + lead_gap;
    for (i, (g, gap)) in parts.into_iter().zip(gaps).enumerate() {
        if let Some(g) = g {
            let size = g.size();
            painter.galley(egui::pos2(x, rect.center().y - size.y / 2.0), g, if i == 2 { col.gamma_multiply(0.72) } else { col });
            x += size.x + gap;
        }
    }
    motion::move_from(ui, from, moved);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Главная кнопка: ореол, градиент, блик по кромке и изредка — полоса света
fn main_plate(ui: &Ui, rect: Rect, h: f32, press: f32) {
    let (m, ppp, painter) = (&cur().main, ui.pixels_per_point(), ui.painter());
    let mix = |a: f32, b: f32| egui::lerp(a..=b, h) * (1.0 - 0.35 * press);
    let ((c0, y0, b0), (c1, y1, b1)) = (m.glow, m.glow_hi);
    let glow = Shadow { offset: [0, mix(y0 as f32, y1 as f32) as i8], blur: mix(b0 as f32, b1 as f32) as u8, spread: 0, color: lerp(c0, c1, h) };
    painter.add(glow.as_shape(rect, CornerRadius::same(m.radius as u8)));
    let ramp = Ramp::new(rect, 135.0, [(0.0, m.stops[0]), (m.mid, m.stops[1]), (1.0, m.stops[2])]);
    gradient(painter, rect, m.radius, &if m.warm { ramp.slid(1.6, h) } else { ramp });
    painter.add(paint::gloss_shape(ppp, rect, m.radius, m.gloss));
    let clock = motion::clock(ui.ctx());
    if let Some(s) = cur().sheen.filter(|_| clock.run) {
        let at = clock.t.rem_euclid(s.every) - (s.every - s.secs);
        if at > 0.0 {
            painter.add(paint::sheen_shape(ppp, rect, m.radius, s.curve.at(at / s.secs), s.alpha));
            // около 60 кадров в секунду: на экране 165 Гц без этого рисовалось бы втрое больше, а глазу всё равно
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(12));
        }
    }
}

/// Главная кнопка: акцентный цвет
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    button(ui, "", text, Look::Primary)
}
pub fn primary_icon(ui: &mut Ui, icon: &str, text: &str) -> Response {
    button(ui, icon, text, Look::Primary)
}
/// Обычная кнопка
pub fn ghost_button(ui: &mut Ui, text: &str) -> Response {
    button(ui, "", text, Look::Ghost)
}
/// Кнопка, после которой что-то пропадёт
pub fn danger_button(ui: &mut Ui, text: &str) -> Response {
    button(ui, "", text, Look::Danger)
}
/// Пояснение мелким серым текстом
pub fn hint(ui: &mut Ui, text: &str) {
    if !text.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(text).small().color(text_2())).wrap());
    }
}
/// Обычная кнопка со значком
pub fn icon_text(ui: &mut Ui, icon: &str, text: &str) -> Response {
    button(ui, icon, text, Look::Ghost)
}
/// Круглая кнопка-значок
pub fn icon_button(ui: &mut Ui, icon: &str) -> Response {
    button(ui, icon, "", Look::Bare)
}
/// Кнопка-текст без фона
pub fn text_button(ui: &mut Ui, icon: &str, text: &str) -> Response {
    button(ui, icon, text, Look::Bare)
}
/// Фильтр: выбранный — в цвете темы
pub fn chip(ui: &mut Ui, text: &str, selected: bool) -> Response {
    button(ui, "", text, Look::Chip(selected))
}
pub fn chip_icon(ui: &mut Ui, icon: &str, text: &str, selected: bool) -> Response {
    button(ui, icon, text, Look::Chip(selected))
}

/// Плитка выбора: значок, название, пояснение и галочка. Выбрать можно несколько
pub fn choice(ui: &mut Ui, icon: &str, name: &str, about: &str, on: bool, width: f32) -> Response {
    let t = cur();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 46.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, name));
    if ui.is_rect_visible(rect) {
        let (ctx, painter) = (ui.ctx(), ui.painter());
        let h = ease(ctx, resp.id.with("h"), resp.hovered(), t.btn_secs, OUT);
        let k = ease(ctx, resp.id.with("on"), on, 0.16, OUT);
        let r = CornerRadius::same(R_CTRL as u8);
        plate(ui, rect, R_CTRL, &blend(&t.btn, &t.btn_hi, h));
        painter.rect_filled(rect, r, with_alpha(t.accent, 0.12 * k));
        let edge = if resp.has_focus() { 1.0 } else { 0.8 * k };
        painter.rect_stroke(rect, r, Stroke::new(1.5, with_alpha(t.accent, edge)), StrokeKind::Inside);
        painter.text(egui::pos2(rect.left() + 21.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, icon_font(17.0), lerp(t.text_2, t.accent, k));
        // галочка: пустой квадрат показывает, что выбрать можно не одно
        let tick = Rect::from_center_size(egui::pos2(rect.right() - 18.0, rect.center().y), Vec2::splat(16.0));
        painter.rect_filled(tick, CornerRadius::same(5), with_alpha(t.accent, k));
        painter.rect_stroke(tick, CornerRadius::same(5), Stroke::new(1.0, with_alpha(t.text_2, 0.5 * (1.0 - k))), StrokeKind::Inside);
        if k > 0.0 {
            painter.text(tick.center(), egui::Align2::CENTER_CENTER, ic::CHECK, icon_font(10.0), with_alpha(readable(t.pane, t.accent), k));
        }
        let left = rect.left() + 40.0;
        let room = tick.left() - 8.0 - left;
        let name = truncated(painter, name, semi(13.0), t.text, room);
        let about = truncated(painter, about, FontId::proportional(11.5), t.text_2, room);
        let top = rect.center().y - (name.size().y + about.size().y) / 2.0;
        painter.galley(egui::pos2(left, top + name.size().y), about, t.text_2);
        painter.galley(egui::pos2(left, top), name, t.text);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Звёздочка закрепления: включили — подпрыгнула и налилась цветом. `id` — чья она: после закрепления строка переезжает
pub fn star(ui: &mut Ui, id: egui::Id, on: bool) -> Response {
    let t = cur();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(BTN_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, "Закрепить"));
    if ui.is_rect_visible(rect) {
        let (ctx, painter) = (ui.ctx(), ui.painter());
        let h = ease(ctx, resp.id.with("h"), resp.hovered(), t.btn_secs, OUT);
        painter.rect_filled(rect, CornerRadius::same(14), film((28.0 * h) as u8));
        let from = motion::mark(ui);
        if on && !t.light {
            let glow = Shadow { offset: [0, 0], blur: 12, spread: 0, color: with_alpha(t.star, 0.30) };
            painter.add(glow.as_shape(Rect::from_center_size(rect.center(), Vec2::splat(8.0)), CornerRadius::same(4)));
        }
        let (icon, col) = if on { (ic::STAR_FILL, t.star) } else { (ic::STAR, lerp(t.text_2, t.text, h)) };
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, icon, icon_font(14.0), col);
        motion::move_from(ui, from, motion::squeeze(rect, motion::pop(ctx, id.with("star"), on, t.pop_secs)));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Стрелка раскрытия высотой `2 * h`: `turn` 0 — вправо, 1 — вниз
fn chevron(painter: &egui::Painter, c: Pos2, h: f32, turn: f32, color: Color32) {
    let turn = if motion::calm() { turn.round() } else { turn };
    let (s, k) = (turn * std::f32::consts::FRAC_PI_2).sin_cos();
    let at = |x: f32, y: f32| c + Vec2::new(x * k - y * s, x * s + y * k);
    painter.add(Shape::line(vec![at(-h / 2.0, -h), at(h / 2.0, 0.0), at(-h / 2.0, h)], Stroke::new(1.3, color)));
}

/// Кнопка-стрелка: свернуть или раскрыть. `id` — что раскрывают
pub fn fold_button(ui: &mut Ui, id: egui::Id, open: bool) -> Response {
    fold(ui, id, open, "")
}

/// «▸ Файлы · 7»
pub fn disclosure(ui: &mut Ui, id: egui::Id, open: bool, text: &str) -> Response {
    fold(ui, id, open, text)
}

fn fold(ui: &mut Ui, id: egui::Id, open: bool, text: &str) -> Response {
    const W: f32 = 6.0;
    let r = button_with(ui, "", if text.is_empty() { 0.0 } else { W }, text, Look::Bare);
    let turn = ease(ui.ctx(), id.with("turn"), open, 0.18, OUT);
    let (x, h) = if text.is_empty() { (r.rect.center().x, 4.5) } else { (r.rect.left() + 10.0 + W / 2.0, 3.6) };
    chevron(ui.painter(), egui::pos2(x, r.rect.center().y + 0.8), h, turn, if r.hovered() { cur().text } else { cur().text_2 });
    r
}

/// Кнопка статуса: цветная точка, название и стрелка
pub fn status_button(ui: &mut Ui, text: &str, dot: Color32) -> Response {
    const D: f32 = 7.0;
    let r = button_with(ui, "", D, &format!("{text}      "), Look::Ghost);
    if ui.is_rect_visible(r.rect) {
        ui.painter().circle_filled(egui::pos2(r.rect.left() + 10.0 + D / 2.0, r.rect.center().y), D / 2.0, dot);
        ui.painter().text(egui::pos2(r.rect.right() - 14.0, r.rect.center().y + 0.5), egui::Align2::CENTER_CENTER, ic::DOWN, icon_font(8.0), text_2());
    }
    r
}

/// Тема картинкой: её фон, карточка, вкладка и главная кнопка
pub fn theme_card(ui: &mut Ui, of: &'static Theme, selected: bool, width: f32) -> Response {
    let t = cur();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 112.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, of.about));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let (p, ppp) = (ui.painter(), ui.pixels_per_point());
    let h = ease(ui.ctx(), resp.id.with("h"), resp.hovered(), t.btn_secs, OUT);
    let pic = rect.with_max_y(rect.top() + 86.0);
    let cr = CornerRadius::same(12);
    paint::preview(ui, pic, 12.0, of);
    let at = |x: f32, y: f32, w: f32, hh: f32| Rect::from_min_size(pic.min + Vec2::new(x, y), Vec2::new(w, hh));
    let w = pic.width();
    // шапка: значок, вкладка и главная кнопка
    logo::paint(ui, at(9.0, 9.0, 16.0, 16.0), of, 0.0, 1.0);
    let tab = at(29.0, 11.0, (w * 0.18).min(34.0), 12.0);
    gradient(p, tab, 6.0, &Ramp::two(tab, 135.0, of.tab.a, of.tab.b));
    let main_w = (w * 0.30).min(42.0);
    let main = at(w - 10.0 - main_w, 10.0, main_w, 14.0);
    let ramp = Ramp::new(main, 135.0, [(0.0, of.main.stops[0]), (of.main.mid, of.main.stops[1]), (1.0, of.main.stops[2])]);
    gradient(p, main, of.main.radius.min(7.0), &ramp);
    // карточка с названием и подписью
    let card = at(10.0, 34.0, w - 20.0, 42.0);
    gradient(p, card, 8.0, &Ramp::two(card, 180.0, of.card[0], of.card[1]));
    p.rect_stroke(card, CornerRadius::same(8), Stroke::new(1.0, of.edge), StrokeKind::Inside);
    p.add(paint::gloss_shape(ppp, card, 8.0, of.gloss));
    let bar = |x: f32, y: f32, w: f32, c: Color32| p.rect_filled(at(x, y, w, 4.0), CornerRadius::same(2), c);
    bar(20.0, 44.0, (w * 0.30).min(70.0), of.text);
    bar(20.0, 54.0, (w * 0.46).min(110.0), with_alpha(of.text_2, 0.7));
    for (i, x) in [20.0, 48.0, 76.0].into_iter().enumerate() {
        if x + 24.0 < w - 20.0 {
            let b = at(x, 63.0, 24.0, 8.0);
            p.rect_filled(b, CornerRadius::same(4), of.btn.a);
            p.rect_stroke(b, CornerRadius::same(4), Stroke::new(1.0, if i == 0 { of.edge_hi } else { of.btn.edge }), StrokeKind::Inside);
        }
    }
    let edge = if selected { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, lerp(film(34), film(90), h)) };
    p.rect_stroke(pic, cr, edge, if selected { StrokeKind::Outside } else { StrokeKind::Inside });
    let name = truncated(p, of.name, if selected { semi(13.0) } else { FontId::proportional(13.0) }, t.text, width - 24.0);
    let x = rect.center().x - name.size().x / 2.0 + if selected { 9.0 } else { 0.0 };
    if selected {
        p.text(egui::pos2(x - 11.0, rect.bottom() - 11.0), egui::Align2::CENTER_CENTER, ic::CHECK, icon_font(11.0), t.accent);
    }
    p.galley(egui::pos2(x, rect.bottom() - 11.0 - name.size().y / 2.0), name, t.text);
    resp.on_hover_text(of.about).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Ползунок: до ручки — акцентная полоска, справа — значение
pub fn slider(ui: &mut Ui, value: &mut u32, range: std::ops::RangeInclusive<u32>, suffix: &str) -> Response {
    let (lo, hi) = (*range.start(), *range.end());
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(170.0, BTN_H), Sense::click_and_drag());
    let (x0, x1) = (rect.left() + 8.0, rect.right() - 8.0);
    let mut v = (*value).clamp(lo, hi);
    if let Some(p) = resp.interact_pointer_pos() {
        resp.request_focus();
        v = lo + (((p.x - x0) / (x1 - x0)).clamp(0.0, 1.0) * (hi - lo) as f32).round() as u32;
    } else if resp.has_focus() {
        let keep = egui::EventFilter { horizontal_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, keep));
        let (l, r) = ui.input(|i| (i.num_presses(egui::Key::ArrowLeft) as u32, i.num_presses(egui::Key::ArrowRight) as u32));
        v = (v + r).saturating_sub(l).clamp(lo, hi);
    }
    if v != *value {
        *value = v;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), v as f64, suffix));
    let h = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered() || resp.dragged() || resp.has_focus());
    let (y, x) = (rect.center().y, x0 + (x1 - x0) * (v - lo) as f32 / (hi - lo).max(1) as f32);
    let rail = |a: f32, b: f32| Rect::from_min_max(egui::pos2(a, y - 2.0), egui::pos2(b, y + 2.0));
    ui.painter().rect_filled(rail(x0, x1), CornerRadius::same(2), film(40));
    ui.painter().rect_filled(rail(x0, x), CornerRadius::same(2), accent());
    ui.painter().circle_filled(egui::pos2(x, y), 7.0 + h, lerp(accent(), Color32::WHITE, if cur().light { 0.25 * h } else { 0.4 + 0.6 * h }));
    ui.label(egui::RichText::new(format!("{v}{suffix}")).color(text()));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Выпадающий список
pub fn combo(id: &str, width: f32, text: impl Into<egui::WidgetText>) -> egui::ComboBox<'_> {
    egui::ComboBox::from_id_salt(id).width(width).height(360.0).selected_text(text).icon(|ui, rect, v, _open| {
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, ic::DOWN, icon_font(12.0), v.fg_stroke.color);
    })
}

/// «1 файл», «2 файла», «5 файлов»
pub fn plural(n: usize, one: &str, few: &str, many: &str) -> String {
    let w = match (n % 10, n % 100) {
        (1, x) if x != 11 => one,
        (2..=4, x) if !(12..=14).contains(&x) => few,
        _ => many,
    };
    format!("{n} {w}")
}

/// Ширина кнопки с таким текстом — чтобы решить, что поместится в строку
pub fn button_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(13.0), Color32::PLACEHOLDER).size().x + 21.0
}

/// Ширина главной кнопки со значком
pub fn primary_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), semi(13.0), Color32::PLACEHOLDER).size().x + 43.0
}

/// Пункт меню со значком слева
pub fn menu_item(ui: &mut Ui, icon: &str, text: &str) -> Response {
    let label = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(13.0), Color32::PLACEHOLDER);
    // первый проход меню измеряет самый длинный пункт, дальше все пункты — такой ширины
    let own = (label.size().x + 46.0).max(180.0);
    let want = if ui.is_sizing_pass() { own } else { ui.available_width().max(own) };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(want, BTN_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    let painter = ui.painter();
    if resp.hovered() || resp.has_focus() {
        painter.rect_filled(rect, CornerRadius::same(R_ITEM as u8), film(30));
    }
    painter.text(egui::pos2(rect.left() + 18.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, icon_font(14.0), text_2());
    painter.galley(egui::pos2(rect.left() + 34.0, rect.center().y - label.size().y / 2.0), label, crate::theme::text());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Переключатель вкладок: дорожка, по которой переезжает подложка выбранной
pub fn segmented(ui: &mut Ui, id: &str, items: &[&str], current: usize) -> Option<usize> {
    segments(ui, id, items, current, f32::INFINITY, false)
}

/// Главные вкладки: подложка в цвете темы, ширина — не больше `max` (в узкой панели поля меньше)
pub fn tabs(ui: &mut Ui, id: &str, items: &[&str], current: usize, max: f32) -> Option<usize> {
    segments(ui, id, items, current, max, true)
}

/// Какой ширины получатся вкладки с обычными полями
pub fn tabs_width(ui: &Ui, items: &[&str]) -> f32 {
    items.iter().map(|t| ui.painter().layout_no_wrap(t.to_string(), semi(13.0), Color32::PLACEHOLDER).size().x + 24.0).sum::<f32>() + 4.0
}

fn segments(ui: &mut Ui, id: &str, items: &[&str], current: usize, max: f32, main: bool) -> Option<usize> {
    let t = cur();
    let pen = ui.painter().clone();
    let line = |s: &str, bold: bool| pen.layout_no_wrap(s.to_string(), if bold { semi(13.0) } else { FontId::proportional(13.0) }, Color32::PLACEHOLDER);
    // ширина — по жирному начертанию: при переключении соседние вкладки не сдвигаются
    let names: Vec<_> = items.iter().enumerate().map(|(i, s)| (split_count(s), i == current)).collect();
    let sizes: Vec<f32> = names.iter().map(|((n, c), _)| line(n, true).size().x + if c.is_empty() { 0.0 } else { line(c, false).size().x + 4.0 }).collect();
    let total: f32 = sizes.iter().sum();
    let pad = ((max - 4.0 - total) / items.len().max(1) as f32 - 1.0).clamp(8.0, 24.0);
    let widths: Vec<f32> = sizes.iter().map(|w| (w + pad).ceil()).collect();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(widths.iter().sum::<f32>() + 4.0, BTN_H), Sense::hover());
    let round = CornerRadius::same(14);
    let base = ui.scope_id().with(id);
    ui.painter().rect_filled(rect, round, t.track[0]);
    ui.painter().rect_stroke(rect, round, Stroke::new(1.0, t.track[1]), StrokeKind::Inside);
    // подложка едет: у пружинной кривой середина чуть перелетает
    let left: f32 = widths[..current.min(widths.len())].iter().sum();
    let (secs, curve) = t.slide;
    let x = motion::glide(ui.ctx(), base.with("x"), left, secs, curve);
    let w = motion::glide(ui.ctx(), base.with("w"), widths.get(current).copied().unwrap_or(0.0), secs, curve);
    let slot = |x: f32, w: f32| Rect::from_min_size(egui::pos2(rect.left() + 2.0 + x, rect.top() + 2.0), Vec2::new(w, rect.height() - 4.0));
    let on = slot(x.max(0.0), w).intersect(rect.shrink(2.0));
    let f = if main { t.tab } else { Fill { a: film(34), b: film(34), edge: film(26), text: t.text } };
    if main && t.tab_glow != Color32::TRANSPARENT {
        ui.painter().add(Shadow { offset: [0, 2], blur: 14, spread: 0, color: t.tab_glow }.as_shape(on, CornerRadius::same(12)));
    }
    plate(ui, on, 12.0, &f);
    let (mut at, mut out) = (0.0, None);
    for (i, (((name, count), _), w)) in names.into_iter().zip(widths).enumerate() {
        let r = slot(at, w);
        at += w;
        let resp = ui.interact(r, base.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, i == current, items[i]));
        let h = ease(ui.ctx(), resp.id.with("h"), resp.hovered(), t.btn_secs, OUT);
        // цвет текста меняется ровно тогда, когда под ним проезжает подложка
        let under = (r.intersect(on).width() / r.width()).clamp(0.0, 1.0);
        let idle = if main { t.btn.text } else { t.text_2 };
        let col = lerp(lerp(idle, t.text, h), f.text, under);
        let (name, count) = (line(name, i == current), (!count.is_empty()).then(|| line(count, false)));
        let width = name.size().x + count.as_ref().map_or(0.0, |c| c.size().x + 4.0);
        let p = egui::pos2(r.center().x - width / 2.0, r.center().y - name.size().y / 2.0);
        if let Some(c) = count {
            ui.painter().galley(p + Vec2::new(name.size().x + 4.0, 0.0), c, col.gamma_multiply(0.72));
        }
        ui.painter().galley(p, name, col);
        if resp.has_focus() {
            ui.painter().rect_stroke(r, CornerRadius::same(12), Stroke::new(1.5, t.accent), StrokeKind::Inside);
        }
        if resp.clicked() {
            out = Some(i);
        }
    }
    out
}

/// Маленькая метка: «STL», «Rust»
fn badge(painter: &egui::Painter, left_center: Pos2, text: &str, (fill, color): (Color32, Color32)) -> f32 {
    let g = painter.layout_no_wrap(text.to_string(), FontId::proportional(11.0), color);
    let rect = Rect::from_min_size(egui::pos2(left_center.x, left_center.y - 8.0), Vec2::new(g.size().x + 12.0, 16.0));
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    painter.galley(rect.center() - g.size() / 2.0, g, color);
    rect.width()
}

pub fn pill(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let w = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(11.0), color).size().x + 12.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 16.0), Sense::hover());
    badge(ui.painter(), rect.left_center(), text, (with_alpha(color, 0.16), color));
    resp
}

/// Плитка слева в строке: миниатюра файла, а если её нет — значок типа
pub fn tile(ui: &Ui, rect: Rect, kind: &str, thumb: Option<&egui::TextureHandle>) {
    let r = CornerRadius::same((rect.width() / 4.0).min(R_CTRL) as u8);
    match thumb {
        Some(t) => {
            ui.painter().rect_filled(rect, r, film(20));
            let size = t.resolution_vec2();
            let k = ((rect.width() - 2.0) / size.x).min((rect.height() - 2.0) / size.y);
            let at = Rect::from_center_size(rect.center(), size * k);
            egui::Image::new((t.id(), at.size())).corner_radius(r).paint_at(ui, at);
        }
        None => {
            let (fill, color) = palette::kind(kind, cur());
            ui.painter().rect_filled(rect, r, fill.gamma_multiply(0.75));
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, kind_icon(kind), icon_font(rect.width() * 0.46), color);
        }
    }
}

/// Содержимое одной строки списка
#[derive(Default)]
pub struct Row<'a> {
    pub kind: &'a str,
    pub thumb: Option<&'a egui::TextureHandle>,
    pub title: &'a str,
    /// куски названия, совпавшие с поиском
    pub marks: Vec<std::ops::Range<usize>>,
    pub strong: bool,
    /// вторая строчка
    pub sub: &'a str,
    /// куски второй строчки, совпавшие с поиском
    pub sub_marks: Vec<std::ops::Range<usize>>,
    /// в ней путь: длинный сокращается в середине, проект и последняя папка видны
    pub path: bool,
    /// метки после названия; true — предупреждение
    pub badges: &'a [(String, bool)],
    /// время или размер справа
    pub right: &'a str,
    pub hot: bool,
    pub selected: bool,
    /// ширина кнопок справа: под курсором и всегда видимых. Название и время уступают им место
    pub actions: f32,
    pub idle: f32,
    /// цветная точка на плитке — статус проекта
    pub dot: Option<Color32>,
    pub height: f32,
    pub indent: f32,
    /// шапка карточки: под курсором и при выборе выделяется вся карточка, а не строка
    pub head: bool,
}

/// Место для кнопок в строке; `full` — показать все, а не только постоянные
pub struct Spot {
    id: egui::Id,
    pub rect: Rect,
    pub full: bool,
}

/// Нарисовать строку. Возвращает отклик и место для кнопок (если их сейчас надо показать).
#[allow(deprecated)] // строка узнаётся по файлу, а не по месту в списке: иначе меню закрывалось бы при обновлении
pub fn row(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, d: &Row) -> (Response, Option<Spot>) {
    let t = cur();
    let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width(), d.height));
    let resp = ui.interact(rect, egui::Id::new(("row", id)), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, d.title));
    if !ui.is_rect_visible(rect) {
        return (resp, None);
    }
    let over = resp.contains_pointer() || resp.context_menu_opened() || egui::Popup::is_id_open(ui.ctx(), resp.id.with("menu"));
    let full = d.actions > 0.0 && (over || d.selected);
    let buttons = if full { d.actions } else { d.idle };
    let h = ease(ui.ctx(), resp.id.with("h"), over, t.btn_secs, OUT);
    let painter = ui.painter();
    let r = CornerRadius::same(R_CTRL as u8);
    if !d.head && h > 0.0 && !d.selected {
        painter.rect_filled(rect, r, film((20.0 * h) as u8));
    }
    if !d.head && d.selected {
        // без рамки: рядом кромка карточки, вышло бы две
        painter.rect_filled(rect, r, with_alpha(t.accent, 0.18));
    }
    let side = (d.height - 12.0).clamp(20.0, 40.0);
    let left = rect.left() + 8.0 + d.indent;
    let tile_rect = Rect::from_min_size(egui::pos2(left, rect.center().y - side / 2.0), Vec2::splat(side));
    tile(ui, tile_rect, d.kind, d.thumb);
    if let Some(c) = d.dot {
        let p = tile_rect.right_bottom() - Vec2::splat(3.0);
        painter.circle_filled(p, 5.5, t.pane);
        painter.circle_filled(p, 3.5, c);
    }

    let mut right = rect.right() - 8.0 - buttons;
    if !d.right.is_empty() && !full {
        let col = if d.hot { t.accent } else { t.text_2 };
        let g = painter.layout_no_wrap(d.right.to_string(), FontId::proportional(12.0), col);
        right -= g.size().x + if d.idle > 0.0 { 6.0 } else { 0.0 };
        painter.galley(egui::pos2(right, rect.center().y - g.size().y / 2.0), g, col);
    }
    right -= 10.0;
    let x = tile_rect.right() + 10.0;
    let badge_w: f32 = d.badges.iter().map(|b| painter.layout_no_wrap(b.0.clone(), FontId::proportional(11.0), t.text).size().x + 16.0).sum();
    let badge_w = if badge_w > (right - x) * 0.5 { 0.0 } else { badge_w };
    let font = if d.strong { semi(14.0) } else { FontId::proportional(13.0) };
    let title = marked(painter, d.title, &d.marks, font, t.text, right - x - badge_w);
    let y = if d.sub.is_empty() { rect.center().y } else { rect.center().y - 9.0 };
    let tw = title.size().x;
    painter.galley(egui::pos2(x, y - title.size().y / 2.0), title, t.text);
    if badge_w > 0.0 {
        let mut bx = x + tw + 8.0;
        for (b, warn) in d.badges {
            let colors = if *warn { (with_alpha(orange(), 0.16), orange()) } else { palette::kind(d.kind, t) };
            bx += badge(painter, egui::pos2(bx, y + 0.5), b, colors) + 4.0;
        }
    }
    if !d.sub.is_empty() {
        let font = FontId::proportional(12.0);
        let fits = |s: &str| painter.layout_no_wrap(s.into(), font.clone(), t.text_2).size().x <= right - x;
        let g = if d.path {
            truncated(painter, &short_path(d.sub, true, "", fits), font.clone(), t.text_2, right - x)
        } else {
            marked(painter, d.sub, &d.sub_marks, font.clone(), t.text_2, right - x)
        };
        painter.galley(egui::pos2(x, rect.center().y + 9.0 - g.size().y / 2.0), g, t.text_2);
    }
    let spot = (buttons > 0.0).then(|| Spot {
        id: resp.id.with("actions"),
        rect: Rect::from_min_max(egui::pos2(rect.right() - 6.0 - buttons, rect.top()), egui::pos2(rect.right() - 6.0, rect.bottom())),
        full,
    });
    (resp.on_hover_cursor(egui::CursorIcon::PointingHand), spot)
}

/// Кнопки поверх строки, справа налево. Узнаются по строке, а не по месту: список обновился между нажатием
/// и отпусканием кнопки мыши — сработает та строка, на которой нажали, а не соседняя
pub fn row_actions(ui: &mut Ui, spot: &Spot, add: impl FnOnce(&mut Ui)) {
    let place = egui::UiBuilder::new().scope_id(spot.id).max_rect(spot.rect).layout(egui::Layout::right_to_left(egui::Align::Center));
    ui.scope_builder(place, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        add(ui);
    });
}

/// Кнопка «⋯» строки и её меню
pub fn row_menu(ui: &mut Ui, row: &Response, add: impl FnOnce(&mut Ui)) {
    let b = icon_button(ui, ic::MORE);
    egui::Popup::menu(&b).id(row.id.with("menu")).show(add);
}

/// Путь, который не влез, сокращаем до «… / папка»: последние папки важнее. `first` — оставить и самую первую,
/// `end` — что приписать после пути
pub fn short_path(path: &str, first: bool, end: &str, fits: impl Fn(&str) -> bool) -> String {
    let sep = [" / ", "\\"].into_iter().find(|s| path.contains(s)).unwrap_or("/");
    let head = path.find(sep).filter(|_| first).map_or(0, |i| i + sep.len());
    let (head, mut rest) = path.split_at(head);
    let mut s = format!("{path}{end}");
    while !fits(&s) {
        let Some((_, r)) = rest.split_once(sep) else { break };
        rest = r;
        s = format!("{head}…{sep}{rest}{end}");
    }
    s
}

pub fn truncated(painter: &egui::Painter, text: &str, font: FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(16.0));
    painter.layout_job(job)
}

/// Текст с подсвеченными совпадениями, обрезанный по ширине
fn marked(painter: &egui::Painter, title: &str, marks: &[std::ops::Range<usize>], font: FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    if marks.is_empty() {
        return truncated(painter, title, font, color, width);
    }
    let mut job = egui::text::LayoutJob::default();
    let plain = egui::TextFormat::simple(font.clone(), color);
    let hit = egui::TextFormat { color: accent(), font_id: FontId::new(font.size, semibold()), ..Default::default() };
    let mut at = 0;
    for m in marks {
        job.append(&title[at..m.start], 0.0, plain.clone());
        job.append(&title[m.clone()], 0.0, hit.clone());
        at = m.end;
    }
    job.append(&title[at..], 0.0, plain);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(16.0));
    painter.layout_job(job)
}

/// Подложка-карточка под содержимым
pub fn card_frame(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> Rect {
    let bg = ui.painter().add(Shape::Noop);
    let rect = egui::Frame::new().inner_margin(Margin::same(4)).show(ui, add).response.rect;
    ui.painter().set(bg, paint::card_shape(ui.ctx(), rect, R_CARD, 0.0, None));
    rect
}

/// Какой высоты карточка была в прошлый раз при той же ширине
pub fn card_height(ui: &Ui, id: egui::Id) -> Option<f32> {
    let last: Rect = ui.data(|d| d.get_temp(id.with("rect")))?;
    ((last.width() - ui.available_width()).abs() < 0.5).then(|| last.height())
}

/// Карточка списка: под курсором приподнимается, кромка светлеет. `id` — чья она: место в списке меняется
pub fn card(ui: &mut Ui, id: egui::Id, pad: i8, selected: bool, add: impl FnOnce(&mut Ui)) -> Rect {
    let t = cur();
    // где карточка была в прошлом кадре и куда смотрел курсор, пока был над ней
    let (last, seen): (Option<Rect>, Option<Pos2>) = ui.data(|d| (d.get_temp(id.with("rect")), d.get_temp(id.with("at"))));
    let over = last.is_some_and(|r| ui.rect_contains_pointer(r));
    let at = if over { ui.input(|i| i.pointer.hover_pos()) } else { seen };
    let h = ease(ui.ctx(), id.with("hover"), over, t.lift_secs, SETTLE);
    let from = motion::mark(ui);
    let bg = ui.painter().add(Shape::Noop);
    let rect = egui::Frame::new().inner_margin(Margin::same(pad)).show(ui, add).response.rect;
    if ui.is_rect_visible(rect) {
        ui.painter().set(bg, paint::card_shape(ui.ctx(), rect, R_CARD, h, at));
        if selected {
            ui.painter().rect_stroke(rect, CornerRadius::same(R_CARD as u8), Stroke::new(1.5, t.accent), StrokeKind::Inside);
        }
        motion::move_from(ui, from, motion::lift(ui, t.lift, h));
    }
    ui.data_mut(|d| {
        d.insert_temp(id.with("rect"), rect);
        if let (true, Some(p)) = (over, at) {
            d.insert_temp(id.with("at"), p);
        }
    });
    rect
}

/// Поле поиска со значком и крестиком
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    let t = cur();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
    let clear = Rect::from_center_size(egui::pos2(rect.right() - 18.0, rect.center().y), Vec2::splat(BTN_H));
    let field = Rect::from_min_max(egui::pos2(rect.left() + 36.0, rect.top()), egui::pos2(clear.left() - 2.0, rect.bottom()));
    let bg = ui.painter().add(Shape::Noop);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(field));
    let resp = inner.add(
        egui::TextEdit::singleline(text)
            .font(FontId::proportional(14.0))
            .frame(egui::Frame::new().inner_margin(Margin::symmetric(0, 8)))
            .desired_width(field.width()),
    );
    if text.is_empty() {
        // своя подсказка: у egui она начинается ровно под курсором, и тот перечёркивает первую букву
        ui.painter().text(egui::pos2(field.left() + 4.0, rect.center().y), egui::Align2::LEFT_CENTER, hint, FontId::proportional(14.0), t.text_2);
    }
    let r = CornerRadius::same(R_CTRL as u8);
    let k = ease(ui.ctx(), resp.id.with("f"), resp.has_focus(), 0.2, OUT);
    let ring = |rect: Rect, r: CornerRadius, w: f32, c: Color32| egui::epaint::RectShape::stroke(rect, r, Stroke::new(w, c), StrokeKind::Inside);
    ui.painter().set(bg, Shape::Vec(vec![
        // мягкое кольцо вокруг поля, пока в него печатают
        ring(rect.expand(3.0 * k), CornerRadius::same(R_CTRL as u8 + 3), 3.0, with_alpha(t.accent, 0.18 * k)).into(),
        egui::epaint::RectShape::filled(rect, r, t.track[0]).into(),
        ring(rect, r, 1.0, lerp(t.track[1], t.accent, 0.85 * k)).into(),
    ]));
    ui.painter().text(egui::pos2(rect.left() + 19.0, rect.center().y), egui::Align2::CENTER_CENTER, ic::SEARCH, icon_font(15.0), t.text_2);
    // щелчок по лупе или краю поля — тоже в поле
    if ui.interact(rect.with_max_x(field.left()), resp.id.with("lens"), Sense::click()).clicked() {
        resp.request_focus();
    }
    if !text.is_empty() {
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(clear));
        if icon_button(&mut corner, ic::CLOSE).on_hover_text("Очистить (Esc)").clicked() {
            text.clear();
            resp.request_focus();
        }
    }
    resp
}

/// Язычок выдвижной панели: градиент темы и шеврон; точка — появилось что-то новое
pub fn paint_tab(painter: &egui::Painter, rect: Rect, hover: f32, pointing_left: bool, news: bool) {
    let f = &cur().flap;
    let rect = rect.with_min_x(rect.left() + 2.0 - 2.0 * hover); // под курсором чуть выдвигается
    let a = lerp(f.a, Color32::WHITE, 0.2 * hover);
    painter.add(paint::gradient_shape(painter.pixels_per_point(), rect, [R_CTRL, 0.0, 0.0, R_CTRL], &Ramp::two(rect, 166.0, a, f.b)));
    let c = rect.center();
    let (dx, dy) = (2.5, 5.0);
    let dir = if pointing_left { 1.0 } else { -1.0 };
    let pts = vec![egui::pos2(c.x + dx * dir, c.y - dy), egui::pos2(c.x - dx * dir, c.y), egui::pos2(c.x + dx * dir, c.y + dy)];
    painter.add(Shape::line(pts, Stroke::new(2.0, f.text)));
    if news {
        let p = egui::pos2(c.x, rect.top() + 14.0);
        painter.circle_filled(p, 4.0, f.text);
        painter.circle_filled(p, 2.5, if cur().light { cur().star } else { Color32::WHITE });
    }
}

/// Пояснение прямо на фоне панели
pub fn note(ui: &mut Ui, text: &str) -> Response {
    let at = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 16.0));
    let color = over_light(ui, at, cur().text_2);
    ui.add(egui::Label::new(egui::RichText::new(text).color(color)).wrap())
}

/// Заголовок раздела списка
pub fn section(ui: &mut Ui, text: &str) {
    let width = (text.chars().count() as f32 * 7.0).min(ui.available_width());
    let at = Rect::from_min_size(ui.cursor().min, Vec2::new(width, 16.0));
    let color = over_light(ui, at, cur().section);
    ui.label(egui::RichText::new(text).font(semi(12.0)).color(color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_paths_keep_the_last_folder() {
        let fits = |n: usize| move |s: &str| s.chars().count() <= n;
        assert_eq!(short_path("Проект / a / b", true, "", fits(20)), "Проект / a / b");
        assert_eq!(short_path("Проект / первая / вторая / печать", true, "", fits(24)), "Проект / … / печать");
        assert_eq!(short_path("первая / вторая / печать", false, " · 4", fits(16)), "… / печать · 4");
        assert_eq!(short_path(r"C:\Users\me\Downloads\new", true, "", fits(20)), r"C:\…\Downloads\new");
        assert_eq!(short_path("одна очень длинная папка", true, "", fits(5)), "одна очень длинная папка");
    }

    /// Диалог растёт и ужимается вместе с содержимым, но не вылезает за панель
    #[test]
    fn dialog_fits_its_content() {
        let ctx = egui::Context::default();
        setup_style(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 800.0));
        let height = |lines: usize| {
            for _ in 0..6 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    dialog(ui.ctx(), "Проба", 400.0, None, |ui| {
                        for i in 0..lines {
                            ui.horizontal(|ui| ui.label(format!("строка {i}")));
                        }
                    });
                });
                out.textures_delta.clear();
            }
            ctx.memory(|m| m.areas().top_layer_id(egui::Order::Middle).and_then(|l| m.area_rect(l.id))).unwrap().height()
        };
        let (few, many, again) = (height(3), height(100), height(3));
        assert!(few < 260.0, "три строки: {few}");
        assert!(many > 700.0 && many <= screen.height(), "сто строк: {many}");
        assert!((again - few).abs() < 2.0, "ужался обратно: {again} вместо {few}");
    }

    /// Знака нет в шрифте — на экране пустой квадрат вместо буквы. Проверяем все строки программы
    #[test]
    fn every_character_of_the_interface_can_be_drawn() {
        fn literals(code: &str) -> Vec<String> {
            let (mut out, mut it) = (Vec::new(), code.chars().peekable());
            while let Some(c) = it.next() {
                match c {
                    '/' if it.peek() == Some(&'/') => while it.next_if(|c| *c != '\n').is_some() {},
                    '\'' if it.peek() == Some(&'"') => _ = it.next(), // символ '"' — не начало строки
                    '"' => {
                        let mut s = String::new();
                        while let Some(c) = it.next_if(|c| *c != '"') {
                            if c == '\\' { _ = it.next() } else { s.push(c) }
                        }
                        it.next();
                        out.push(s);
                    }
                    _ => {}
                }
            }
            out
        }
        let ctx = egui::Context::default();
        setup_style(&ctx);
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let mut missing = Vec::new();
        for f in walkdir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")) {
            let code = std::fs::read_to_string(&f).unwrap();
            for s in literals(code.split("#[cfg(test)]").next().unwrap()) {
                let bad: String = s.chars().filter(|c| !c.is_ascii() && !ctx.fonts_mut(|f| f.has_glyph(&FontId::proportional(14.0), *c))).collect();
                if !bad.is_empty() {
                    missing.push(format!("{}: «{bad}» в «{s}»", f.file_name().unwrap().to_string_lossy()));
                }
            }
        }
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }

    fn walkdir(dir: &std::path::Path) -> Vec<PathBuf> {
        let (dirs, files): (Vec<_>, Vec<_>) = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).partition(|p| p.is_dir());
        dirs.iter().flat_map(|d| walkdir(d)).chain(files).collect()
    }

    /// Каждая подпись каждой темы читается на своём фоне — и там, где его ярче всего освещает свет. Контраст по WCAG
    #[test]
    fn every_text_is_readable_in_every_theme() {
        let over = |c: Color32, bg: Color32| {
            let k = 1.0 - c.a() as f32 / 255.0;
            let m = |c: u8, bg: u8| (c as f32 + bg as f32 * k).round().min(255.0) as u8;
            Color32::from_rgb(m(c.r(), bg.r()), m(c.g(), bg.g()), m(c.b(), bg.b()))
        };
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(540.0, 1000.0));
        let mut bad: Vec<String> = Vec::new();
        for t in &THEMES {
            set(t.id);
            let mut low: std::collections::BTreeMap<String, f32> = Default::default();
            let mut check = |what: &str, c: Color32, bg: Color32, need: f32| {
                let v = contrast(over(c, bg), bg);
                if v < need {
                    let e = low.entry(format!("{what} (надо {need})")).or_insert(v);
                    *e = e.min(v);
                }
            };
            // фон в разные моменты дрейфа
            for time in [0.0, 12.0, 24.0, 40.0] {
                let bd = Backdrop::new(&ctx, rect, 1.0, Some(time), 0.0);
                for p in (0..=36).flat_map(|i| (0..=50).map(move |j| egui::pos2(15.0 * i as f32, 20.0 * j as f32))) {
                    let bg = bd.at(p);
                    for (card, hi) in [(t.card[0], false), (t.card[1], false), (t.card_hi[0], true), (t.card_hi[1], true)] {
                        let bg = over(card, bg);
                        check("название в карточке", t.text, bg, 7.0);
                        check("вторая строка в карточке", t.text_2, bg, 4.5);
                        check("акцент в карточке", t.accent, bg, 4.5);
                        check("кнопка", t.btn.text, over(t.btn.a, bg), 4.5);
                        if hi {
                            check("кнопка под курсором", t.btn_hi.text, over(t.btn_hi.a, bg), 4.5);
                        }
                        for kind in ["Rust", "DWG", "KiCad", "PDF", "Код", "3D", "Макет", "Docs", "Фото", "Папка", "git"] {
                            let (fill, c) = palette::kind(kind, t);
                            check(&format!("метка {kind}"), c, over(fill, bg), 4.5);
                        }
                    }
                    check("подсказка в поиске", t.text_2, over(t.track[0], bg), 4.5);
                    check("вкладка", t.btn.text, over(t.track[0], bg), 4.5);
                    check("заголовок раздела", readable(t.section, bg), bg, 4.5);
                    check("кнопка без фона", readable(t.text_2, bg), bg, 4.5);
                    for (what, f) in [("выбранная вкладка", &t.tab), ("выбранный фильтр", &t.chip)] {
                        for k in [0.2, 0.5, 0.8] {
                            check(what, f.text, over(lerp(f.a, f.b, k), bg), 4.5);
                        }
                    }
                }
            }
            for (what, c) in ["получилось", "внимание", "ошибка"].iter().zip(palette::signal(t)) {
                check(what, c, t.pane, 4.5);
            }
            check("меню", t.text, t.pane, 7.0);
            check("значки меню", t.text_2, t.pane, 4.5);
            check("ссылка в окне", t.accent, t.pane, 4.5);
            let main = Ramp::new(Rect::from_min_size(Pos2::ZERO, Vec2::new(120.0, BTN_H)), 135.0, [(0.0, t.main.stops[0]), (t.main.mid, t.main.stops[1]), (1.0, t.main.stops[2])]);
            // слева на кнопке плюс, а не буквы: значку хватает 3
            for (x, need) in [(14.0, 3.0), (32.0, 4.5), (70.0, 4.5), (106.0, 4.5)] {
                check("главная кнопка", t.main.text, main.at(egui::pos2(x, BTN_H / 2.0)), need);
            }
            check("стрелка на язычке", t.flap.text, lerp(t.flap.a, t.flap.b, 0.5), 4.5);
            for bg in t.logo.bg {
                check("логотип", t.logo.main, over(bg, t.base[1]), 4.5);
                check("дуга логотипа", t.logo.accent, over(bg, t.base[1]), 3.0);
            }
            bad.extend(low.into_iter().map(|(what, v)| format!("{}: {what} — {v:.2}", t.id)));
        }
        set(THEMES[0].id);
        assert!(bad.is_empty(), "\n{}", bad.join("\n"));
    }
}
