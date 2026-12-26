//! Логотип: модульная «В» — стойка и две дуги. Один и тот же рисунок в шапке, в настройках и на значке программы.
//! Картинка считается под точный размер в пикселях, а красит её тема.

use super::paint::{gloss_shape, gradient_shape, snap};
use super::palette::Theme;
use super::{lerp, motion, with_alpha, Ramp};
use eframe::egui::{self, Color32, Context, CornerRadius, Pos2, Rect, Shadow, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2};
use std::sync::Arc;

/// Плитка в шапке и сам знак на ней
pub const SIDE: f32 = 30.0;
const GLYPH: f32 = 22.0;
/// Сторона эскиза, в котором записаны координаты
const BOX: f32 = 32.0;

/// Расстояние от точки до ломаной
fn far(p: Pos2, line: &[Pos2]) -> f32 {
    let to = |w: &[Pos2]| {
        let (d, v) = (w[1] - w[0], p - w[0]);
        (v - d * (v.dot(d) / d.length_sq()).clamp(0.0, 1.0)).length()
    };
    line.windows(2).map(to).fold(f32::MAX, f32::min)
}

/// Дуга «В» от `left`: прямая до `x[0]`, скругление через `x[1]` до самой правой точки `x[2]` и обратно.
/// `y` — верх, три точки скругления и низ
fn bow(left: f32, x: [f32; 3], y: [f32; 5]) -> Vec<Pos2> {
    use egui::pos2;
    let curve = |a: Pos2, b: Pos2, c: Pos2, d: Pos2| {
        (0..=12).map(move |i| {
            let t = i as f32 / 12.0;
            let u = 1.0 - t;
            (a.to_vec2() * (u * u * u) + b.to_vec2() * (3.0 * u * u * t) + c.to_vec2() * (3.0 * u * t * t) + d.to_vec2() * (t * t * t)).to_pos2()
        })
    };
    let mut line = vec![pos2(left, y[0])];
    line.extend(curve(pos2(x[0], y[0]), pos2(x[1], y[0]), pos2(x[2], y[1]), pos2(x[2], y[2])));
    line.extend(curve(pos2(x[2], y[2]), pos2(x[2], y[3]), pos2(x[1], y[4]), pos2(x[0], y[4])).skip(1));
    line.push(pos2(left, y[4]));
    line
}

/// Знак на квадрате `side` пикселей, `unit` пикселей в единице эскиза: стойка с нижней дугой, верхняя дуга и её свечение
fn draw(side: usize, unit: f32) -> [Vec<u8>; 3] {
    let spine = [egui::pos2(9.3, 8.3), egui::pos2(9.3, 23.7)];
    let accent = bow(14.2, [18.6, 21.0, 22.8], [8.2, 9.7, 11.6, 13.5, 15.0]);
    let base = bow(14.2, [19.4, 22.0, 23.8], [17.4, 19.0, 21.1, 23.2, 24.8]);
    let start = (side as f32 - BOX * unit) / 2.0;
    // левый край стойки и верх дуги — ровно по пикселям: мелкий знак не мылится
    let whole = |edge: f32| start + (start + edge * unit).round() - (start + edge * unit);
    let from = Vec2::new(whole(7.5), whole(6.6));
    let mut out = [(); 3].map(|_| Vec::with_capacity(side * side));
    for i in 0..side * side {
        let p = ((Vec2::new((i % side) as f32 + 0.5, (i / side) as f32 + 0.5) - from) / unit).to_pos2();
        let ink = |d: f32| ((0.5 - d * unit).clamp(0.0, 1.0) * 255.0).round() as u8;
        let top = far(p, &accent) - 1.6;
        out[0].push(ink((far(p, &spine) - 1.8).min(far(p, &base) - 1.6)));
        out[1].push(ink(top));
        out[2].push(((-(top.max(0.0) / 2.6).powi(2)).exp() * 255.0) as u8);
    }
    out
}

fn pictures(ctx: &Context, side: usize) -> Arc<[TextureHandle; 3]> {
    let id = egui::Id::unique(("verstak-logo", side));
    if let Some(t) = ctx.data(|d| d.get_temp(id)) {
        return t;
    }
    let made = Arc::new(draw(side, side as f32 / SIDE * GLYPH / BOX).map(|v| {
        let px = v.into_iter().map(Color32::from_white_alpha).collect();
        ctx.load_texture(format!("logo-{side}"), egui::ColorImage::new([side, side], px), TextureOptions::LINEAR)
    }));
    ctx.data_mut(|d| d.insert_temp(id, made.clone()));
    made
}

/// Плитка со знаком в цветах темы `of`. `h` — под курсором, `breath` — сила верхней дуги: пока ищем проекты, она «дышит»
pub(super) fn paint(ui: &Ui, rect: Rect, of: &Theme, h: f32, breath: f32) {
    let (p, ppp, l) = (ui.painter(), ui.pixels_per_point(), &of.logo);
    // ровно квадрат: иначе 37,5 точки округлились бы в 38 × 37, и знак размылся
    let side = (rect.width() * ppp).round();
    let rect = Rect::from_min_size(snap(ppp, rect).min, Vec2::splat(side / ppp));
    let k = rect.width() / SIDE;
    let r = 9.0 * k;
    if k > 0.8 {
        let shadow = Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(56 + (20.0 * h) as u8) };
        p.add(shadow.as_shape(rect, CornerRadius::same(r as u8)));
    }
    p.add(gradient_shape(ppp, rect, [r; 4], &Ramp::two(rect, 145.0, l.bg[0], l.bg[1])));
    p.rect_stroke(rect, CornerRadius::same(r.round() as u8), Stroke::new(1.0, lerp(l.edge, with_alpha(l.accent, 0.45), h)), StrokeKind::Inside);
    p.add(gloss_shape(ppp, rect, r, Color32::from_white_alpha(26)));
    let t = pictures(ui.ctx(), side as usize);
    let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
    let aside = rect.translate(Vec2::new(if motion::calm() { 0.0 } else { h }, 0.0));
    if h > 0.0 {
        p.image(t[2].id(), aside, uv, with_alpha(l.accent, 0.5 * h * breath));
    }
    p.image(t[1].id(), aside, uv, with_alpha(l.accent, breath));
    p.image(t[0].id(), rect, uv, l.main);
}

/// Значок программы: тот же знак на тёмно-изумрудном квадрате
#[cfg(test)]
fn icon(side: u32) -> image::RgbaImage {
    let unit = side as f32 / BOX;
    let [main, accent, _] = draw(side as usize, unit);
    let l = &super::THEMES[0].logo;
    image::RgbaImage::from_fn(side, side, |x, y| {
        // скруглённый квадрат, rx = 7
        let half = side as f32 / 2.0;
        let q = |v: u32| ((v as f32 + 0.5 - half).abs() - half + 7.0 * unit).max(0.0);
        let a = (0.5 - (q(x).hypot(q(y)) - 7.0 * unit)).clamp(0.0, 1.0);
        let i = (y * side + x) as usize;
        let over = |bg: Color32, c: Color32, a: u8| lerp(bg, c, a as f32 / 255.0);
        let c = over(over(Color32::from_rgb(0x0B, 0x22, 0x24), l.accent, accent[i]), l.main, main[i]);
        image::Rgba([c.r(), c.g(), c.b(), (a * 255.0).round() as u8])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Значок файла и окна — тот же рисунок, что в шапке. Поменялся рисунок — перерисовать: VERSTAK_DRAW_ICONS=1 cargo test icons
    #[test]
    fn icons_match_the_logo() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let sizes = [16, 20, 24, 32, 40, 48, 64, 256];
        if std::env::var_os("VERSTAK_DRAW_ICONS").is_some() {
            use image::codecs::ico::{IcoEncoder, IcoFrame};
            icon(256).save(dir.join("icon.png")).unwrap();
            let frames: Vec<_> = sizes.iter().map(|s| IcoFrame::as_png(&icon(*s), *s, *s, image::ExtendedColorType::Rgba8).unwrap()).collect();
            IcoEncoder::new(std::fs::File::create(dir.join("verstak.ico")).unwrap()).encode_images(&frames).unwrap();
        }
        assert!(image::open(dir.join("icon.png")).unwrap().to_rgba8() == icon(256), "icon.png нарисован по-старому");
        let ico = std::fs::read(dir.join("verstak.ico")).unwrap();
        let inside: Vec<u32> = (0..ico[4] as usize).map(|i| if ico[6 + 16 * i] == 0 { 256 } else { ico[6 + 16 * i] as u32 }).collect();
        assert_eq!(inside, sizes);
        assert!(image::open(dir.join("verstak.ico")).unwrap().to_rgba8() == icon(256), "verstak.ico нарисован по-старому");
    }

    #[test]
    fn logo_is_whole_at_any_size() {
        for side in [16, 30, 38, 45, 60, 256] {
            let [main, accent, glow] = draw(side, side as f32 / SIDE * GLYPH / BOX);
            for (part, v) in [("стойка", &main), ("дуга", &accent)] {
                assert!(v.iter().max() == Some(&255), "{side}: {part} бледная");
                let edge = (0..side).any(|i| v[i] > 0 || v[i * side] > 0 || v[(side - 1) * side + i] > 0 || v[i * side + side - 1] > 0);
                assert!(!edge, "{side}: {part} обрезана");
            }
            assert!(glow.iter().zip(&accent).all(|(g, a)| *g >= *a / 2));
        }
    }
}
