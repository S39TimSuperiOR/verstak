//! Рисование: градиенты в скруглённых формах, блики и живой свет на фоне.

use super::motion;
use super::palette::{Light, Theme};
use super::{cur, lerp, with_alpha};
use eframe::egui::{
    self, epaint::Vertex, Color32, Context, CornerRadius, Mesh, Painter, Pos2, Rect, Shadow, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2,
};
use std::sync::Arc;

pub(super) fn rrect_points(rect: Rect, r: [f32; 4]) -> Vec<Pos2> {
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

pub(super) fn snap(ppp: f32, rect: Rect) -> Rect {
    use egui::emath::GuiRounding;
    rect.round_to_pixels(ppp)
}

/// Кольцо сглаживания: `at` — вершина края, снаружи она же, но прозрачная. Без него углы «лесенкой»
fn feather(mesh: &mut Mesh, pts: &[Pos2], center: Pos2, px: f32, at: impl Fn(Pos2) -> Vertex) {
    let n = pts.len();
    let base = mesh.vertices.len() as u32;
    for i in 0..n {
        let (prev, p, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        // обход по часовой стрелке (ось Y вниз): наружу — (e.y, -e.x)
        let out = |e: Vec2| if e.length() < 1e-3 { Vec2::ZERO } else { Vec2::new(e.y, -e.x).normalized() };
        let nrm = (out(p - prev) + out(next - p)).normalized();
        let nrm = if nrm.is_finite() && nrm != Vec2::ZERO { nrm } else { (p - center).normalized() };
        mesh.vertices.push(at(p));
        mesh.vertices.push(Vertex { color: Color32::TRANSPARENT, ..at(p + nrm * px) });
    }
    for i in 0..n as u32 {
        let (a, b) = (base + i * 2, base + (i + 1) % n as u32 * 2);
        mesh.add_triangle(a, b, a + 1);
        mesh.add_triangle(a + 1, b, b + 1);
    }
}

/// Цвет вдоль направления — как linear-gradient в CSS
#[derive(Clone, Copy)]
pub struct Ramp {
    dir: Vec2,
    from: f32,
    len: f32,
    stops: [(f32, Color32); 3],
}

impl Ramp {
    pub fn new(rect: Rect, deg: f32, stops: [(f32, Color32); 3]) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        let dir = Vec2::new(s, -c);
        let len = (rect.width() * s.abs() + rect.height() * c.abs()).max(1.0);
        Self { dir, from: rect.center().to_vec2().dot(dir) - len / 2.0, len, stops }
    }

    pub fn two(rect: Rect, deg: f32, a: Color32, b: Color32) -> Self {
        Self::new(rect, deg, [(0.0, a), (1.0, b), (1.0, b)])
    }

    /// Градиент в `size` раз длиннее фигуры; `k` 0 → 1 — какая его часть видна (background-position)
    pub fn slid(self, size: f32, k: f32) -> Self {
        Self { from: self.from - (size - 1.0) * self.len * k, len: self.len * size, ..self }
    }

    fn t(&self, p: Pos2) -> f32 {
        (p.to_vec2().dot(self.dir) - self.from) / self.len
    }

    pub fn at(&self, p: Pos2) -> Color32 {
        let (t, [a, b, c]) = (self.t(p), self.stops);
        if t < b.0 || b.0 >= 1.0 {
            lerp(a.1, b.1, (t - a.0) / (b.0 - a.0).max(1e-3))
        } else {
            lerp(b.1, c.1, (t - b.0) / (c.0 - b.0).max(1e-3))
        }
    }
}

/// Часть выпуклой фигуры, где `side >= 0`
fn clip(pts: &[Pos2], side: impl Fn(Pos2) -> f32) -> Vec<Pos2> {
    let mut out = Vec::with_capacity(pts.len() + 2);
    for (i, &a) in pts.iter().enumerate() {
        let b = pts[(i + 1) % pts.len()];
        let (sa, sb) = (side(a), side(b));
        if sa >= 0.0 {
            out.push(a);
        }
        if (sa > 0.0 && sb < 0.0) || (sa < 0.0 && sb > 0.0) {
            out.push(a + (b - a) * (sa / (sa - sb)));
        }
    }
    out
}

/// Выпуклая фигура, цвет в которой меняется равномерно
fn fan(mesh: &mut Mesh, pts: &[Pos2], at: impl Fn(Pos2) -> Color32) {
    if pts.len() < 3 {
        return;
    }
    let base = mesh.vertices.len() as u32;
    for p in pts {
        mesh.colored_vertex(*p, at(*p));
    }
    for i in 1..pts.len() as u32 - 1 {
        mesh.add_triangle(base, base + i, base + i + 1);
    }
}

/// Скруглённый прямоугольник с градиентом. Края — точно по пикселям, наружу не вылезает
pub fn gradient_shape(ppp: f32, rect: Rect, r: [f32; 4], ramp: &Ramp) -> Shape {
    let px = 1.0 / ppp;
    let rect = snap(ppp, rect).shrink(px / 2.0);
    let pts = rrect_points(rect, r.map(|x| (x - px / 2.0).max(0.0)));
    let mut mesh = Mesh::default();
    // режем по среднему цвету: внутри каждого куска цвет меняется равномерно, и треугольников не видно
    let mid = ramp.stops[1].0;
    if mid < 1.0 {
        fan(&mut mesh, &clip(&pts, |p| mid - ramp.t(p)), |p| ramp.at(p));
        fan(&mut mesh, &clip(&pts, |p| ramp.t(p) - mid), |p| ramp.at(p));
    } else {
        fan(&mut mesh, &pts, |p| ramp.at(p));
    }
    feather(&mut mesh, &pts, rect.center(), px, |p| Vertex { pos: p, uv: egui::epaint::WHITE_UV, color: ramp.at(p) });
    Shape::mesh(mesh)
}

pub fn gradient(painter: &Painter, rect: Rect, r: f32, ramp: &Ramp) {
    painter.add(gradient_shape(painter.pixels_per_point(), rect, [r; 4], ramp));
}

/// Блик по верхней кромке: к бокам сходит на нет — как inset-тень в CSS
pub fn gloss_shape(ppp: f32, rect: Rect, r: f32, color: Color32) -> Shape {
    let px = 1.0 / ppp;
    let rect = snap(ppp, rect).shrink(1.5 * px);
    let r = (r - 1.5 * px).min(rect.width().min(rect.height()) / 2.0).max(0.0);
    let width = (ppp.round().max(1.0) * px * 0.5).max(px * 0.5);
    let mut mesh = Mesh::default();
    let mut add = |p: Pos2, n: Vec2| {
        let k = -n.y;
        for (d, a) in [(width + px * 0.5, 0.0), (width - px * 0.5, 1.0), (px * 0.5 - width, 1.0), (-width - px * 0.5, 0.0)] {
            mesh.colored_vertex(p + n * d, if a > 0.0 { color.gamma_multiply(k.clamp(0.0, 1.0)) } else { Color32::TRANSPARENT });
        }
    };
    const N: usize = 8;
    for (cx, a0) in [(rect.left() + r, std::f32::consts::PI), (rect.right() - r, 1.5 * std::f32::consts::PI)] {
        for i in 0..=N {
            let a = a0 + std::f32::consts::FRAC_PI_2 * i as f32 / N as f32;
            let n = Vec2::new(a.cos(), a.sin());
            add(egui::pos2(cx, rect.top() + r) + n * r, n);
        }
    }
    let rows = mesh.vertices.len() as u32 / 4;
    for i in 0..rows - 1 {
        for k in 0..3 {
            let a = i * 4 + k;
            mesh.add_triangle(a, a + 1, a + 5);
            mesh.add_triangle(a, a + 5, a + 4);
        }
    }
    Shape::mesh(mesh)
}

/// Косая полоса блика на кнопке; `k` — где она сейчас, 0..1
pub fn sheen_shape(ppp: f32, rect: Rect, r: f32, k: f32, alpha: f32) -> Shape {
    let slope = 22f32.to_radians().tan();
    let half = (rect.width() * 0.16).clamp(12.0, 26.0);
    let reach = half + rect.height() / 2.0 * slope;
    let x0 = egui::lerp(rect.left() - reach..=rect.right() + reach, k);
    // расстояние до середины полосы вдоль строки
    let d = |p: Pos2| p.x - x0 + (p.y - rect.center().y) * slope;
    let pts = rrect_points(snap(ppp, rect).shrink(0.5 / ppp), [r; 4]);
    let col = |p: Pos2| Color32::from_white_alpha((255.0 * alpha * (1.0 - (d(p) / half).abs()).clamp(0.0, 1.0)) as u8);
    let mut mesh = Mesh::default();
    fan(&mut mesh, &clip(&clip(&pts, |p| d(p) + half), |p| -d(p)), col);
    fan(&mut mesh, &clip(&clip(&pts, d), |p| half - d(p)), col);
    Shape::mesh(mesh)
}

/// Поверхность карточки: тень, заливка, кромка, блик. `h` — насколько наведён курсор, `glow` — где он светит изнутри
pub fn card_shape(ctx: &Context, rect: Rect, r: f32, h: f32, glow: Option<Pos2>) -> Shape {
    let (t, ppp) = (cur(), ctx.pixels_per_point());
    let mut v = Vec::with_capacity(6);
    let cr = CornerRadius::same(r as u8);
    if t.light {
        let ink = |a: f32| with_alpha(Color32::from_rgb(28, 44, 40), a);
        for (y, blur, a) in [(2 + (4.0 * h) as i8, 6 + (4.0 * h) as u8, 0.05 + 0.01 * h), (6 + (6.0 * h) as i8, 20 + (8.0 * h) as u8, 0.045 + 0.05 * h)] {
            v.push(Shadow { offset: [0, y], blur, spread: 0, color: ink(a) }.as_shape(rect, cr).into());
        }
    }
    v.push(gradient_shape(ppp, rect, [r; 4], &Ramp::two(rect, 180.0, lerp(t.card[0], t.card_hi[0], h), lerp(t.card[1], t.card_hi[1], h))));
    if let Some(p) = glow.filter(|_| h > 0.0 && t.halo != Color32::TRANSPARENT) {
        v.push(spot_shape(ctx, rect, r, p, 170.0, t.halo.gamma_multiply(h)));
    }
    let edge = Stroke::new(1.0, lerp(t.edge, t.edge_hi, h));
    v.push(egui::epaint::RectShape::stroke(rect, cr, edge, StrokeKind::Inside).into());
    v.push(gloss_shape(ppp, rect, r, if t.light { t.gloss } else { t.gloss.gamma_multiply(1.0 + 0.8 * h) }));
    Shape::Vec(v)
}

// ------------------------------------------------------------------ свет

/// Половина стороны картинки света в «радиусах» пятна
const REACH: f32 = 1.75;
const SIDE: usize = 160;

/// Сколько света в точке `x, y` пятна: 1 — его край. Наружу гаснет до нуля, шва не остаётся
fn shine(l: &Light, x: f32, y: f32) -> f32 {
    let soft = |a: f32, b: f32, v: f32| {
        let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let rr = x * x + y * y;
    let window = 1.0 - soft(0.72 * REACH, 0.98 * REACH, rr.sqrt());
    let along = (-4.5 * rr).exp();
    let Some([edge, bend, phase, twist]) = l.silk else { return along * window };
    // широкая лента шёлка: изгибается, в середине перекручена, к концам расходится; края тоже мягкие
    let d = y - bend * (1.9 * x + phase).sin();
    let open = twist * x;
    let bell = |v: f32, w: f32| (-(v / w) * (v / w)).exp();
    let wide = 0.30 + open.abs();
    let sheet = bell(d, wide) * (0.30 / wide).sqrt();
    let rims = 0.5 * (bell(d - open, 0.18) + bell(d + open, 0.18));
    (sheet * (1.0 - edge) + rims * edge) * (-1.3 * x * x).exp() * window
}

/// Картинки света одной темы: считаются один раз, дальше видеокарта их только двигает
pub struct Lights {
    of: &'static str,
    layers: Vec<(TextureHandle, Vec<u8>)>,
    spot: TextureHandle,
}

/// Картинка света; самое яркое место — 255
fn bake(l: &Light) -> Vec<u8> {
    let at = |i: usize| ((i as f32 + 0.5) / SIDE as f32 * 2.0 - 1.0) * REACH;
    let v: Vec<f32> = (0..SIDE * SIDE).map(|i| shine(l, at(i % SIDE), at(i / SIDE))).collect();
    let max = v.iter().copied().fold(1e-3, f32::max);
    v.iter().map(|x| (x / max * 255.0).round() as u8).collect()
}

fn lights(ctx: &Context) -> Arc<Lights> {
    let id = egui::Id::unique("theme-lights");
    let t = cur();
    if let Some(l) = ctx.data(|d| d.get_temp::<Arc<Lights>>(id)).filter(|l| l.of == t.id) {
        return l;
    }
    let load = |name: String, side: usize, v: &[u8]| {
        let px = v.iter().map(|a| Color32::from_white_alpha(*a)).collect();
        ctx.load_texture(name, egui::ColorImage::new([side, side], px), TextureOptions::LINEAR)
    };
    let layers = t.lights.iter().enumerate().map(|(i, l)| {
        let v = bake(l);
        (load(format!("light-{}-{i}", t.id), SIDE, &v), v)
    });
    const S: usize = 64;
    let far = |i: usize| (i as f32 + 0.5) / S as f32 * 2.0 - 1.0;
    let spot: Vec<u8> = (0..S * S).map(|i| (255.0 * (1.0 - far(i % S).hypot(far(i / S))).max(0.0)) as u8).collect();
    let l = Arc::new(Lights { of: t.id, layers: layers.collect(), spot: load("spot".into(), S, &spot) });
    ctx.data_mut(|d| d.insert_temp(id, l.clone()));
    l
}

/// Свет под курсором, обрезанный по карточке
fn spot_shape(ctx: &Context, rect: Rect, r: f32, at: Pos2, radius: f32, color: Color32) -> Shape {
    let mut mesh = Mesh::with_texture(lights(ctx).spot.id());
    for p in rrect_points(rect.shrink(0.5), [r; 4]) {
        let uv = (p - at) / (2.0 * radius) + Vec2::splat(0.5);
        mesh.vertices.push(Vertex { pos: p, uv: uv.to_pos2(), color });
    }
    for i in 1..mesh.vertices.len() as u32 - 1 {
        mesh.add_triangle(0, i, i + 1);
    }
    Shape::mesh(mesh)
}

/// Слой света на своём месте в этом кадре
#[derive(Clone, Copy)]
struct Layer {
    at: Pos2,
    /// перевод точек экрана в координаты пятна
    x: Vec2,
    y: Vec2,
    color: Color32,
    power: f32,
}

impl Layer {
    fn new(l: &Light, rect: Rect, time: Option<f32>, slip: f32) -> Self {
        // свет не плывёт — стоит чуть дальше середины пути, где он ярче
        let k = time.map_or(0.6, |t| motion::swing(t, l.secs));
        let (w, h) = (rect.width(), if l.by_width { rect.width() } else { rect.height() });
        let grow = 1.0 + (l.grow - 1.0) * k;
        let (s, c) = (l.turn + l.twist * k).to_radians().sin_cos();
        let (rx, ry) = (l.size[0] * w * grow, l.size[1] * h * grow);
        Self {
            at: rect.min + Vec2::new(rect.width() * l.at[0] + l.go[0] * k, rect.height() * l.at[1] + l.go[1] * k - slip),
            x: Vec2::new(c, s) / rx,
            y: Vec2::new(-s, c) / ry,
            color: l.color,
            power: l.power * egui::lerp(l.dim[0]..=l.dim[1], k),
        }
    }

    fn q(&self, p: Pos2) -> Vec2 {
        let d = p - self.at;
        Vec2::new(d.dot(self.x), d.dot(self.y))
    }

    fn uv(&self, p: Pos2) -> Pos2 {
        (self.q(p) / (2.0 * REACH) + Vec2::splat(0.5)).to_pos2()
    }
}

/// Фон панели, один на всё окно: градиент и волны света, которые медленно плывут и чуть отстают от прокрутки
#[derive(Clone)]
pub struct Backdrop {
    rect: Rect,
    alpha: f32,
    ramp: Ramp,
    layers: [Layer; 4],
    lights: Arc<Lights>,
}

/// Основа под светом
fn base(t: &Theme, rect: Rect) -> Ramp {
    Ramp::new(rect, t.deg, [(0.0, t.base[0]), (t.mid, t.base[1]), (1.0, t.base[2])])
}

/// На сколько точек уехал свет при такой прокрутке: сначала — доля прокрутки, дальше всё меньше, чтобы свет не ушёл совсем
pub fn slip(scroll: f32, height: f32) -> f32 {
    let far = height * 0.22;
    if motion::calm() { 0.0 } else { far * (1.0 - (-cur().parallax * scroll.max(0.0) / far.max(1.0)).exp()) }
}

impl Backdrop {
    /// `time` — часы живого фона, `None` — стоит; `slip` — сдвиг от прокрутки
    pub fn new(ctx: &Context, rect: Rect, opacity: f32, time: Option<f32>, slip: f32) -> Self {
        let t = cur();
        let thin = 1.0 - opacity.clamp(0.5, 1.0);
        // у светлой темы текст тёмный: сквозь неё стол виден слабее, иначе на тёмных обоях не прочитать
        let alpha = 1.0 - if t.light { thin * 0.4 } else { thin };
        Self { rect, alpha, ramp: base(t, rect), layers: t.lights.map(|l| Layer::new(&l, rect, time, slip)), lights: lights(ctx) }
    }

    /// Цвет фона в точке
    pub fn at(&self, p: Pos2) -> Color32 {
        let mut c = self.ramp.at(p);
        for (l, (_, v)) in self.layers.iter().zip(&self.lights.layers) {
            let uv = l.uv(p);
            // между точками картинки — плавно, как у видеокарты
            let (x, y) = (uv.x * SIDE as f32 - 0.5, uv.y * SIDE as f32 - 0.5);
            let px = |i: f32, j: f32| {
                let on = |a: f32| (0.0..SIDE as f32).contains(&a);
                if on(i) && on(j) { v[j as usize * SIDE + i as usize] as f32 } else { 0.0 }
            };
            let (i, j) = (x.floor(), y.floor());
            let across = |j: f32| egui::lerp(px(i, j)..=px(i + 1.0, j), x - i);
            let lit = egui::lerp(across(j)..=across(j + 1.0), y - j) / 255.0;
            if lit > 0.0 {
                c = lerp(c, l.color, lit * l.power);
            }
        }
        c
    }

    /// Нарисовать панель с тенью и тонкой кромкой; `radius` 0 — фон обычного окна
    pub fn paint(&self, painter: &Painter, radius: f32) {
        let (t, ppp) = (cur(), painter.pixels_per_point());
        let px = 1.0 / ppp;
        let full = snap(ppp, self.rect);
        let rounded = radius > 0.0;
        if rounded {
            let shadow = Shadow { offset: [0, 1], blur: 16, spread: 0, color: Color32::from_black_alpha(if t.light { 70 } else { 120 }) };
            painter.add(shadow.as_shape(full, CornerRadius::same(radius as u8)));
        }
        let rect = if rounded { full.shrink(px / 2.0) } else { full };
        let pts = rrect_points(rect, [radius; 4]);
        let fade = |c: Color32| if self.alpha < 1.0 { c.gamma_multiply(self.alpha) } else { c };
        let mut mesh = Mesh::default();
        let mid = self.ramp.stops[1].0;
        fan(&mut mesh, &clip(&pts, |p| mid - self.ramp.t(p)), |p| fade(self.ramp.at(p)));
        fan(&mut mesh, &clip(&pts, |p| self.ramp.t(p) - mid), |p| fade(self.ramp.at(p)));
        if rounded {
            feather(&mut mesh, &pts, rect.center(), px, |p| Vertex { pos: p, uv: egui::epaint::WHITE_UV, color: fade(self.ramp.at(p)) });
        }
        painter.add(Shape::mesh(mesh));
        for (l, (tex, _)) in self.layers.iter().zip(&self.lights.layers).filter(|(l, _)| l.power > 0.0) {
            let color = with_alpha(l.color, l.power * self.alpha);
            let at = |p: Pos2| Vertex { pos: p, uv: l.uv(p), color };
            let mut mesh = Mesh::with_texture(tex.id());
            mesh.vertices.extend(pts.iter().map(|p| at(*p)));
            for i in 1..pts.len() as u32 - 1 {
                mesh.add_triangle(0, i, i + 1);
            }
            if rounded {
                feather(&mut mesh, &pts, rect.center(), px, at);
            }
            painter.add(Shape::mesh(mesh));
        }
        if rounded {
            let edge = if t.light { with_alpha(Color32::from_rgb(120, 112, 98), 0.38) } else { Color32::from_white_alpha(34) };
            painter.rect_stroke(full, CornerRadius::same(radius as u8), Stroke::new(px, edge), StrokeKind::Inside);
        }
    }

    /// Погасить верхний или нижний край списка в цвет фона: строки не обрываются по линейке
    pub fn fade(&self, painter: &Painter, rect: Rect, top: bool) {
        if self.alpha < 1.0 {
            return; // сквозь панель виден стол — закрашивать нечем
        }
        // одна полоска готового цвета: если гасить основу и каждую волну отдельно, край выходит темнее фона
        let n = (rect.width() / 16.0).ceil().max(1.0) as u32;
        let mut mesh = Mesh::default();
        for i in 0..=n {
            let x = rect.left() + rect.width() * i as f32 / n as f32;
            for (y, on) in [(rect.top(), top), (rect.bottom(), !top)] {
                let p = egui::pos2(x, y);
                mesh.colored_vertex(p, if on { self.at(p) } else { Color32::TRANSPARENT });
            }
        }
        for k in (0..n).map(|i| i * 2) {
            mesh.add_triangle(k, k + 1, k + 3);
            mesh.add_triangle(k, k + 3, k + 2);
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// Фон темы картинкой, для выбора в настройках
pub fn preview(ui: &egui::Ui, rect: Rect, r: f32, t: &'static Theme) {
    const W: usize = 132;
    const H: usize = 96;
    let id = egui::Id::unique(("theme-preview", t.id));
    let tex = ui.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        // картинка маленькая: свет берём крупнее, чем на панели, иначе он в ней потеряется
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(W as f32, H as f32));
        let ramp = base(t, area);
        let layers = t.lights.map(|l| (l, Layer::new(&l, area, None, 0.0)));
        let peaks = t.lights.map(|l| (0..400).map(|i| shine(&l, (i % 20) as f32 / 10.0 - 1.0, (i / 20) as f32 / 10.0 - 1.0)).fold(0.05, f32::max));
        let px = (0..W * H).map(|i| {
            let p = egui::pos2((i % W) as f32 + 0.5, (i / W) as f32 + 0.5);
            layers.iter().zip(peaks).fold(ramp.at(p), |c, ((l, a), peak)| {
                let q = a.q(p);
                lerp(c, a.color, (shine(l, q.x, q.y) / peak).min(1.0) * a.power)
            })
        });
        let tex = ui.ctx().load_texture(format!("preview-{}", t.id), egui::ColorImage::new([W, H], px.collect()), TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, tex.clone()));
        tex
    });
    let ppp = ui.pixels_per_point();
    let rect = snap(ppp, rect).shrink(0.5 / ppp);
    let pts = rrect_points(rect, [r; 4]);
    let at = |p: Pos2| Vertex { pos: p, uv: ((p - rect.min) / rect.size()).to_pos2(), color: Color32::WHITE };
    let mut mesh = Mesh::with_texture(tex.id());
    mesh.vertices.extend(pts.iter().map(|p| at(*p)));
    for i in 1..pts.len() as u32 - 1 {
        mesh.add_triangle(0, i, i + 1);
    }
    feather(&mut mesh, &pts, rect.center(), 1.0 / ppp, at);
    ui.painter().add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::super::palette::THEMES;
    use super::*;

    #[test]
    fn light_has_no_seams() {
        for t in &THEMES {
            for l in &t.lights {
                let v = bake(l);
                let edge = (0..SIDE).flat_map(|i| [v[i], v[(SIDE - 1) * SIDE + i], v[i * SIDE], v[i * SIDE + SIDE - 1]]).max().unwrap();
                assert_eq!(edge, 0, "{}: у картинки света виден край", t.id);
                assert_eq!(*v.iter().max().unwrap(), 255);
            }
        }
    }

    #[test]
    fn shapes_are_cut_exactly() {
        let sq = [egui::pos2(0.0, 0.0), egui::pos2(10.0, 0.0), egui::pos2(10.0, 10.0), egui::pos2(0.0, 10.0)];
        let half = clip(&sq, |p| p.x - 4.0);
        assert_eq!(half.len(), 4);
        assert!(half.iter().all(|p| p.x >= 4.0 - 1e-4));
        assert!(clip(&sq, |p| p.x - 20.0).is_empty());
        assert_eq!(clip(&sq, |p| 20.0 - p.x).len(), 4);
        // градиент под 135° начинается в левом верхнем углу и кончается в правом нижнем
        let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(120.0, 28.0));
        let (a, m, b) = (Color32::from_rgb(255, 0, 0), Color32::from_rgb(0, 255, 0), Color32::from_rgb(0, 0, 255));
        let ramp = Ramp::new(r, 135.0, [(0.0, a), (0.5, m), (1.0, b)]);
        assert_eq!([ramp.at(r.min), ramp.at(r.center()), ramp.at(r.max)], [a, m, b]);
    }
}
