//! Быстрый просмотр прямо в панели: PDF (PDFium), STL/3MF (OpenGL), картинки и SVG, Word, Excel/CSV.

use crate::model3d::{self, GlModel};
use crate::theme;
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Pdf,
    Model,
    Image,
    Pcb,
    Table,
    Doc,
    Text,
}

pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    Some(match ext.as_str() {
        "pdf" => Kind::Pdf,
        "stl" | "3mf" | "obj" => Kind::Model,
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "svg" | "gif" | "tif" | "tiff" | "ico" => Kind::Image,
        "kicad_pcb" => Kind::Pcb,
        "xlsx" | "xlsm" | "xls" | "xlsb" | "ods" | "csv" => Kind::Table,
        "docx" | "doc" => Kind::Doc,
        _ if crate::index::is_text_file(&format!("x.{ext}")) => Kind::Text,
        _ => {
            // файлы без расширения вроде README, Makefile
            let name = path.file_name()?.to_str()?;
            if crate::index::is_text_file(name) {
                Kind::Text
            } else {
                return None;
            }
        }
    })
}

// ------------------------------------------------------------------ PDF-поток

enum PdfReq {
    Open(PathBuf),
    Render { path: PathBuf, page: usize, width: u32 },
    /// Достать текст постранично (для поиска); низкий приоритет
    Extract(PathBuf),
    /// Каждую страницу в PNG (150 dpi) — в папку рядом с PDF
    ToPng { path: PathBuf, reply: Sender<crate::app::JobResult> },
}

pub enum PdfResp {
    Opened { path: PathBuf, pages: Vec<Vec2> },
    Page { path: PathBuf, page: usize, width: u32, image: ColorImage },
    Error { path: PathBuf, msg: String },
    /// Текст страниц PDF (пустой, если не удалось прочитать)
    Text { path: PathBuf, pages: Vec<String> },
}

/// Где искать pdfium.dll: рядом с Verstak.exe, затем в переменной VERSTAK_PDFIUM, затем в системе.
pub(crate) fn bind_pdfium() -> Result<pdfium_render::prelude::Pdfium, String> {
    use pdfium_render::prelude::Pdfium;
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    if let Ok(d) = std::env::var("VERSTAK_PDFIUM") {
        dirs.push(PathBuf::from(d));
    }
    for d in dirs {
        let lib = Pdfium::pdfium_platform_library_name_at_path(&d);
        if lib.exists() {
            if let Ok(b) = Pdfium::bind_to_library(&lib) {
                return Ok(Pdfium::new(b));
            }
        }
    }
    Pdfium::bind_to_system_library()
        .map(Pdfium::new)
        .map_err(|_| "Не найден pdfium.dll — запустите build.bat ещё раз, он его скачает".to_string())
}

fn pdf_worker(rx: Receiver<PdfReq>, tx: Sender<PdfResp>, ctx: egui::Context) {
    use pdfium_render::prelude::*;
    let pdfium = match bind_pdfium() {
        Ok(p) => p,
        Err(msg) => {
            // отвечаем ошибкой на каждый запрос открытия
            while let Ok(req) = rx.recv() {
                match req {
                    PdfReq::Open(path) => {
                        let _ = tx.send(PdfResp::Error { path, msg: msg.clone() });
                    }
                    PdfReq::Extract(path) => {
                        let _ = tx.send(PdfResp::Text { path, pages: Vec::new() });
                    }
                    PdfReq::ToPng { reply, .. } => {
                        let _ = reply.send(Err(msg.clone()));
                    }
                    PdfReq::Render { .. } => {}
                }
                ctx.request_repaint();
            }
            return;
        }
    };
    let mut current: Option<(PathBuf, PdfDocument)> = None;
    let mut extract: std::collections::VecDeque<PathBuf> = std::collections::VecDeque::new();
    loop {
        // ждём запросы; если есть фоновая работа — не блокируемся
        let mut queue = Vec::new();
        if extract.is_empty() {
            match rx.recv() {
                Ok(r) => queue.push(r),
                Err(_) => return,
            }
        }
        loop {
            match rx.try_recv() {
                Ok(r) => queue.push(r),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        // фоновые запросы текста — в отдельную очередь
        let mut viewer: Vec<PdfReq> = Vec::new();
        for r in queue {
            match r {
                PdfReq::Extract(p) => extract.push_back(p),
                other => viewer.push(other),
            }
        }
        // устаревшие запросы просмотра (другой файл) выкидываем
        if let Some(last) = viewer.iter().rposition(|r| matches!(r, PdfReq::Open(_))) {
            let mut i = 0;
            viewer.retain(|r| {
                i += 1;
                i > last || matches!(r, PdfReq::ToPng { .. }) // конвертация к просмотру не относится
            });
        }
        let busy = !viewer.is_empty();
        for req in viewer {
            // открыть вручную можно любой PDF, но если на нём упадём — будет известно, на каком
            let _now = match &req {
                PdfReq::Open(p) | PdfReq::Extract(p) | PdfReq::Render { path: p, .. } | PdfReq::ToPng { path: p, .. } => crate::reopen::reading(p),
            };
            match req {
                PdfReq::Open(path) => {
                    current = None;
                    match pdfium.load_pdf_from_file(&path, None) {
                        Ok(doc) => {
                            let pages: Vec<Vec2> = doc
                                .pages()
                                .iter()
                                .map(|p| Vec2::new(p.width().value, p.height().value))
                                .collect();
                            let _ = tx.send(PdfResp::Opened { path: path.clone(), pages });
                            current = Some((path, doc));
                        }
                        Err(e) => {
                            let _ = tx.send(PdfResp::Error { path, msg: format!("Не удалось открыть PDF: {e}") });
                        }
                    }
                }
                PdfReq::Render { path, page, width } => {
                    let Some((cur, doc)) = &current else { continue };
                    if *cur != path {
                        continue;
                    }
                    let Ok(p) = doc.pages().get(page as PdfPageIndex) else { continue };
                    let cfg = PdfRenderConfig::new().set_target_width(width as Pixels);
                    if let Ok(img) = p.render_with_config(&cfg).and_then(|b| b.as_image()) {
                        let rgba = img.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let image = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                        let _ = tx.send(PdfResp::Page { path, page, width, image });
                    }
                }
                PdfReq::Extract(_) => {}
                PdfReq::ToPng { path, reply } => {
                    let r = (|| -> Result<Vec<PathBuf>, String> {
                        let doc = pdfium.load_pdf_from_file(&path, None).map_err(|e| format!("Не удалось открыть PDF: {e}"))?;
                        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        let dir = crate::shelf::free_path(path.parent().unwrap_or(Path::new(".")), &format!("{stem}_png"));
                        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                        let mut out = Vec::new();
                        for (i, p) in doc.pages().iter().enumerate() {
                            let w = (p.width().value / 72.0 * 150.0).round() as Pixels;
                            let img = p
                                .render_with_config(&PdfRenderConfig::new().set_target_width(w))
                                .and_then(|b| b.as_image())
                                .map_err(|e| format!("стр. {}: {e}", i + 1))?;
                            let f = dir.join(format!("{stem}_p{:02}.png", i + 1));
                            img.save(&f).map_err(|e| e.to_string())?;
                            out.push(f);
                        }
                        Ok(out)
                    })();
                    let _ = reply.send(r.map(|v| (v, None)));
                }
            }
            ctx.request_repaint();
        }
        // просмотр важнее: текст достаём, только когда очередь просмотра пуста
        if !busy {
            if let Some(path) = extract.pop_front() {
                let mut pages = Vec::new();
                let small = std::fs::metadata(&path).map(|m| m.len() <= 40 * 1024 * 1024).unwrap_or(false);
                if let Some(_now) = small.then(|| crate::reopen::reading(&path)).flatten() {
                    if let Ok(doc) = pdfium.load_pdf_from_file(&path, None) {
                        for p in doc.pages().iter().take(600) {
                            pages.push(p.text().map(|t| t.all()).unwrap_or_default());
                        }
                    }
                }
                let _ = tx.send(PdfResp::Text { path, pages });
                ctx.request_repaint();
            }
        }
    }
}

pub struct PdfEngine {
    tx: Sender<PdfReq>,
    rx: Receiver<PdfResp>,
}

impl PdfEngine {
    pub fn to_png(&self, path: PathBuf) -> Receiver<crate::app::JobResult> {
        let (tx, rx) = mpsc::channel();
        let _ = self.tx.send(PdfReq::ToPng { path, reply: tx });
        rx
    }

    pub fn extract(&self, path: PathBuf) {
        let _ = self.tx.send(PdfReq::Extract(path));
    }
    pub fn try_recv(&self) -> Option<PdfResp> {
        self.rx.try_recv().ok()
    }

    pub fn start(ctx: &egui::Context) -> Self {
        let (tx_req, rx_req) = mpsc::channel();
        let (tx_resp, rx_resp) = mpsc::channel();
        let c = ctx.clone();
        std::thread::spawn(move || pdf_worker(rx_req, tx_resp, c));
        Self { tx: tx_req, rx: rx_resp }
    }
}

// ------------------------------------------------------------------ просмотр

enum Content {
    Loading,
    Error(String),
    Pdf {
        pages: Vec<Vec2>,
        tex: HashMap<usize, (TextureHandle, u32)>,
        requested: HashSet<(usize, u32)>,
    },
    Model {
        gl: Arc<Mutex<GlModel>>,
        triangles: usize,
        size: [f32; 3],
        radius: f32,
        yaw: f32,
        pitch: f32,
        zoom: f32,
        touched: bool,
    },
    Image {
        tex: TextureHandle,
        size: Vec2,
    },
    Pcb(Box<crate::pcb::PcbView>),
    Table(Box<crate::editors::TableView>),
    Doc(Box<crate::editors::DocView>),
    Text(Box<crate::editors::TextView>),
}

pub struct Viewer {
    pub path: PathBuf,
    pub kind: Kind,
    content: Content,
    /// фоновая загрузка модели/картинки
    load_rx: Option<Receiver<Result<Loaded, String>>>,
    pub zoom: f32,
    /// где стояла прокрутка в прошлом кадре: при смене масштаба точка под курсором остаётся на месте
    seen: Seen,
    /// Прокрутить PDF к странице (из результатов поиска)
    pub goto_page: Option<usize>,
    /// Новый документ — сразу в режим правки
    pub start_editing: bool,
}

#[derive(Clone, Copy)]
struct Seen {
    zoom: f32,
    view: egui::Rect,
    offset: Vec2,
}

/// Содержимое с масштабом: мелкое стоит по центру, крупное прокручивается и таскается мышью.
/// `size` — размер при данном масштабе, `paint` рисует в отведённом месте
fn canvas(ui: &mut egui::Ui, zoom: f32, seen: &mut Seen, size: impl Fn(f32) -> Vec2, paint: impl FnOnce(&mut egui::Ui, egui::Rect)) {
    let view = ui.available_size();
    let pad = |z: f32| ((view - size(z)) / 2.0).max(Vec2::ZERO);
    let mut area = egui::ScrollArea::both().auto_shrink([false, false]).scroll_source(egui::scroll_area::ScrollSource::ALL);
    if zoom != seen.zoom {
        let p = ui.input(|i| i.pointer.hover_pos()).filter(|p| seen.view.contains(*p)).unwrap_or(seen.view.center()) - seen.view.min;
        let at = (seen.offset + p - pad(seen.zoom)) * (zoom / seen.zoom);
        area = area.scroll_offset((at + pad(zoom) - p).max(Vec2::ZERO));
    }
    let out = area.show(ui, |ui| {
        let (rect, _) = ui.allocate_exact_size(size(zoom).max(view), egui::Sense::hover());
        paint(ui, egui::Rect::from_center_size(rect.center(), size(zoom)));
    });
    *seen = Seen { zoom, view: out.inner_rect, offset: out.state.clamped_offset() };
}

enum Loaded {
    Mesh(model3d::MeshData),
    Image(ColorImage),
    Pcb(crate::pcb::Board),
    Table(Box<crate::editors::TableView>),
    Doc(Box<crate::editors::DocView>),
    Text(Box<crate::editors::TextView>),
}

impl Viewer {
    pub fn open(path: PathBuf, pdf: &PdfEngine, ctx: &egui::Context) -> Option<Self> {
        let kind = kind_of(&path)?;
        let mut v = Self { path: path.clone(), kind, content: Content::Loading, load_rx: None, zoom: 1.0, seen: Seen { zoom: 1.0, view: egui::Rect::ZERO, offset: Vec2::ZERO }, goto_page: None, start_editing: false };
        match kind {
            Kind::Pdf => {
                let _ = pdf.tx.send(PdfReq::Open(path));
            }
            Kind::Model | Kind::Image | Kind::Pcb | Kind::Table | Kind::Doc | Kind::Text => {
                let (tx, rx) = mpsc::channel();
                let c = ctx.clone();
                std::thread::spawn(move || {
                    let r = match kind {
                        Kind::Model => model3d::load(&path).map(Loaded::Mesh),
                        Kind::Pcb => crate::pcb::load(&path).map(Loaded::Pcb),
                        Kind::Table => crate::editors::TableView::load(&path).map(|t| Loaded::Table(Box::new(t))),
                        Kind::Doc => crate::editors::DocView::load(&path).map(|d| Loaded::Doc(Box::new(d))),
                        Kind::Text => crate::editors::TextView::load(&path).map(|t| Loaded::Text(Box::new(t))),
                        _ => load_image(&path).map(Loaded::Image),
                    };
                    let _ = tx.send(r);
                    c.request_repaint();
                });
                v.load_rx = Some(rx);
            }
        }
        Some(v)
    }

    /// Есть несохранённые правки
    pub fn dirty(&self) -> bool {
        match &self.content {
            Content::Table(t) => t.dirty(),
            Content::Doc(d) => d.dirty(),
            Content::Text(t) => t.dirty(),
            _ => false,
        }
    }

    pub fn editable(&self) -> bool {
        matches!(self.content, Content::Table(_) | Content::Doc(_) | Content::Text(_))
    }

    /// Сохранить правки. Ok(путь) — куда записано (если файл поменяли снаружи — копия рядом)
    pub fn save(&mut self) -> Result<PathBuf, String> {
        match &mut self.content {
            Content::Table(t) => t.save(),
            Content::Doc(d) => d.save(),
            Content::Text(t) => t.save(),
            _ => Err("Этот файл только для просмотра".into()),
        }
    }

    /// Таблица попросила открыть другой файл (копию в .xlsx)
    pub fn take_open_request(&mut self) -> Option<PathBuf> {
        match &mut self.content {
            Content::Table(t) => t.open_next.take(),
            _ => None,
        }
    }

    /// Освободить ресурсы видеокарты
    pub fn close(self, gl: Option<&Arc<eframe::glow::Context>>) {
        if let (Content::Model { gl: m, .. }, Some(gl)) = (self.content, gl) {
            if let Ok(mut m) = m.lock() {
                m.destroy(gl);
            }
        }
    }

    pub fn info(&self) -> String {
        match &self.content {
            Content::Pdf { pages, .. } => format!("{} стр.", pages.len()),
            Content::Model { triangles, size, .. } => format!(
                "{:.1} × {:.1} × {:.1} мм  ·  {} треуг.",
                size[0], size[1], size[2], triangles
            ),
            Content::Image { size, .. } => format!("{} × {} px", size.x as u32, size.y as u32),
            Content::Pcb(v) => v.info(),
            Content::Table(t) => t.info(),
            Content::Doc(d) => {
                let dirty = if d.dirty() { " · изменён" } else { "" };
                theme::plural(d.words(), "слово", "слова", "слов") + dirty
            }
            Content::Text(t) => t.info(),
            _ => String::new(),
        }
    }

    /// Ответ потока PDF, относящийся к просмотру (приложение раздаёт ответы само)
    pub fn on_pdf(&mut self, resp: PdfResp, ctx: &egui::Context) {
        {
            match resp {
                PdfResp::Opened { path, pages } if path == self.path => {
                    self.content = Content::Pdf { pages, tex: HashMap::new(), requested: HashSet::new() };
                }
                PdfResp::Error { path, msg } if path == self.path => self.content = Content::Error(msg),
                PdfResp::Page { path, page, width, image } if path == self.path => {
                    if let Content::Pdf { tex, .. } = &mut self.content {
                        let t = ctx.load_texture(format!("pdf{page}"), image, TextureOptions::LINEAR);
                        tex.insert(page, (t, width));
                    }
                }
                _ => {} // ответ для уже закрытого файла
            }
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.load_rx {
            if let Ok(r) = rx.try_recv() {
                self.load_rx = None;
                self.content = match r {
                    Ok(Loaded::Mesh(m)) => Content::Model {
                        triangles: m.triangles,
                        size: m.size,
                        radius: m.radius,
                        gl: GlModel::new(m),
                        yaw: 0.6,
                        pitch: 0.35,
                        zoom: 1.0,
                        touched: false,
                    },
                    Ok(Loaded::Image(img)) => {
                        let size = Vec2::new(img.resolution()[0] as f32, img.resolution()[1] as f32);
                        Content::Image { tex: ctx.load_texture("preview_img", img, TextureOptions::LINEAR), size }
                    }
                    Ok(Loaded::Pcb(b)) => Content::Pcb(Box::new(crate::pcb::PcbView::new(b))),
                    Ok(Loaded::Table(t)) => Content::Table(t),
                    Ok(Loaded::Doc(mut d)) => {
                        d.start_editing = self.start_editing;
                        Content::Doc(d)
                    }
                    Ok(Loaded::Text(t)) => Content::Text(t),
                    Err(e) => Content::Error(e),
                };
            }
        }
    }

    /// Нарисовать просмотр во всю доступную область
    pub fn ui(&mut self, ui: &mut egui::Ui, pdf: &PdfEngine) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let path = self.path.clone();
        let zoom = self.zoom;
        let goto = &mut self.goto_page;
        let seen = &mut self.seen;
        match &mut self.content {
            Content::Loading => {
                ui.centered_and_justified(|ui| {
                    ui.spinner();
                });
            }
            Content::Error(msg) => {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new(msg.as_str()).color(theme::orange()));
                });
            }
            Content::Pdf { pages, tex, requested } => {
                let ppp = ctx.pixels_per_point();
                let mut visible: Vec<usize> = Vec::new();
                const GAP: f32 = 10.0;
                let avail = ui.available_width();
                let width = |z: f32| (avail * z).max(100.0);
                let height = |w: f32, sz: &Vec2| w * sz.y / sz.x.max(1.0);
                let size = |z: f32| Vec2::new(width(z), pages.iter().map(|sz| height(width(z), sz) + GAP).sum::<f32>());
                canvas(ui, zoom, seen, size, |ui, all| {
                    let w = all.width();
                    let mut y = all.top();
                    for (i, sz) in pages.iter().enumerate() {
                        let h = height(w, sz);
                        let rect = egui::Rect::from_min_size(egui::pos2(all.left(), y), Vec2::new(w, h));
                        y += h + GAP;
                        if *goto == Some(i) {
                            ui.scroll_to_rect(rect, Some(egui::Align::TOP));
                            *goto = None;
                        }
                        // рисуем только видимые страницы и с нужной чёткостью
                        if !ui.is_rect_visible(rect.expand(h)) {
                            continue;
                        }
                        visible.push(i);
                        ui.painter().rect_filled(rect, 8.0, Color32::WHITE); // бумага
                        let want = ((w * ppp).round() as u32).clamp(200, 2400);
                        let have = tex.get(&i).map(|(_, tw)| *tw);
                        let stale = have.map(|tw| tw.abs_diff(want) > want / 6).unwrap_or(true);
                        if stale && !requested.contains(&(i, want)) {
                            requested.insert((i, want));
                            let _ = pdf.tx.send(PdfReq::Render { path: path.clone(), page: i, width: want });
                        }
                        if let Some((t, _)) = tex.get(&i) {
                            egui::Image::new((t.id(), rect.size())).corner_radius(8).paint_at(ui, rect);
                        } else {
                            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, format!("стр. {}", i + 1), egui::FontId::proportional(13.0), Color32::GRAY);
                        }
                    }
                });
                // в памяти держим только страницы рядом с видимыми — толстый даташит не съест видеопамять
                if let (Some(&lo), Some(&hi)) = (visible.iter().min(), visible.iter().max()) {
                    let keep = |p: usize| p + 4 >= lo && p <= hi + 4;
                    tex.retain(|p, _| keep(*p));
                    requested.retain(|(p, _)| keep(*p));
                }
            }
            Content::Model { gl, yaw, pitch, zoom: mz, touched, radius, .. } => {
                let rect = ui.available_rect_before_wrap();
                let resp = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                let acc = theme::accent();
                // сцена: мягкий градиент
                theme::gradient(ui.painter(), rect, theme::R_CARD, &theme::Ramp::two(rect, 180.0, theme::film(22), theme::film(6)));
                if resp.dragged() {
                    let d = resp.drag_delta();
                    *yaw += d.x * 0.01;
                    *pitch = (*pitch + d.y * 0.01).clamp(-1.5, 1.5);
                    *touched = true;
                }
                if resp.hovered() {
                    let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                    if scroll != 0.0 {
                        *mz = (*mz * (1.0 + scroll * 0.0015)).clamp(0.3, 8.0);
                        *touched = true;
                    }
                }
                if resp.double_clicked() {
                    (*yaw, *pitch, *mz) = (0.6, 0.35, 1.0);
                }
                if !*touched {
                    // пока не трогали — медленно вращается, как витрина
                    *yaw += ui.input(|i| i.stable_dt).min(0.05) * 0.5;
                    ctx.request_repaint();
                }
                let body = theme::lerp(Color32::from_rgb(0xC4, 0xC9, 0xD6), acc, 0.12);
                model3d::paint(ui, rect.shrink(2.0), gl.clone(), [*yaw, *pitch, *mz, *radius], body, acc);
                if let Ok(m) = gl.lock() {
                    if let Some(e) = &m.error {
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, e, egui::FontId::proportional(13.0), theme::orange());
                    }
                }
                ui.painter().text(
                    rect.left_bottom() + Vec2::new(12.0, -10.0),
                    egui::Align2::LEFT_BOTTOM,
                    "тяни — вращать · колесо — масштаб · двойной клик — сброс",
                    egui::FontId::proportional(11.0),
                    theme::text_2(),
                );
            }
            Content::Pcb(v) => v.ui(ui),
            Content::Table(t) => t.ui(ui),
            Content::Doc(d) => d.ui(ui, zoom),
            Content::Text(t) => t.ui(ui, zoom),
            Content::Image { tex, size } => {
                let avail = ui.available_size();
                let fit = (avail.x / size.x).min(avail.y / size.y).min(1.0);
                canvas(ui, zoom, seen, |z| *size * fit * z, |ui, rect| {
                    egui::Image::new((tex.id(), rect.size())).corner_radius(8).paint_at(ui, rect);
                });
            }
        }
    }
}

fn load_image(path: &Path) -> Result<ColorImage, String> {
    if crate::office::ext(path) == "svg" {
        let rgba = crate::office::render_svg(path, 2048)?;
        return Ok(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()));
    }
    let img = image::open(path).map_err(|e| format!("Не удалось открыть картинку: {e}"))?;
    // очень большие фото уменьшаем, чтобы текстура не съела видеопамять
    let img = if img.width().max(img.height()) > 4096 { img.thumbnail(4096, 4096) } else { img };
    let rgba = img.to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

