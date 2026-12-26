//! Просмотр печатной платы KiCad (.kicad_pcb) и интерактивный BOM — как Interactive HTML BOM,
//! только прямо в панели: клик по строке BOM подсвечивает компоненты на плате и наоборот.

use crate::theme;
use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, Vec2};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

// ------------------------------------------------------------------ S-выражения

#[derive(Debug, Clone)]
pub enum Sx {
    Atom(String),
    List(Vec<Sx>),
}

impl Sx {
    fn head(&self) -> Option<&str> {
        match self {
            Sx::List(v) => match v.first() {
                Some(Sx::Atom(a)) => Some(a.as_str()),
                _ => None,
            },
            _ => None,
        }
    }
    fn items(&self) -> &[Sx] {
        match self {
            Sx::List(v) => v,
            _ => &[],
        }
    }
    fn atom(&self, i: usize) -> Option<&str> {
        match self.items().get(i) {
            Some(Sx::Atom(a)) => Some(a.as_str()),
            _ => None,
        }
    }
    fn num(&self, i: usize) -> Option<f32> {
        self.atom(i)?.parse().ok()
    }
    /// Первый дочерний список с именем `name`
    fn child(&self, name: &str) -> Option<&Sx> {
        self.items().iter().find(|c| c.head() == Some(name))
    }
    fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Sx> + 'a {
        self.items().iter().filter(move |c| c.head() == Some(name))
    }
    fn xy(&self, name: &str) -> Option<Pos2> {
        let c = self.child(name)?;
        Some(Pos2::new(c.num(1)?, c.num(2)?))
    }
}

pub fn parse_sx(src: &str) -> Result<Sx, String> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut stack: Vec<Vec<Sx>> = vec![Vec::new()];
    while i < b.len() {
        match b[i] {
            b'(' => {
                stack.push(Vec::new());
                i += 1;
            }
            b')' => {
                let list = stack.pop().ok_or("лишняя «)»")?;
                stack.last_mut().ok_or("лишняя «)»")?.push(Sx::List(list));
                i += 1;
            }
            b'"' => {
                i += 1;
                let mut s = Vec::new();
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        i += 1;
                        s.push(match b[i] {
                            b'n' => b'\n',
                            c => c,
                        });
                    } else {
                        s.push(b[i]);
                    }
                    i += 1;
                }
                i += 1;
                stack.last_mut().ok_or("ошибка разбора")?.push(Sx::Atom(String::from_utf8_lossy(&s).into_owned()));
            }
            c if c.is_ascii_whitespace() => i += 1,
            _ => {
                let start = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'(' && b[i] != b')' {
                    i += 1;
                }
                stack.last_mut().ok_or("ошибка разбора")?.push(Sx::Atom(String::from_utf8_lossy(&b[start..i]).into_owned()));
            }
        }
    }
    let mut top = stack.pop().ok_or("пустой файл")?;
    if !stack.is_empty() {
        return Err("файл обрывается (не хватает «)»)".into());
    }
    top.pop().ok_or_else(|| "пустой файл".into())
}

// ------------------------------------------------------------------ модель платы

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    Front,
    Back,
}

#[derive(Debug, Clone)]
pub struct Pad {
    /// Четыре угла (или центр+радиус для круглых)
    pub poly: Vec<Pos2>,
    pub circle: Option<(Pos2, f32)>,
    pub through: bool,
    pub pin1: bool,
}

#[derive(Debug, Clone)]
pub struct Footprint {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub side: Side,
    pub pads: Vec<Pad>,
    /// Линии шелкографии (уже в координатах платы)
    pub silk: Vec<[Pos2; 2]>,
    pub bbox: Rect,
    pub in_bom: bool,
    /// Номер детали LCSC/JLCPCB, если указан в свойствах
    pub lcsc: String,
}

#[derive(Debug, Clone)]
pub struct Track {
    pub a: Pos2,
    pub b: Pos2,
    pub width: f32,
    pub side: Side,
}

#[derive(Debug)]
pub struct Board {
    pub outline: Vec<[Pos2; 2]>,
    pub footprints: Vec<Footprint>,
    pub tracks: Vec<Track>,
    pub vias: Vec<(Pos2, f32)>,
    pub bounds: Rect,
    pub layers: usize,
}

/// Строка BOM: одинаковые номинал + корпус
#[derive(Debug, Clone)]
pub struct BomRow {
    pub value: String,
    pub footprint: String,
    pub lcsc: String,
    pub refs: Vec<String>,
    pub fps: Vec<usize>,
}

/// Поворот в системе KiCad (ось Y вниз, угол против часовой стрелки на экране)
fn rot(p: Pos2, deg: f32) -> Pos2 {
    let (s, c) = deg.to_radians().sin_cos();
    Pos2::new(p.x * c + p.y * s, -p.x * s + p.y * c)
}

fn arc_points(a: Pos2, m: Pos2, b: Pos2) -> Vec<Pos2> {
    // окружность через три точки
    let d = 2.0 * (a.x * (m.y - b.y) + m.x * (b.y - a.y) + b.x * (a.y - m.y));
    if d.abs() < 1e-9 {
        return vec![a, b];
    }
    let sq = |p: Pos2| p.x * p.x + p.y * p.y;
    let ux = (sq(a) * (m.y - b.y) + sq(m) * (b.y - a.y) + sq(b) * (a.y - m.y)) / d;
    let uy = (sq(a) * (b.x - m.x) + sq(m) * (a.x - b.x) + sq(b) * (m.x - a.x)) / d;
    let c = Pos2::new(ux, uy);
    let r = (a - c).length();
    let ang = |p: Pos2| (p.y - c.y).atan2(p.x - c.x);
    let (a0, am, mut a1) = (ang(a), ang(m), ang(b));
    // идём от a к b через m
    let norm = |x: f32| x.rem_euclid(std::f32::consts::TAU);
    let ccw = norm(am - a0) < norm(a1 - a0);
    if ccw {
        a1 = a0 + norm(a1 - a0);
    } else {
        a1 = a0 - norm(a0 - a1);
    }
    let n = 24;
    (0..=n)
        .map(|i| {
            let t = a0 + (a1 - a0) * i as f32 / n as f32;
            Pos2::new(c.x + r * t.cos(), c.y + r * t.sin())
        })
        .collect()
}

fn graphic_segments(g: &Sx, tf: &dyn Fn(Pos2) -> Pos2) -> Vec<[Pos2; 2]> {
    let mut out = Vec::new();
    let head = g.head().unwrap_or("");
    let kind = head.split('_').nth(1).unwrap_or("");
    match kind {
        "line" => {
            if let (Some(a), Some(b)) = (g.xy("start"), g.xy("end")) {
                out.push([tf(a), tf(b)]);
            }
        }
        "rect" => {
            if let (Some(a), Some(b)) = (g.xy("start"), g.xy("end")) {
                let c = [a, Pos2::new(b.x, a.y), b, Pos2::new(a.x, b.y)];
                for i in 0..4 {
                    out.push([tf(c[i]), tf(c[(i + 1) % 4])]);
                }
            }
        }
        "circle" => {
            if let (Some(c), Some(e)) = (g.xy("center"), g.xy("end")) {
                let r = (e - c).length();
                let pts: Vec<Pos2> = (0..=32)
                    .map(|i| {
                        let t = std::f32::consts::TAU * i as f32 / 32.0;
                        tf(Pos2::new(c.x + r * t.cos(), c.y + r * t.sin()))
                    })
                    .collect();
                out.extend(pts.windows(2).map(|w| [w[0], w[1]]));
            }
        }
        "arc" => {
            if let (Some(a), Some(m), Some(b)) = (g.xy("start"), g.xy("mid"), g.xy("end")) {
                let pts: Vec<Pos2> = arc_points(a, m, b).into_iter().map(tf).collect();
                out.extend(pts.windows(2).map(|w| [w[0], w[1]]));
            }
        }
        "poly" => {
            if let Some(pts) = g.child("pts") {
                let v: Vec<Pos2> = pts.children("xy").filter_map(|p| Some(tf(Pos2::new(p.num(1)?, p.num(2)?)))).collect();
                for i in 0..v.len() {
                    out.push([v[i], v[(i + 1) % v.len()]]);
                }
            }
        }
        _ => {}
    }
    out
}

fn layer_of(n: &Sx) -> String {
    n.child("layer").and_then(|l| l.atom(1)).unwrap_or("").to_string()
}

pub fn load(path: &Path) -> Result<Board, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let root = parse_sx(&text)?;
    if root.head() != Some("kicad_pcb") {
        return Err("Это не файл платы KiCad".into());
    }
    let mut b = Board {
        outline: Vec::new(),
        footprints: Vec::new(),
        tracks: Vec::new(),
        vias: Vec::new(),
        bounds: Rect::NOTHING,
        layers: root
            .child("layers")
            .map(|l| l.items().iter().skip(1).filter(|x| x.atom(1).map(|n| n.ends_with(".Cu")).unwrap_or(false)).count())
            .unwrap_or(2),
    };
    let ident = |p: Pos2| p;
    for n in root.items() {
        match n.head() {
            Some(h) if h.starts_with("gr_") && layer_of(n) == "Edge.Cuts" => b.outline.extend(graphic_segments(n, &ident)),
            Some("segment") => {
                if let (Some(a), Some(c)) = (n.xy("start"), n.xy("end")) {
                    let side = if layer_of(n) == "B.Cu" { Side::Back } else { Side::Front };
                    let width = n.child("width").and_then(|w| w.num(1)).unwrap_or(0.25);
                    if matches!(layer_of(n).as_str(), "F.Cu" | "B.Cu") {
                        b.tracks.push(Track { a, b: c, width, side });
                    }
                }
            }
            Some("via") => {
                if let Some(p) = n.xy("at") {
                    b.vias.push((p, n.child("size").and_then(|s| s.num(1)).unwrap_or(0.6) / 2.0));
                }
            }
            Some("footprint") => {
                if let Some(f) = load_footprint(n) {
                    b.footprints.push(f);
                }
            }
            _ => {}
        }
    }
    // границы: по контуру, а если его нет — по компонентам
    let mut r = Rect::NOTHING;
    for s in &b.outline {
        r.extend_with(s[0]);
        r.extend_with(s[1]);
    }
    if !r.is_positive() {
        for f in &b.footprints {
            r = r.union(f.bbox);
        }
    }
    b.bounds = if r.is_positive() { r } else { Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0)) };
    Ok(b)
}

fn load_footprint(n: &Sx) -> Option<Footprint> {
    let at = n.child("at")?;
    let pos = Pos2::new(at.num(1)?, at.num(2)?);
    let ang = at.num(3).unwrap_or(0.0);
    let side = if layer_of(n) == "B.Cu" { Side::Back } else { Side::Front };
    let prop = |name: &str| -> String {
        n.children("property")
            .find(|p| p.atom(1) == Some(name))
            .and_then(|p| p.atom(2))
            .map(|s| s.to_string())
            // KiCad 5: (fp_text reference "R1")
            .or_else(|| n.children("fp_text").find(|t| t.atom(1) == Some(&name.to_lowercase())).and_then(|t| t.atom(2)).map(|s| s.to_string()))
            .unwrap_or_default()
    };
    let attr = n.child("attr");
    let has_attr = |a: &str| attr.map(|x| x.items().iter().any(|i| matches!(i, Sx::Atom(s) if s == a))).unwrap_or(false);
    let tf = move |p: Pos2| pos + rot(p, ang).to_vec2();
    let mut pads = Vec::new();
    let mut bbox = Rect::NOTHING;
    for p in n.children("pad") {
        let Some(pat) = p.child("at") else { continue };
        let Some(c) = pat.num(1).zip(pat.num(2)).map(|(x, y)| tf(Pos2::new(x, y))) else { continue };
        // угол площадки в файле уже включает поворот компонента
        let pang = pat.num(3).unwrap_or(ang);
        let size = p.child("size").and_then(|s| Some(Vec2::new(s.num(1)?, s.num(2)?))).unwrap_or(Vec2::splat(1.0));
        let shape = p.atom(3).unwrap_or("rect");
        let through = p.atom(2).map(|t| t.contains("thru")).unwrap_or(false);
        let pin1 = matches!(p.atom(1), Some("1") | Some("A1"));
        let (hw, hh) = (size.x / 2.0, size.y / 2.0);
        let corners = [Pos2::new(-hw, -hh), Pos2::new(hw, -hh), Pos2::new(hw, hh), Pos2::new(-hw, hh)];
        let poly: Vec<Pos2> = corners.iter().map(|q| c + rot(*q, pang).to_vec2()).collect();
        for q in &poly {
            bbox.extend_with(*q);
        }
        let circle = (shape == "circle" || (shape == "oval" && (size.x - size.y).abs() < 1e-3)).then_some((c, hw));
        pads.push(Pad { poly, circle, through, pin1 });
    }
    let mut silk = Vec::new();
    for g in n.items() {
        let Some(h) = g.head() else { continue };
        if !h.starts_with("fp_") || h == "fp_text" {
            continue;
        }
        let l = layer_of(g);
        if l.ends_with("SilkS") || l.ends_with("Fab") || l.ends_with("CrtYd") {
            let segs = graphic_segments(g, &tf);
            if l.ends_with("CrtYd") {
                for s in &segs {
                    bbox.extend_with(s[0]);
                    bbox.extend_with(s[1]);
                }
            } else if l.ends_with("SilkS") {
                silk.extend(segs);
            }
        }
    }
    if !bbox.is_positive() {
        bbox = Rect::from_center_size(pos, Vec2::splat(1.0));
    }
    Some(Footprint {
        reference: prop("Reference"),
        value: prop("Value"),
        footprint: n.atom(1).unwrap_or("").rsplit(':').next().unwrap_or("").to_string(),
        side,
        pads,
        silk,
        bbox,
        in_bom: !has_attr("exclude_from_bom") && !has_attr("dnp") && !has_attr("board_only"),
        lcsc: ["LCSC", "LCSC Part", "LCSC Part #", "JLCPCB Part #", "JLC"]
            .iter()
            .map(|k| prop(k))
            .find(|v| !v.trim().is_empty())
            .unwrap_or_default(),
    })
}

/// BOM в формате JLCPCB (Comment, Designator, Footprint, LCSC Part #)
pub fn bom_csv(rows: &[BomRow]) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut out = String::from("Comment,Designator,Footprint,LCSC Part #,Quantity\n");
    for r in rows {
        out += &format!("{},{},{},{},{}\n", q(&r.value), q(&r.refs.join(",")), q(&r.footprint), q(&r.lcsc), r.refs.len());
    }
    out
}

/// Медные слои платы в порядке KiCad (F.Cu, In1.Cu…, B.Cu)
pub fn copper_layers(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return vec!["F.Cu".into(), "B.Cu".into()] };
    let Ok(root) = parse_sx(&text) else { return vec!["F.Cu".into(), "B.Cu".into()] };
    let mut inner: Vec<String> = root
        .child("layers")
        .map(|l| l.items().iter().filter_map(|x| x.atom(1)).filter(|n| n.starts_with("In") && n.ends_with(".Cu")).map(String::from).collect())
        .unwrap_or_default();
    inner.sort_by_key(|n| n.trim_start_matches("In").trim_end_matches(".Cu").parse::<u32>().unwrap_or(0));
    let mut v = vec!["F.Cu".to_string()];
    v.extend(inner);
    v.push("B.Cu".into());
    v
}

/// Естественная сортировка обозначений: C2 < C10
fn ref_key(r: &str) -> (String, u32) {
    let letters: String = r.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let num: u32 = r[letters.len()..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
    (letters, num)
}

pub fn bom(board: &Board) -> Vec<BomRow> {
    let mut map: BTreeMap<(String, String, String), BomRow> = BTreeMap::new();
    for (i, f) in board.footprints.iter().enumerate() {
        if !f.in_bom || f.reference.is_empty() || f.reference.starts_with('#') {
            continue;
        }
        let prefix = ref_key(&f.reference).0;
        let row = map.entry((prefix, f.value.clone(), f.footprint.clone())).or_insert_with(|| BomRow {
            value: f.value.clone(),
            footprint: f.footprint.clone(),
            lcsc: String::new(),
            refs: Vec::new(),
            fps: Vec::new(),
        });
        row.refs.push(f.reference.clone());
        row.fps.push(i);
        if row.lcsc.is_empty() {
            row.lcsc = f.lcsc.clone();
        }
    }
    let mut rows: Vec<BomRow> = map.into_values().collect();
    for r in &mut rows {
        let mut pairs: Vec<(String, usize)> = r.refs.drain(..).zip(r.fps.drain(..)).collect();
        pairs.sort_by_key(|(r, _)| ref_key(r));
        (r.refs, r.fps) = pairs.into_iter().unzip();
    }
    // как в iBOM: сначала C, R, потом остальное; внутри — по первому номеру
    rows.sort_by_key(|r| {
        let (p, n) = ref_key(&r.refs[0]);
        let order = match p.as_str() {
            "C" => 0,
            "R" => 1,
            "L" => 2,
            "D" => 3,
            "Q" => 4,
            "U" => 5,
            "J" => 6,
            _ => 7,
        };
        (order, p, n)
    });
    rows
}

// ------------------------------------------------------------------ просмотр

#[derive(Clone, Copy, PartialEq)]
pub enum ShowSide {
    Front,
    Back,
    Both,
}

pub struct PcbView {
    pub board: Board,
    pub rows: Vec<BomRow>,
    pub show: ShowSide,
    pub selected: Option<usize>,
    pub hovered_fp: Option<usize>,
    pub filter: String,
    /// Отмеченные как «уже запаяно»
    pub placed: HashSet<String>,
    zoom: f32,
    pan: Vec2,
    fitted: bool,
}

impl PcbView {
    pub fn new(board: Board) -> Self {
        let rows = bom(&board);
        Self {
            board,
            rows,
            show: ShowSide::Both,
            selected: None,
            hovered_fp: None,
            filter: String::new(),
            placed: HashSet::new(),
            zoom: 1.0,
            pan: Vec2::ZERO,
            fitted: false,
        }
    }

    pub fn info(&self) -> String {
        let b = self.board.bounds;
        let n: usize = self.rows.iter().map(|r| r.refs.len()).sum();
        format!(
            "{:.1} × {:.1} мм · {} · {} · {} BOM",
            b.width(),
            b.height(),
            theme::plural(self.board.layers, "слой", "слоя", "слоёв"),
            theme::plural(n, "компонент", "компонента", "компонентов"),
            theme::plural(self.rows.len(), "позиция", "позиции", "позиций")
        )
    }

    fn visible_side(&self, s: Side) -> bool {
        match self.show {
            ShowSide::Front => s == Side::Front,
            ShowSide::Back => s == Side::Back,
            ShowSide::Both => true,
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        // --- панель управления
        ui.horizontal_wrapped(|ui| {
            for (s, label) in [(ShowSide::Front, "Верх"), (ShowSide::Back, "Низ"), (ShowSide::Both, "Обе")] {
                if theme::chip(ui, label, self.show == s).clicked() {
                    self.show = s;
                }
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("R12, 10k, 0805…")
                    .desired_width((ui.available_width() - 10.0).clamp(80.0, 220.0)),
            );
        });
        ui.add_space(4.0);
        let total_h = ui.available_height();
        let board_h = (total_h * 0.55).max(160.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), board_h), egui::Sense::click_and_drag());
        self.board_canvas(ui, rect, &resp);
        ui.add_space(6.0);
        self.bom_list(ui);
    }

    fn board_canvas(&mut self, ui: &egui::Ui, rect: Rect, resp: &egui::Response) {
        // плата тёмная в любой теме: акцент светлой темы на ней потерялся бы
        let acc = if theme::cur().light { Color32::from_rgb(0x6F, 0xE3, 0xC8) } else { theme::accent() };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, theme::R_CARD, Color32::from_rgb(0x0C, 0x0F, 0x13));
        let b = self.board.bounds;
        // вписать плату
        let fit = ((rect.width() - 24.0) / b.width()).min((rect.height() - 24.0) / b.height()).max(0.01);
        if !self.fitted || resp.double_clicked() {
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
            self.fitted = true;
        }
        if resp.dragged() {
            self.pan += resp.drag_delta();
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let old = self.zoom;
                self.zoom = (self.zoom * (1.0 + scroll * 0.002)).clamp(0.5, 40.0);
                // приближаем к курсору
                if let Some(m) = ui.input(|i| i.pointer.hover_pos()) {
                    let c = rect.center() + self.pan;
                    self.pan += (m - c) * (1.0 - self.zoom / old);
                }
            }
        }
        let flip = self.show == ShowSide::Back; // низ смотрим зеркально, как перевёрнутую плату
        let scale = fit * self.zoom;
        let center = rect.center() + self.pan;
        let bc = b.center();
        let to = |p: Pos2| -> Pos2 {
            let mut d = p - bc;
            if flip {
                d.x = -d.x;
            }
            center + d * scale
        };
        // плата
        let br = Rect::from_two_pos(to(b.min), to(b.max));
        painter.rect_filled(br, 4.0, Color32::from_rgb(0x0F, 0x3B, 0x2C));
        // дорожки
        for t in &self.board.tracks {
            if !self.visible_side(t.side) {
                continue;
            }
            let col = if t.side == Side::Front { Color32::from_rgba_unmultiplied(0xC8, 0x8A, 0x3A, 70) } else { Color32::from_rgba_unmultiplied(0x4A, 0x8F, 0xD8, 60) };
            painter.line_segment([to(t.a), to(t.b)], Stroke::new((t.width * scale).max(0.6), col));
        }
        for (p, r) in &self.board.vias {
            painter.circle_filled(to(*p), (r * scale).max(0.8), Color32::from_rgba_unmultiplied(0xB0, 0xB0, 0xB0, 90));
        }
        for s in &self.board.outline {
            painter.line_segment([to(s[0]), to(s[1])], Stroke::new(1.5, Color32::from_rgb(0xE8, 0xD8, 0x6A)));
        }
        let sel: HashSet<usize> = self.selected.and_then(|i| self.rows.get(i)).map(|r| r.fps.iter().copied().collect()).unwrap_or_default();
        let hover_pos = resp.hover_pos();
        let mut hovered = None;
        // сначала невыбранные, потом выбранные — чтобы подсветка была сверху
        for pass in 0..2 {
            for (i, f) in self.board.footprints.iter().enumerate() {
                if !self.visible_side(f.side) || sel.contains(&i) != (pass == 1) {
                    continue;
                }
                let is_sel = pass == 1;
                let bb = Rect::from_two_pos(to(f.bbox.min), to(f.bbox.max));
                if is_sel {
                    painter.rect_filled(bb.expand(2.0), 3.0, theme::with_alpha(acc, 0.30));
                    painter.rect_stroke(bb.expand(2.0), 3.0, Stroke::new(1.5, acc), egui::StrokeKind::Outside);
                }
                if let Some(m) = hover_pos {
                    if bb.contains(m) {
                        hovered = Some(i);
                    }
                }
                for s in &f.silk {
                    painter.line_segment([to(s[0]), to(s[1])], Stroke::new(0.8, Color32::from_rgba_unmultiplied(0xEE, 0xEE, 0xEE, 120)));
                }
                let pad_col = if is_sel {
                    acc
                } else if self.placed.contains(&f.reference) {
                    Color32::from_rgb(0x55, 0x66, 0x5E)
                } else if f.side == Side::Front {
                    Color32::from_rgb(0xD4, 0xA2, 0x3A)
                } else {
                    Color32::from_rgb(0x5E, 0x9E, 0xD6)
                };
                for p in &f.pads {
                    if let Some((c, r)) = p.circle {
                        painter.circle_filled(to(c), (r * scale).max(0.7), pad_col);
                    } else {
                        let pts: Vec<Pos2> = p.poly.iter().map(|q| to(*q)).collect();
                        painter.add(Shape::convex_polygon(pts, pad_col, Stroke::NONE));
                    }
                    if p.through {
                        let c = p.circle.map(|(c, _)| c).unwrap_or_else(|| Pos2::new((p.poly[0].x + p.poly[2].x) / 2.0, (p.poly[0].y + p.poly[2].y) / 2.0));
                        painter.circle_filled(to(c), (0.3 * scale).max(0.5), Color32::from_rgb(0x10, 0x18, 0x14));
                    }
                    if p.pin1 && is_sel {
                        let c = p.circle.map(|(c, _)| c).unwrap_or(p.poly[0]);
                        painter.circle_stroke(to(c), (0.6 * scale).max(2.5), Stroke::new(1.2, Color32::WHITE));
                    }
                }
            }
        }
        self.hovered_fp = hovered;
        if let Some(i) = hovered {
            let f = &self.board.footprints[i];
            resp.clone().on_hover_text(format!("{} · {} · {}", f.reference, f.value, f.footprint));
            if resp.clicked() {
                self.selected = self.rows.iter().position(|r| r.fps.contains(&i));
            }
        }
        painter.text(
            rect.left_bottom() + Vec2::new(10.0, -8.0),
            egui::Align2::LEFT_BOTTOM,
            "тяни — двигать · колесо — масштаб · двойной клик — вписать",
            egui::FontId::proportional(11.0),
            Color32::from_rgb(0x8E, 0x9A, 0xA8), // плата тёмная в любой теме
        );
    }

    fn bom_list(&mut self, ui: &mut egui::Ui) {
        let q = self.filter.trim().to_lowercase();
        let mut click: Option<usize> = None;
        let mut toggle: Option<usize> = None;
        let hovered_row = self.hovered_fp.and_then(|f| self.rows.iter().position(|r| r.fps.contains(&f)));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (i, r) in self.rows.iter().enumerate() {
                if !q.is_empty() {
                    let hay = format!("{} {} {}", r.value, r.footprint, r.refs.join(" ")).to_lowercase();
                    if !q.split_whitespace().all(|w| hay.contains(w)) {
                        continue;
                    }
                }
                let sides: Vec<Side> = r.fps.iter().map(|f| self.board.footprints[*f].side).collect();
                if !sides.iter().any(|s| self.visible_side(*s)) {
                    continue;
                }
                let done = r.refs.iter().all(|x| self.placed.contains(x));
                let selected = self.selected == Some(i);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), egui::Sense::click());
                let hl = resp.hovered() || selected || hovered_row == Some(i);
                if hl {
                    ui.painter().rect_filled(rect, theme::R_CTRL, theme::film(20));
                }
                if selected {
                    ui.painter().rect_stroke(rect, theme::R_CTRL, Stroke::new(1.4, theme::accent()), egui::StrokeKind::Inside);
                }
                // галочка «запаяно»
                let cb = Rect::from_center_size(Pos2::new(rect.left() + 16.0, rect.center().y), Vec2::splat(14.0));
                let cb_resp = ui.interact(cb.expand(4.0), ui.scope_id().with(("cb", i)), egui::Sense::click());
                ui.painter().rect_stroke(cb, 4.0, Stroke::new(1.2, theme::film(120)), egui::StrokeKind::Inside);
                if done {
                    ui.painter().rect_filled(cb, 4.0, theme::green());
                    ui.painter().add(Shape::line(
                        vec![cb.left_center() + Vec2::new(3.0, 0.0), cb.center_bottom() + Vec2::new(0.0, -3.5), cb.right_top() + Vec2::new(-3.0, 3.5)],
                        Stroke::new(1.8, Color32::BLACK),
                    ));
                }
                if cb_resp.clicked() {
                    toggle = Some(i);
                }
                let tc = if done { theme::text_2() } else { theme::text() };
                let x = rect.left() + 34.0;
                let painter = ui.painter_at(rect);
                painter.text(Pos2::new(x, rect.top() + 9.0), egui::Align2::LEFT_CENTER, format!("{} × {}", r.refs.len(), r.value), egui::FontId::new(13.5, theme::semibold()), tc);
                painter.text(Pos2::new(x, rect.bottom() - 9.0), egui::Align2::LEFT_CENTER, r.refs.join(", "), egui::FontId::proportional(11.0), theme::text_2());
                painter.text(Pos2::new(rect.right() - 8.0, rect.top() + 9.0), egui::Align2::RIGHT_CENTER, &r.footprint, egui::FontId::proportional(11.0), theme::text_2());
                if resp.clicked() && !cb_resp.clicked() {
                    click = Some(i);
                }
            }
            ui.add_space(10.0);
        });
        if let Some(i) = click {
            self.selected = if self.selected == Some(i) { None } else { Some(i) };
        }
        if let Some(i) = toggle {
            let refs = self.rows[i].refs.clone();
            let all = refs.iter().all(|r| self.placed.contains(r));
            for r in refs {
                if all {
                    self.placed.remove(&r);
                } else {
                    self.placed.insert(r);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINI: &str = r#"(kicad_pcb (version 20241229)
      (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
      (gr_rect (start 0 0) (end 50 30) (layer "Edge.Cuts"))
      (segment (start 1 1) (end 10 1) (width 0.25) (layer "F.Cu") (net 1))
      (footprint "Resistor_SMD:R_0805_2012Metric" (layer "F.Cu") (at 10 10 90)
        (property "Reference" "R10" (at 0 0 0)) (property "Value" "10k" (at 0 0 0))
        (pad "1" smd roundrect (at -1 0 90) (size 1 1.2) (layers "F.Cu"))
        (pad "2" smd roundrect (at 1 0 90) (size 1 1.2) (layers "F.Cu")))
      (footprint "Resistor_SMD:R_0805_2012Metric" (layer "B.Cu") (at 20 10 0)
        (property "Reference" "R2" (at 0 0 0)) (property "Value" "10k" (at 0 0 0))
        (pad "1" smd rect (at -1 0) (size 1 1.2) (layers "B.Cu")))
      (footprint "Capacitor_SMD:C_0805" (layer "F.Cu") (at 30 10 0)
        (property "Reference" "C1" (at 0 0 0)) (property "Value" "100n \"X7R\"" (at 0 0 0))
        (attr smd exclude_from_bom)
        (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu")))
    )"#;

    #[test]
    fn parses_board_and_groups_bom() {
        let root = parse_sx(MINI).unwrap();
        assert_eq!(root.head(), Some("kicad_pcb"));
        let p = std::env::temp_dir().join(format!("verstak_{}.kicad_pcb", std::process::id()));
        std::fs::write(&p, MINI).unwrap();
        let b = load(&p).unwrap();
        std::fs::remove_file(&p).ok();
        assert_eq!(b.layers, 2);
        assert_eq!(b.outline.len(), 4);
        assert_eq!(b.tracks.len(), 1);
        assert_eq!(b.footprints.len(), 3);
        assert_eq!(b.bounds.width(), 50.0);
        // поворот 90°: площадка (-1,0) уходит по Y
        let r10 = &b.footprints[0];
        let c = r10.pads[0].poly.iter().fold(Vec2::ZERO, |a, q| a + q.to_vec2()) / 4.0;
        assert!((c.x - 10.0).abs() < 1e-4 && (c.y - 11.0).abs() < 1e-4, "{c:?}");
        let rows = bom(&b);
        assert_eq!(rows.len(), 1, "C1 исключён из BOM");
        assert_eq!(rows[0].refs, vec!["R2", "R10"], "естественная сортировка");
        assert_eq!(b.footprints[2].value, "100n \"X7R\"");
    }

    /// Проверка на настоящей плате: VERSTAK_TEST_PCB=путь cargo test -- --ignored
    #[test]
    #[ignore]
    fn real_board() {
        let p = std::env::var("VERSTAK_TEST_PCB").unwrap();
        let t = std::time::Instant::now();
        let b = load(Path::new(&p)).unwrap();
        let rows = bom(&b);
        eprintln!(
            "загружено за {:?}: {} компонентов, {} дорожек, {} via, контур {} отрезков, {:?}, {} строк BOM",
            t.elapsed(), b.footprints.len(), b.tracks.len(), b.vias.len(), b.outline.len(), b.bounds, rows.len()
        );
        for r in rows.iter().take(8) {
            eprintln!("  {} × {:<12} {:<28} {}", r.refs.len(), r.value, r.footprint, r.refs.join(","));
        }
        assert!(!b.footprints.is_empty());
    }

    #[test]
    fn arc_through_three_points() {
        let pts = arc_points(Pos2::new(1.0, 0.0), Pos2::new(0.0, 1.0), Pos2::new(-1.0, 0.0));
        assert!(pts.iter().all(|p| (p.to_vec2().length() - 1.0).abs() < 1e-3));
        assert!(pts.iter().any(|p| p.y > 0.9), "дуга идёт через середину");
    }
}
