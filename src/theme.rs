//! Внешний вид: стекло (полупрозрачный фон + размытие Windows), градиенты, мягкие анимации.
//! Шрифт — системный Segoe UI.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Mesh, Pos2,
    Rect, Response, Sense, Shadow, Shape, Stroke, TextStyle, Ui, Vec2,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

pub const TEXT: Color32 = Color32::from_rgb(0xF5, 0xF5, 0xF7);
pub const TEXT_2: Color32 = Color32::from_rgb(0xA1, 0xA1, 0xAA);
pub const GREEN: Color32 = Color32::from_rgb(0x30, 0xD1, 0x58);
pub const ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x0A);
pub const RED: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);
pub const PURPLE: Color32 = Color32::from_rgb(0xBF, 0x5A, 0xF2);
pub const TEAL: Color32 = Color32::from_rgb(0x64, 0xD2, 0xFF);
pub const YELLOW: Color32 = Color32::from_rgb(0xFF, 0xD6, 0x0A);
pub const PINK: Color32 = Color32::from_rgb(0xFF, 0x37, 0x5F);
pub const BLUE: Color32 = Color32::from_rgb(0x0A, 0x84, 0xFF);
pub const GRAY: Color32 = Color32::from_rgb(0x8E, 0x8E, 0x93);
/// Фон карточек и полей текущей схемы
pub fn card() -> Color32 {
    accent().card
}
pub fn card_hi() -> Color32 {
    accent().card_hi
}

// ------------------------------------------------------------------ акцент

/// Цветовая схема.
/// `a` → `b` — градиент кнопок и язычка; `glow1..3` — пятна «авроры» на фоне;
/// `bg_top`/`bg_bottom` — тонировка стекла.
#[derive(Clone, Copy)]
pub struct Accent {
    pub a: Color32,
    pub b: Color32,
    pub glow1: Color32,
    pub glow2: Color32,
    pub glow3: Color32,
    pub bg_top: Color32,
    pub bg_bottom: Color32,
    /// фон карточек, полей и кнопок (может быть полупрозрачным — тогда сквозь него видно свечение фона)
    pub card: Color32,
    pub card_hi: Color32,
    /// яркость свечения фона (1 — спокойно, 2 — ярко, как тёплое стекло)
    pub glow: f32,
}

/// Тёмные карточки по умолчанию
const CARD_DARK: Color32 = rgb(0x0C, 0x0B, 0x0D);
const CARD_DARK_HI: Color32 = rgb(0x1A, 0x17, 0x1B);
/// полупрозрачный цвет (premultiplied) для const-таблицы
const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_premultiplied((r as u16 * a as u16 / 255) as u8, (g as u16 * a as u16 / 255) as u8, (b as u16 * a as u16 / 255) as u8, a)
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const ACCENTS: [(&str, &str, Accent); 8] = [
    // «Сумерки»: дымчатый графит с приглушённым лиловым, чёрные карточки
    ("dusk", "Сумерки", Accent {
        a: rgb(0xD9, 0xAF, 0xCF), b: rgb(0x8A, 0x63, 0x83),
        glow1: rgb(0x9A, 0x74, 0x92), glow2: rgb(0x5C, 0x46, 0x58), glow3: rgb(0xC9, 0x9B, 0xBE),
        bg_top: rgb(0x3A, 0x33, 0x38), bg_bottom: rgb(0x1B, 0x18, 0x1B),
        card: CARD_DARK, card_hi: CARD_DARK_HI,
        glow: 1.0,
    }),
    // «Янтарь»: тёплое стекло — шоколад внизу, золото сверху, полупрозрачные карточки
    ("amber", "Янтарь", Accent {
        a: rgb(0xFA, 0xD9, 0xA4), b: rgb(0xE8, 0x93, 0x45),
        glow1: rgb(0xF2, 0xA9, 0x4E), glow2: rgb(0xC8, 0x5A, 0x6E), glow3: rgb(0xFF, 0xD7, 0x6A),
        bg_top: rgb(0x5C, 0x3E, 0x2A), bg_bottom: rgb(0x16, 0x10, 0x0F),
        card: rgba(0x1C, 0x13, 0x10, 0xC8), card_hi: rgba(0x3A, 0x28, 0x1E, 0xD8),
        glow: 2.2,
    }),
    // «Индиго»: почти чёрный синий, неоновые фиолетовые акценты
    ("indigo", "Индиго", Accent {
        a: rgb(0xB4, 0x9C, 0xFF), b: rgb(0x63, 0x5B, 0xF0),
        glow1: rgb(0x6D, 0x3D, 0xE8), glow2: rgb(0x3F, 0x45, 0xD8), glow3: rgb(0xC0, 0x84, 0xFC),
        bg_top: rgb(0x0E, 0x0E, 0x1C), bg_bottom: rgb(0x07, 0x07, 0x0F),
        card: rgb(0x11, 0x11, 0x1F), card_hi: rgb(0x1E, 0x1C, 0x36),
        glow: 1.4,
    }),
    ("aurora", "Аврора", Accent {
        a: rgb(0x2E, 0xE6, 0xC5), b: rgb(0x7C, 0x5C, 0xFF),
        glow1: rgb(0x14, 0xC8, 0xB0), glow2: rgb(0x6D, 0x4B, 0xFF), glow3: rgb(0xFF, 0x4F, 0xC8),
        bg_top: rgb(0x0C, 0x10, 0x1C), bg_bottom: rgb(0x0E, 0x0A, 0x1E),
        card: CARD_DARK, card_hi: CARD_DARK_HI,
        glow: 1.0,
    }),
    ("sunset", "Закат", Accent {
        a: rgb(0xFF, 0xB3, 0x47), b: rgb(0xFF, 0x4E, 0x7A),
        glow1: rgb(0xFF, 0x7A, 0x45), glow2: rgb(0xE0, 0x3B, 0x8B), glow3: rgb(0x7A, 0x3C, 0xFF),
        bg_top: rgb(0x14, 0x0C, 0x14), bg_bottom: rgb(0x1A, 0x0B, 0x12),
        card: CARD_DARK, card_hi: CARD_DARK_HI,
        glow: 1.0,
    }),
    ("ocean", "Океан", Accent {
        a: rgb(0x00, 0xE0, 0xFF), b: rgb(0x33, 0x5C, 0xFF),
        glow1: rgb(0x00, 0xB4, 0xE6), glow2: rgb(0x22, 0x4C, 0xFF), glow3: rgb(0x00, 0xF0, 0xA8),
        bg_top: rgb(0x07, 0x10, 0x1C), bg_bottom: rgb(0x06, 0x0C, 0x1A),
        card: CARD_DARK, card_hi: CARD_DARK_HI,
        glow: 1.0,
    }),
    ("lime", "Неон", Accent {
        a: rgb(0xC6, 0xFF, 0x3D), b: rgb(0x1F, 0xD1, 0x7A),
        glow1: rgb(0x7D, 0xE8, 0x3A), glow2: rgb(0x00, 0xC2, 0x8E), glow3: rgb(0xE8, 0xFF, 0x5A),
        bg_top: rgb(0x0B, 0x12, 0x0E), bg_bottom: rgb(0x08, 0x10, 0x0C),
        card: CARD_DARK, card_hi: CARD_DARK_HI,
        glow: 1.0,
    }),
    ("mono", "Графит", Accent {
        a: rgb(0xF5, 0xF5, 0xF7), b: rgb(0x9A, 0x9A, 0xA3),
        glow1: rgb(0x8E, 0x8E, 0x99), glow2: rgb(0x5A, 0x5A, 0x66), glow3: rgb(0xC8, 0xC8, 0xD2),
        bg_top: rgb(0x16, 0x16, 0x18), bg_bottom: rgb(0x0F, 0x0F, 0x11),
        card: CARD_DARK, card_hi: CARD_DARK_HI,
        glow: 1.0,
    }),
];

/// Цвет текста на акцентной кнопке (на светлых схемах — тёмный)
pub fn on_accent() -> Color32 {
    // яркость середины градиента
    let acc = accent();
    let m = lerp(acc.a, acc.b, 0.5);
    let luma = 0.299 * m.r() as f32 + 0.587 * m.g() as f32 + 0.114 * m.b() as f32;
    if luma > 170.0 { Color32::from_rgb(0x10, 0x12, 0x16) } else { Color32::WHITE }
}

static ACCENT_IDX: AtomicU8 = AtomicU8::new(0);

pub fn set_accent(id: &str) {
    let i = ACCENTS.iter().position(|(k, _, _)| *k == id).unwrap_or(0);
    ACCENT_IDX.store(i as u8, Ordering::Relaxed);
}

pub fn accent() -> Accent {
    ACCENTS[ACCENT_IDX.load(Ordering::Relaxed) as usize % ACCENTS.len()].2
}

// ------------------------------------------------------------------ цвета

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    // Color32 хранит premultiplied — смешивать так корректно
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

pub fn white(a: u8) -> Color32 {
    Color32::from_white_alpha(a)
}

pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

/// Цвет метки типа проекта/файла
pub fn kind_color(kind: &str) -> Color32 {
    match kind {
        "ESP-IDF" | "PlatformIO" | "Arduino" | "STM32Cube" | "Make" => ORANGE,
        "KiCad" | "Sprint Layout" | "Gerber" | "Proteus" => GREEN,
        "3D" => PURPLE,
        "PDF" => RED,
        "Corel" => YELLOW,
        "Docs" => BLUE,
        "DWG" => TEAL,
        "Фото" => PINK,
        "Прошивка" => ORANGE,
        "Rust" | "Flutter" => TEAL,
        _ => GRAY,
    }
}

pub fn status_color(s: crate::project::Status) -> Color32 {
    use crate::project::Status;
    match s {
        Status::Active => GREEN,
        Status::Waiting => ORANGE,
        Status::Archive => GRAY,
        Status::None => Color32::from_rgb(0x63, 0x63, 0x68),
    }
}

// ------------------------------------------------------------------ шрифты

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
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
    let mut semi = Vec::new();
    if let Some(b) = load_font(&["seguisb.ttf", "Inter-SemiBold.otf"]) {
        fonts.font_data.insert("ui_semibold".into(), Arc::new(FontData::from_owned(b)));
        semi.push("ui_semibold".to_string());
    }
    semi.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(semibold(), semi);
    if let Some(b) = load_font(&["CascadiaMono.ttf", "consola.ttf", "DejaVuSansMono.ttf"]) {
        fonts.font_data.insert("mono".into(), Arc::new(FontData::from_owned(b)));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "mono".into());
    }
    ctx.set_fonts(fonts);
}

// ------------------------------------------------------------------ стиль

pub fn setup_style(ctx: &egui::Context) {
    setup_fonts(ctx);
    apply_visuals(ctx);
}

/// Вызывать заново при смене акцента
pub fn apply_visuals(ctx: &egui::Context) {
    let acc = accent();
    ctx.global_style_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(20.0, semibold())),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(13.5)),
            (TextStyle::Small, FontId::proportional(11.5)),
            (TextStyle::Monospace, FontId::monospace(12.5)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(8.0, 6.0);
        s.button_padding = egui::vec2(12.0, 5.0);
        s.interact_size.y = 28.0;
        s.window_margin = Margin::same(18);
        s.menu_margin = Margin::same(6);
        style.animation_time = 0.15;

        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = Color32::TRANSPARENT; // фон рисуем сами (стекло + градиент)
        v.window_fill = Color32::from_rgb(0x12, 0x10, 0x13);
        v.extreme_bg_color = card(); // поля ввода
        v.text_edit_bg_color = Some(card());
        v.faint_bg_color = white(8);
        v.hyperlink_color = acc.a;
        v.warn_fg_color = ORANGE;
        v.error_fg_color = RED;
        v.window_corner_radius = CornerRadius::same(20);
        v.menu_corner_radius = CornerRadius::same(14);
        v.window_stroke = Stroke::new(1.0, white(26));
        v.window_shadow = Shadow { offset: [0, 14], blur: 40, spread: 0, color: Color32::from_black_alpha(140) };
        v.popup_shadow = Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(120) };
        v.selection.bg_fill = with_alpha(acc.b, 0.75);
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.collapsing_header_frame = false;
        v.indent_has_left_vline = false;

        let r = CornerRadius::same(12);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = Color32::TRANSPARENT;
        w.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
        w.noninteractive.bg_stroke = Stroke::new(1.0, white(18));
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        w.noninteractive.corner_radius = r;

        for (wv, fill, stroke, fg) in [
            (&mut w.inactive, card(), white(34), TEXT),
            (&mut w.hovered, card_hi(), with_alpha(acc.a, 0.55), Color32::WHITE),
            (&mut w.active, lerp(card_hi(), acc.b, 0.35), acc.a, Color32::WHITE),
            (&mut w.open, card_hi(), white(50), TEXT),
        ] {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.bg_stroke = Stroke::new(1.0, stroke);
            wv.fg_stroke = Stroke::new(1.5, fg);
            wv.corner_radius = r;
            wv.expansion = 0.0;
        }
    });
}

// ------------------------------------------------------------------ градиенты

fn rrect_points(rect: Rect, r: [f32; 4]) -> Vec<Pos2> {
    // r: [nw, ne, se, sw]
    let mut pts = Vec::with_capacity(48);
    let max_r = rect.width().min(rect.height()) / 2.0;
    let corner = |pts: &mut Vec<Pos2>, c: Pos2, rad: f32, a0: f32| {
        let rad = rad.min(max_r);
        if rad <= 0.5 {
            pts.push(c);
            return;
        }
        // чем больше радиус, тем больше точек — иначе скругление «гранёное»
        let n = ((rad / 1.5).ceil() as usize).clamp(6, 24);
        for i in 0..=n {
            let a = a0 + std::f32::consts::FRAC_PI_2 * i as f32 / n as f32;
            pts.push(egui::pos2(c.x + rad * a.cos(), c.y + rad * a.sin()));
        }
    };
    let [nw, ne, se, sw] = r.map(|x| x.min(max_r));
    use std::f32::consts::PI;
    corner(&mut pts, if nw > 0.5 { egui::pos2(rect.left() + nw, rect.top() + nw) } else { rect.left_top() }, nw, PI);
    corner(&mut pts, if ne > 0.5 { egui::pos2(rect.right() - ne, rect.top() + ne) } else { rect.right_top() }, ne, 1.5 * PI);
    corner(&mut pts, if se > 0.5 { egui::pos2(rect.right() - se, rect.bottom() - se) } else { rect.right_bottom() }, se, 0.0);
    corner(&mut pts, if sw > 0.5 { egui::pos2(rect.left() + sw, rect.bottom() - sw) } else { rect.left_bottom() }, sw, 0.5 * PI);
    pts
}

/// Скруглённый прямоугольник с вертикальным градиентом (сверху `top`, снизу `bottom`).
pub fn gradient_rrect(rect: Rect, r: [f32; 4], top: Color32, bottom: Color32) -> Shape {
    gradient_rrect_dir(rect, r, top, bottom, Vec2::new(0.0, 1.0))
}

/// Диагональный градиент слева-сверху → справа-снизу
pub fn gradient_rrect_diag(rect: Rect, r: [f32; 4], from: Color32, to: Color32) -> Shape {
    gradient_rrect_dir(rect, r, from, to, Vec2::new(1.0, 0.45).normalized())
}

/// Градиент вдоль направления `dir`
pub fn gradient_rrect_dir(rect: Rect, r: [f32; 4], c0: Color32, c1: Color32, dir: Vec2) -> Shape {
    let pts = rrect_points(rect, r);
    let mut mesh = Mesh::default();
    // проекции углов на направление — чтобы градиент шёл ровно от края до края
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let proj = |p: Pos2| p.to_vec2().dot(dir);
    let lo = corners.iter().map(|c| proj(*c)).fold(f32::INFINITY, f32::min);
    let hi = corners.iter().map(|c| proj(*c)).fold(f32::NEG_INFINITY, f32::max);
    let col = |p: Pos2| lerp(c0, c1, (proj(p) - lo) / (hi - lo).max(1.0));
    mesh.colored_vertex(rect.center(), col(rect.center()));
    for p in &pts {
        mesh.colored_vertex(*p, col(*p));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    // сглаживание краёв: тонкое кольцо, уходящее в прозрачность (без него углы «лесенкой»)
    let feather = 1.0;
    let len = pts.len();
    for i in 0..len {
        let prev = pts[(i + len - 1) % len];
        let next = pts[(i + 1) % len];
        let p = pts[i];
        // обход по часовой стрелке (ось Y вниз): наружу — (e.y, -e.x)
        let out = |e: Vec2| if e.length() < 1e-3 { Vec2::ZERO } else { Vec2::new(e.y, -e.x).normalized() };
        let nrm = (out(p - prev) + out(next - p)).normalized();
        let nrm = if nrm.is_finite() { nrm } else { (p - rect.center()).normalized() };
        mesh.colored_vertex(p + nrm * feather, Color32::TRANSPARENT);
    }
    let base = 1 + n;
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.add_triangle(1 + i, 1 + j, base + i);
        mesh.add_triangle(base + i, 1 + j, base + j);
    }
    Shape::mesh(mesh)
}

/// Мягкое круглое свечение (центр — `color`, к краю прозрачно)
pub fn glow(center: Pos2, radius: f32, color: Color32) -> Shape {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    let n = 48u32;
    for i in 0..n {
        let a = std::f32::consts::TAU * i as f32 / n as f32;
        mesh.colored_vertex(egui::pos2(center.x + radius * a.cos(), center.y + radius * a.sin()), Color32::TRANSPARENT);
    }
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    Shape::mesh(mesh)
}

/// Фон панели: тонированное стекло + три медленно плывущих пятна света («аврора»).
/// `time` — секунды, для анимации; передайте 0, чтобы фон стоял на месте.
pub fn paint_background(painter: &egui::Painter, rect: Rect, opacity: f32, round_left: bool, time: f32) {
    let acc = accent();
    let a = (opacity.clamp(0.5, 1.0) * 255.0) as u8;
    let r = if round_left { [20.0, 0.0, 0.0, 20.0] } else { [0.0; 4] };
    let tint = |c: Color32| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a);
    painter.add(gradient_rrect(rect, r, tint(acc.bg_top), tint(acc.bg_bottom)));

    let p = painter.with_clip_rect(rect.shrink(1.5));
    let (w, h) = (rect.width(), rect.height());
    let drift = |speed: f32, phase: f32, amp: f32| -> Vec2 {
        Vec2::new((time * speed + phase).sin() * amp, (time * speed * 0.7 + phase * 1.3).cos() * amp)
    };
    // мягкий дымчатый свет сверху и приглушённое пятно снизу — без кислотных цветов
    let k = acc.glow;
    p.add(glow(egui::pos2(rect.left() + w * 0.35, rect.top() + h * 0.12) + drift(0.06, 0.0, w * 0.06), w * 0.95, with_alpha(acc.glow1, 0.22 * k)));
    p.add(glow(egui::pos2(rect.right() - w * 0.1, rect.bottom() - h * 0.05) + drift(0.05, 2.1, w * 0.05), w * 0.8, with_alpha(acc.glow2, 0.20 * k)));
    // справа сверху — третье пятно (у «Янтаря» это золотой отсвет)
    p.add(glow(egui::pos2(rect.right() - w * 0.05, rect.top() + h * 0.08) + drift(0.07, 4.2, w * 0.05), w * 0.6, with_alpha(acc.glow3, 0.10 * k)));
    // затемнение к низу — карточки читаются лучше
    p.add(gradient_rrect(egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - h * 0.4), rect.max), [0.0; 4], Color32::TRANSPARENT, Color32::from_black_alpha(70)));
    if round_left {
        painter.rect_stroke(rect, CornerRadius { nw: 20, sw: 20, ne: 0, se: 0 }, Stroke::new(1.0, white(30)), egui::StrokeKind::Inside);
    }
}

/// Значок программы: скруглённый квадрат с градиентом и буквой «В»
pub fn logo(ui: &mut Ui) {
    let acc = accent();
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
    ui.painter().add(Shape::from(Shadow { offset: [0, 3], blur: 12, spread: 0, color: with_alpha(acc.b, 0.45) }.as_shape(rect, CornerRadius::same(8))));
    ui.painter().add(gradient_rrect_diag(rect, [8.0; 4], acc.a, acc.b));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "В", FontId::new(15.0, semibold()), on_accent());
}

// ------------------------------------------------------------------ виджеты

/// Стеклянная карточка: рисует фон по итоговому размеру содержимого, подсвечивает при наведении.
pub fn glass_card<R>(ui: &mut Ui, selected: bool, add: impl FnOnce(&mut Ui) -> R) -> (R, Rect) {
    let bg = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(Margin::symmetric(16, 14)).show(ui, add);
    let rect = inner.response.rect;
    let hover = ui.rect_contains_pointer(rect);
    let t = ui.ctx().animate_bool(inner.response.id.with("hover"), hover);
    let acc = accent();
    // почти чёрная карточка; при наведении — лёгкий лиловый отсвет сверху
    ui.painter().set(bg, gradient_rrect(rect, [18.0; 4], lerp(card(), lerp(card_hi(), acc.b, 0.25), t), card()));
    let border = lerp(white(22), with_alpha(acc.a, 0.45), t);
    ui.painter().rect_stroke(rect, CornerRadius::same(18), Stroke::new(1.0, border), egui::StrokeKind::Inside);
    if selected {
        ui.painter().rect_stroke(rect, CornerRadius::same(18), Stroke::new(1.5, acc.a), egui::StrokeKind::Inside);
    }
    (inner.inner, rect)
}

/// Компактная строка файла/папки (для «Недавних» и результатов поиска).
pub fn file_row(ui: &mut Ui, kind: &str, title: &str, subtitle: &str, selected: bool) -> Response {
    let acc = accent();
    let h = 30.0;
    // click_and_drag: строки полки можно вытаскивать в другие программы
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click_and_drag());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let t = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered() || selected);
    let painter = ui.painter();
    if t > 0.0 {
        // как выбранный пункт меню: лиловый слева, уходит в темноту вправо
        painter.add(gradient_rrect_dir(rect, [12.0; 4], with_alpha(lerp(card_hi(), acc.b, 0.6), 0.9 * t), with_alpha(card(), 0.7 * t), Vec2::X));
    }
    if selected {
        painter.rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.2, with_alpha(acc.a, 0.8)), egui::StrokeKind::Inside);
    }
    // метка типа
    let color = kind_color(kind);
    let g = painter.layout_no_wrap(kind_name(kind).to_string(), FontId::proportional(10.5), color);
    let pill = Rect::from_min_size(egui::pos2(rect.left() + 8.0, rect.center().y - 9.0), g.size() + Vec2::new(12.0, 4.0));
    painter.add(gradient_rrect(pill, [pill.height() / 2.0; 4], with_alpha(color, 0.26), with_alpha(color, 0.14)));
    painter.galley(pill.min + Vec2::new(6.0, 2.0), g, color);
    // подпись справа (проект), имя слева — с обрезкой по ширине
    let sub = painter.layout_no_wrap(subtitle.to_string(), FontId::proportional(11.0), TEXT_2);
    let sub_w = sub.size().x.min(rect.width() * 0.45);
    let sub_rect = Rect::from_min_size(egui::pos2(rect.right() - 10.0 - sub_w, rect.center().y - sub.size().y / 2.0), Vec2::new(sub_w, sub.size().y));
    painter.with_clip_rect(sub_rect).galley(sub_rect.min, sub, TEXT_2);
    let name_left = pill.right() + 8.0;
    let name_max = (sub_rect.left() - 10.0 - name_left).max(20.0);
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_string(), FontId::proportional(13.5), TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(name_max);
    let name = painter.layout_job(job);
    painter.galley(egui::pos2(name_left, rect.center().y - name.size().y / 2.0), name, TEXT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Звёздочка «закрепить»
pub fn star_button(ui: &mut Ui, filled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    let t = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
    let c = rect.center();
    let (r1, r2) = (7.5 + t, 3.2 + t * 0.4);
    let pts: Vec<Pos2> = (0..10)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 5.0;
            let r = if i % 2 == 0 { r1 } else { r2 };
            egui::pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    let col = if filled { YELLOW } else { lerp(white(110), white(220), t) };
    if filled {
        // звезда невыпуклая: заливаем веером из центра
        let mut mesh = Mesh::default();
        mesh.colored_vertex(c, col);
        for p in &pts {
            mesh.colored_vertex(*p, col);
        }
        for i in 0..10u32 {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
        }
        ui.painter().add(Shape::mesh(mesh));
    } else {
        ui.painter().add(Shape::closed_line(pts, Stroke::new(1.3, col)));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if filled { "Открепить" } else { "Закрепить сверху" })
}

fn button_core(ui: &mut Ui, text: &str, kind: BtnKind, font: FontId) -> Response {
    // PLACEHOLDER — цвет текста подставится при отрисовке (светлый или тёмный по фону)
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, Color32::PLACEHOLDER);
    let pad = match kind {
        BtnKind::Primary => egui::vec2(16.0, 7.0),
        _ => egui::vec2(12.0, 5.0),
    };
    let size = galley.size() + pad * 2.0;
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let ctx = ui.ctx();
    let h = ctx.animate_bool(resp.id.with("h"), resp.hovered());
    let p = ctx.animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.08);
    // при нажатии кнопка чуть «проседает»
    let rect_draw = rect.shrink(p * 1.0);
    let painter = ui.painter();
    let radius = [rect.height() / 2.0; 4];
    let acc = accent();
    let full = CornerRadius::same(255);
    let text_col = match kind {
        BtnKind::Primary => {
            // мягкий лиловый, с тихим свечением снизу
            painter.add(glow(egui::pos2(rect.center().x, rect.bottom() + 2.0), rect.width() * 0.6, with_alpha(acc.a, 0.16 + 0.12 * h)));
            let top = lerp(acc.a, Color32::WHITE, 0.10 * h);
            painter.add(gradient_rrect(rect_draw, radius, lerp(top, Color32::BLACK, p * 0.15), acc.b));
            painter.rect_stroke(rect_draw, full, Stroke::new(1.0, white(60)), egui::StrokeKind::Inside);
            on_accent()
        }
        BtnKind::Chip { selected: true } => {
            // выбранный пункт: лиловый слева → тёмный справа, тонкая светлая кромка
            painter.add(gradient_rrect_dir(rect_draw, radius, lerp(card_hi(), acc.b, 0.85 + 0.15 * h), lerp(card(), acc.b, 0.25), Vec2::X));
            painter.rect_stroke(rect_draw, full, Stroke::new(1.0, with_alpha(acc.a, 0.55)), egui::StrokeKind::Inside);
            Color32::WHITE
        }
        BtnKind::Chip { selected: false } | BtnKind::Ghost => {
            // чёрная таблетка с тонкой обводкой
            let fill = lerp(lerp(card(), card_hi(), h), Color32::BLACK, p * 0.3);
            painter.add(gradient_rrect(rect_draw, radius, fill, fill));
            painter.rect_stroke(rect_draw, full, Stroke::new(1.0, lerp(white(85), with_alpha(acc.a, 0.85), h)), egui::StrokeKind::Inside);
            lerp(TEXT, Color32::WHITE, h)
        }
    };
    let pos = rect.center() - galley.size() / 2.0;
    painter.galley(pos, galley, text_col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Clone, Copy, PartialEq)]
enum BtnKind {
    Primary,
    Chip { selected: bool },
    Ghost,
}

/// Главная кнопка: акцентный градиент со свечением
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    button_core(ui, text, BtnKind::Primary, FontId::new(13.5, semibold()))
}

/// Стеклянная кнопка-таблетка
pub fn ghost_button(ui: &mut Ui, text: &str) -> Response {
    button_core(ui, text, BtnKind::Ghost, FontId::proportional(13.0))
}

/// Фильтр-«чип»: выбранный — акцентный градиент
pub fn chip(ui: &mut Ui, text: &str, selected: bool) -> Response {
    button_core(ui, text, BtnKind::Chip { selected }, FontId::proportional(12.5))
}

/// Маленькая цветная метка (тип проекта или файла)
/// Подпись типа файла для людей (ключи категорий остаются прежними)
pub fn kind_name(kind: &str) -> &str {
    match kind {
        "Docs" => "Док",
        k => k,
    }
}

pub fn pill(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(11.0), color);
    let pad = egui::vec2(7.0, 2.0);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + pad * 2.0, Sense::hover());
    ui.painter().add(gradient_rrect(rect, [rect.height() / 2.0; 4], with_alpha(color, 0.26), with_alpha(color, 0.14)));
    ui.painter().galley(rect.min + pad, galley, color);
    resp
}

/// Язычок выдвижной панели: диагональный акцентный градиент, блик и шеврон
pub fn paint_tab(painter: &egui::Painter, rect: Rect, hover: f32, pointing_left: bool) {
    let acc = accent();
    let r = [11.0, 0.0, 0.0, 11.0];
    let a = lerp(acc.a, Color32::WHITE, 0.2 * hover);
    painter.add(gradient_rrect_dir(rect, r, a, acc.b, Vec2::new(0.35, 1.0).normalized()));
    painter.add(gradient_rrect(
        Rect::from_min_size(rect.min, Vec2::new(rect.width() * 0.55, rect.height())),
        r,
        white(40),
        white(8),
    ));
    let c = rect.center();
    let (dx, dy) = (2.5 + hover * 0.6, 6.0);
    let dir = if pointing_left { 1.0 } else { -1.0 };
    let pts = vec![
        egui::pos2(c.x + dx * dir, c.y - dy),
        egui::pos2(c.x - dx * dir, c.y),
        egui::pos2(c.x + dx * dir, c.y + dy),
    ];
    painter.add(Shape::line(pts, Stroke::new(2.2, on_accent())));
}

/// Цветная точка
pub fn dot(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 20.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, color);
    ui.painter().add(glow(r.center(), 9.0, with_alpha(color, 0.35)));
}
