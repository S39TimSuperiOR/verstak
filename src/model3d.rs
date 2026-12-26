//! 3D-модели: чтение STL/3MF и отрисовка на видеокарте (OpenGL через egui_glow).

use eframe::egui;
use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Готовая к отрисовке модель: треугольники с нормалями, уже отцентрованные.
pub struct MeshData {
    /// x,y,z, nx,ny,nz на каждую вершину (по 3 вершины на треугольник)
    pub verts: Vec<f32>,
    pub triangles: usize,
    /// Габариты в единицах файла (обычно мм): X, Y, Z (Z — вверх, как в CAD)
    pub size: [f32; 3],
    /// Радиус описанной сферы отцентрованной модели — чтобы камера вписала её целиком
    pub radius: f32,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-12 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 0.0, 1.0] }
}

/// Из списка треугольников (в координатах файла, Z вверх) — центрированный меш единичного размера.
pub fn build(tris: &[[[f32; 3]; 3]]) -> Result<MeshData, String> {
    if tris.is_empty() {
        return Err("В файле нет треугольников".into());
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for t in tris {
        for v in t {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
    }
    let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let c = [(hi[0] + lo[0]) / 2.0, (hi[1] + lo[1]) / 2.0, (hi[2] + lo[2]) / 2.0];
    let s = 2.0 / size[0].max(size[1]).max(size[2]).max(1e-6);
    let mut verts = Vec::with_capacity(tris.len() * 18);
    let mut radius: f32 = 0.0;
    for t in tris {
        let n = normalize(cross(sub(t[1], t[0]), sub(t[2], t[0])));
        for v in t {
            // CAD: Z вверх → OpenGL: Y вверх
            let p = [(v[0] - c[0]) * s, (v[2] - c[2]) * s, -(v[1] - c[1]) * s];
            radius = radius.max((p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt());
            verts.extend_from_slice(&[p[0], p[1], p[2], n[0], n[2], -n[1]]);
        }
    }
    Ok(MeshData { verts, triangles: tris.len(), size, radius: radius.max(0.1) })
}

pub type Tri = [[f32; 3]; 3];

pub fn load(path: &Path) -> Result<MeshData, String> {
    build(&load_triangles(path)?)
}

/// Треугольники в исходных координатах файла (мм), без центровки — для конвертеров
pub fn load_triangles(path: &Path) -> Result<Vec<Tri>, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let tris = match ext.as_str() {
        "stl" => load_stl(path),
        "3mf" => load_3mf(path),
        "obj" => load_obj(path),
        _ => Err(format!("Формат .{ext} пока не поддерживается")),
    }?;
    if tris.is_empty() { Err("В файле нет треугольников".into()) } else { Ok(tris) }
}

/// OBJ: строки `v x y z` и `f a b c [d…]` (многоугольники режем веером, индексы с 1, могут быть отрицательными)
fn load_obj(path: &Path) -> Result<Vec<Tri>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut v: Vec<[f32; 3]> = Vec::new();
    let mut tris = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let c: Vec<f32> = it.take(3).filter_map(|x| x.parse().ok()).collect();
                if c.len() == 3 {
                    v.push([c[0], c[1], c[2]]);
                }
            }
            Some("f") => {
                let idx: Vec<usize> = it
                    .filter_map(|t| t.split('/').next()?.parse::<i64>().ok())
                    .filter_map(|i| if i > 0 { Some(i as usize - 1) } else { v.len().checked_sub((-i) as usize) })
                    .collect();
                for k in 1..idx.len().saturating_sub(1) {
                    let (a, b, c) = (idx[0], idx[k], idx[k + 1]);
                    if a < v.len() && b < v.len() && c < v.len() {
                        tris.push([v[a], v[b], v[c]]);
                    }
                }
            }
            _ => {}
        }
    }
    if tris.is_empty() {
        return Err("В OBJ нет граней".into());
    }
    Ok(tris)
}

fn load_stl(path: &Path) -> Result<Vec<Tri>, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mesh = stl_io::read_stl(&mut f).map_err(|e| format!("Не удалось прочитать STL: {e}"))?;
    let tris: Vec<[[f32; 3]; 3]> = mesh
        .faces
        .iter()
        .map(|face| {
            let v = |i: usize| {
                let p = mesh.vertices[face.vertices[i]];
                [p[0], p[1], p[2]]
            };
            [v(0), v(1), v(2)]
        })
        .collect();
    Ok(tris)
}

/// 3MF — это zip с XML. Тела лежат в <object>, могут собираться из других тел (<component>, в том числе
/// из соседнего файла архива), а на стол их ставит <build>: у каждого своя матрица поворота и сдвига.
fn load_3mf(path: &Path) -> Result<Vec<Tri>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Не zip-архив 3MF: {e}"))?;
    let (mut bodies, mut plate) = (Bodies::new(), Vec::new());
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().map(|n| part_name(&n)).unwrap_or_default();
        if !name.ends_with(".model") {
            continue;
        }
        let mut xml = String::new();
        entry.read_to_string(&mut xml).map_err(|e| e.to_string())?;
        plate.extend(read_3mf_part(&name, &xml, &mut bodies)?);
    }
    Ok(assemble_3mf(&bodies, &plate))
}

/// Матрица 3MF: три оси и сдвиг, точка умножается на неё слева
type Mat = [[f32; 3]; 4];
const SAME: Mat = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]];

/// Тело: своя сетка и части, из которых оно собрано
#[derive(Default)]
struct Body {
    mesh: Vec<Tri>,
    parts: Vec<Place>,
}

/// Тело, поставленное на место: файл в архиве, номер, матрица
struct Place {
    file: String,
    id: String,
    at: Mat,
}

type Bodies = std::collections::BTreeMap<(String, String), Body>;

/// «/3D/Objects/a.model» и «3D/Objects/a.model» — одно и то же
fn part_name(n: &str) -> String {
    n.trim_start_matches('/').to_lowercase()
}

/// Прочитать одну часть 3MF: тела складываем в `bodies`, возвращаем то, что стоит на столе
fn read_3mf_part(file: &str, xml: &str, bodies: &mut Bodies) -> Result<Vec<Place>, String> {
    use quick_xml::events::{BytesStart, Event};
    let text = |e: &BytesStart, name: &str| e.attributes().with_checks(false).flatten().find(|a| a.key.local_name().as_ref() == name).map(|a| a.value.to_string());
    let num = |e: &BytesStart, name: &str| text(e, name).and_then(|v| v.trim().parse::<f32>().ok());
    let place = |e: &BytesStart, mm: f32| {
        let n: Vec<f32> = text(e, "transform").unwrap_or_default().split_whitespace().filter_map(|x| x.parse().ok()).collect();
        let at = if n.len() == 12 { [[n[0], n[1], n[2]], [n[3], n[4], n[5]], [n[6], n[7], n[8]], [n[9] * mm, n[10] * mm, n[11] * mm]] } else { SAME };
        Place { file: text(e, "path").map(|p| part_name(&p)).unwrap_or(file.to_string()), id: text(e, "objectid").unwrap_or_default(), at }
    };
    let mut r = quick_xml::Reader::from_str(xml);
    let (mut verts, mut body, mut id) = (Vec::<[f32; 3]>::new(), Body::default(), String::new());
    let (mut plate, mut mm) = (Vec::new(), 1.0);
    loop {
        match r.read_event().map_err(|e| format!("3MF повреждён: {e}"))? {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "model" => {
                    mm = match text(&e, "unit").as_deref() {
                        Some("micron") => 0.001,
                        Some("centimeter") => 10.0,
                        Some("meter") => 1000.0,
                        Some("inch") => 25.4,
                        Some("foot") => 304.8,
                        _ => 1.0,
                    }
                }
                "object" => {
                    id = text(&e, "id").unwrap_or_default();
                    body = Body::default();
                }
                "mesh" => verts.clear(),
                "vertex" => {
                    if let (Some(x), Some(y), Some(z)) = (num(&e, "x"), num(&e, "y"), num(&e, "z")) {
                        verts.push([x * mm, y * mm, z * mm]);
                    }
                }
                "triangle" => {
                    let v = |n| num(&e, n).and_then(|i| verts.get(i as usize)).copied();
                    if let (Some(a), Some(b), Some(c)) = (v("v1"), v("v2"), v("v3")) {
                        body.mesh.push([a, b, c]);
                    }
                }
                "component" => body.parts.push(place(&e, mm)),
                "item" => plate.push(place(&e, mm)),
                _ => {}
            },
            Event::End(e) if e.local_name().as_ref() == "object" => {
                bodies.insert((file.to_string(), std::mem::take(&mut id)), std::mem::take(&mut body));
            }
            Event::Eof => return Ok(plate),
            _ => {}
        }
    }
}

/// Все тела на своих местах. Ничего не поставлено на стол — показываем тела как есть
fn assemble_3mf(bodies: &Bodies, plate: &[Place]) -> Vec<Tri> {
    let mut out = Vec::new();
    for p in plate {
        put(bodies, p, &SAME, 8, &mut out);
    }
    if plate.is_empty() {
        out = bodies.values().flat_map(|b| b.mesh.iter().copied()).collect();
    }
    out
}

fn put(bodies: &Bodies, p: &Place, outer: &Mat, depth: usize, out: &mut Vec<Tri>) {
    let Some(b) = bodies.get(&(p.file.clone(), p.id.clone())) else { return };
    let axis = |v: [f32; 3], m: &Mat| [0, 1, 2].map(|k| v[0] * m[0][k] + v[1] * m[1][k] + v[2] * m[2][k]);
    let point = |v: [f32; 3], m: &Mat| {
        let a = axis(v, m);
        [0, 1, 2].map(|k| a[k] + m[3][k])
    };
    let m: Mat = [axis(p.at[0], outer), axis(p.at[1], outer), axis(p.at[2], outer), point(p.at[3], outer)];
    // зеркальная матрица выворачивает грани наизнанку — возвращаем порядок вершин
    let [a, b1, c, _] = m;
    let mirror = a[0] * (b1[1] * c[2] - b1[2] * c[1]) - a[1] * (b1[0] * c[2] - b1[2] * c[0]) + a[2] * (b1[0] * c[1] - b1[1] * c[0]) < 0.0;
    out.extend(b.mesh.iter().map(|t| {
        let t = t.map(|v| point(v, &m));
        if mirror { [t[0], t[2], t[1]] } else { t }
    }));
    // глубина и предел — от файла, где тела ссылаются друг на друга по кругу
    if depth > 0 && out.len() < 10_000_000 {
        b.parts.iter().for_each(|c| put(bodies, c, &m, depth - 1, out));
    }
}

// ------------------------------------------------------------------ GPU

struct Gpu {
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    count: i32,
}

/// Модель на видеокарте. Загружается в первом кадре отрисовки.
pub struct GlModel {
    data: Option<MeshData>,
    gpu: Option<Gpu>,
    pub error: Option<String>,
}

impl GlModel {
    pub fn new(data: MeshData) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self { data: Some(data), gpu: None, error: None }))
    }

    unsafe fn upload(&mut self, gl: &glow::Context) -> Result<(), String> {
        let data = self.data.take().ok_or("нет данных")?;
        let sv = egui_glow::ShaderVersion::get(gl);
        if !sv.is_new_shader_interface() {
            return Err("видеодрайвер слишком старый для 3D (нужен OpenGL 3.3)".into());
        }
        let vs = r#"
            in vec3 a_pos;
            in vec3 a_nrm;
            uniform mat4 u_mvp;
            uniform mat3 u_rot;
            out vec3 v_n;
            void main() {
                v_n = u_rot * a_nrm;
                gl_Position = u_mvp * vec4(a_pos, 1.0);
            }
        "#;
        let fs = r#"
            precision mediump float;
            in vec3 v_n;
            uniform vec3 u_col;
            uniform vec3 u_rim;
            out vec4 out_color;
            void main() {
                vec3 n = normalize(v_n);
                if (!gl_FrontFacing) n = -n;
                vec3 L = normalize(vec3(0.45, 0.65, 0.9));
                float d = max(dot(n, L), 0.0);
                float hemi = 0.5 + 0.5 * n.y;
                float fill = max(dot(n, normalize(vec3(-0.7, 0.1, 0.7))), 0.0);
                vec3 c = u_col * (0.16 + 0.52 * d + 0.20 * hemi + 0.18 * fill);
                float spec = pow(max(dot(reflect(-L, n), vec3(0.0, 0.0, 1.0)), 0.0), 40.0);
                c += vec3(0.22) * spec;
                float rim = pow(1.0 - max(n.z, 0.0), 3.0);
                c += u_rim * rim * 0.45;
                out_color = vec4(c, 1.0);
            }
        "#;
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
            let sh = gl.create_shader(kind)?;
            gl.shader_source(sh, &format!("{}\n{}", sv.version_declaration(), src));
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                return Err(format!("шейдер: {}", gl.get_shader_info_log(sh)));
            }
            gl.attach_shader(program, sh);
            shaders.push(sh);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(format!("шейдер: {}", gl.get_program_info_log(program)));
        }
        for sh in shaders {
            gl.detach_shader(program, sh);
            gl.delete_shader(sh);
        }
        let vao = gl.create_vertex_array()?;
        let vbo = gl.create_buffer()?;
        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        let bytes: &[u8] = std::slice::from_raw_parts(data.verts.as_ptr() as *const u8, data.verts.len() * 4);
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
        let pos = gl.get_attrib_location(program, "a_pos").ok_or("нет a_pos")?;
        let nrm = gl.get_attrib_location(program, "a_nrm").ok_or("нет a_nrm")?;
        gl.enable_vertex_attrib_array(pos);
        gl.vertex_attrib_pointer_f32(pos, 3, glow::FLOAT, false, 24, 0);
        gl.enable_vertex_attrib_array(nrm);
        gl.vertex_attrib_pointer_f32(nrm, 3, glow::FLOAT, false, 24, 12);
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        self.gpu = Some(Gpu { program, vao, vbo, count: (data.verts.len() / 6) as i32 });
        Ok(())
    }

    unsafe fn paint(&mut self, gl: &glow::Context, mvp: &[f32; 16], rot: &[f32; 9], col: [f32; 3], rim: [f32; 3]) {
        if self.gpu.is_none() && self.error.is_none() {
            if let Err(e) = self.upload(gl) {
                self.error = Some(e);
            }
        }
        let Some(g) = &self.gpu else { return };
        gl.enable(glow::DEPTH_TEST);
        gl.depth_func(glow::LESS);
        gl.depth_mask(true);
        gl.clear_depth_f32(1.0);
        gl.clear(glow::DEPTH_BUFFER_BIT); // в пределах области просмотра (scissor)
        gl.disable(glow::BLEND);
        gl.disable(glow::CULL_FACE);
        gl.use_program(Some(g.program));
        gl.uniform_matrix_4_f32_slice(gl.get_uniform_location(g.program, "u_mvp").as_ref(), false, mvp);
        gl.uniform_matrix_3_f32_slice(gl.get_uniform_location(g.program, "u_rot").as_ref(), false, rot);
        gl.uniform_3_f32(gl.get_uniform_location(g.program, "u_col").as_ref(), col[0], col[1], col[2]);
        gl.uniform_3_f32(gl.get_uniform_location(g.program, "u_rim").as_ref(), rim[0], rim[1], rim[2]);
        gl.bind_vertex_array(Some(g.vao));
        gl.draw_arrays(glow::TRIANGLES, 0, g.count);
        gl.bind_vertex_array(None);
        gl.disable(glow::DEPTH_TEST);
        gl.enable(glow::BLEND);
    }

    /// Освободить память видеокарты (при закрытии просмотра)
    pub fn destroy(&mut self, gl: &glow::Context) {
        if let Some(g) = self.gpu.take() {
            unsafe {
                gl.delete_program(g.program);
                gl.delete_vertex_array(g.vao);
                gl.delete_buffer(g.vbo);
            }
        }
    }
}

// ------------------------------------------------------------------ математика камеры

fn mat_mul(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    // столбцовый порядок (как в OpenGL)
    let mut r = [0.0; 16];
    for c in 0..4 {
        for row in 0..4 {
            r[c * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[c * 4 + k]).sum();
        }
    }
    r
}

/// Матрицы для камеры: (mvp, поворот для нормалей)
pub fn camera(yaw: f32, pitch: f32, zoom: f32, aspect: f32, radius: f32) -> ([f32; 16], [f32; 9]) {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    // R = Rx(pitch) * Ry(yaw)
    let rot3 = [
        cy, sp * sy, -cp * sy, //
        0.0, cp, sp, //
        sy, -sp * cy, cp * cy,
    ];
    let rot4 = [
        rot3[0], rot3[1], rot3[2], 0.0, //
        rot3[3], rot3[4], rot3[5], 0.0, //
        rot3[6], rot3[7], rot3[8], 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ];
    // расстояние, при котором описанная сфера целиком помещается и по ширине, и по высоте
    let half_fov_y = 35f32.to_radians() / 2.0;
    let half_fov_min = (half_fov_y.tan() * aspect.min(1.0)).atan();
    let dist = radius * 1.08 / half_fov_min.sin() / zoom.max(0.05);
    let view = [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, -dist, 1.0,
    ];
    let f = 1.0 / (35f32.to_radians() / 2.0).tan();
    let (near, far) = ((dist - radius * 2.0).max(0.02), dist + radius * 4.0);
    let proj = [
        f / aspect.max(0.01), 0.0, 0.0, 0.0, //
        0.0, f, 0.0, 0.0, //
        0.0, 0.0, (far + near) / (near - far), -1.0, //
        0.0, 0.0, 2.0 * far * near / (near - far), 0.0,
    ];
    (mat_mul(&proj, &mat_mul(&view, &rot4)), rot3)
}

/// Добавить отрисовку модели в область `rect`
pub fn paint(ui: &egui::Ui, rect: egui::Rect, model: Arc<Mutex<GlModel>>, view: [f32; 4], col: egui::Color32, rim: egui::Color32) {
    let [yaw, pitch, zoom, radius] = view;
    let (mvp, rot) = camera(yaw, pitch, zoom, rect.width() / rect.height().max(1.0), radius);
    let c = |c: egui::Color32| [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0];
    let (col, rim) = (c(col), c(rim));
    let cb = egui_glow::CallbackFn::new(move |_info, painter| {
        if let Ok(mut m) = model.lock() {
            unsafe { m.paint(painter.gl(), &mvp, &rot, col, rim) };
        }
    });
    ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_3mf_xml_with_namespaces() {
        let xml = r#"<model><resources><object id="1"><mesh><vertices>
            <vertex x="0" y="0" z="0"/><vertex x="10" y="0" z="0"/>
            <vertex x="0" y="20" z="0"/><vertex x="0" y="0" z="5"/>
            </vertices><triangles><triangle v1="0" v2="1" v3="2"/><triangle v1="0" v2="1" v3="3"/>
            <triangle v1="0" v2="1" v3="99"/></triangles></mesh></object>
            <m:object><m:mesh><m:vertex x="1" y="1" z="1"/><m:vertex x="2" y="1" z="1"/><m:vertex x="1" y="2" z="1"/>
            <m:triangle v1="0" v2="1" v3="2"/></m:mesh></m:object></resources></model>"#;
        let mut bodies = Bodies::new();
        let plate = read_3mf_part("a", xml, &mut bodies).unwrap();
        let tris = assemble_3mf(&bodies, &plate);
        assert_eq!(tris.len(), 3, "битый индекс 99 пропускается, вторая сетка со своими индексами");
        let m = build(&tris).unwrap();
        assert_eq!(m.triangles, 3);
        assert_eq!(m.size, [10.0, 20.0, 5.0]);
        // отцентровано и уложено в куб [-1, 1]
        assert!(m.verts.chunks(6).all(|v| v[0].abs() <= 1.0001 && v[1].abs() <= 1.0001 && v[2].abs() <= 1.0001));
    }

    #[test]
    fn puts_3mf_parts_where_they_belong() {
        let mut bodies = Bodies::new();
        let part = r#"<model unit="millimeter"><resources><object id="1"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/>
            <vertex x="0" y="2" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object></resources></model>"#;
        // сборка: деталь из соседнего файла, повёрнутая на 90° вокруг Z, и её зеркало; на столе всё сдвинуто на 100
        let root = r#"<model><resources><object id="7"><components>
            <component p:path="/3D/Objects/Part.model" objectid="1" transform="0 1 0 -1 0 0 0 0 1 10 0 0"/>
            <component p:path="/3D/Objects/Part.model" objectid="1" transform="-1 0 0 0 1 0 0 0 1 0 0 0"/>
            </components></object></resources><build><item objectid="7" transform="1 0 0 0 1 0 0 0 1 100 0 5"/></build></model>"#;
        let mut plate = read_3mf_part("3d/3dmodel.model", root, &mut bodies).unwrap();
        plate.extend(read_3mf_part(&part_name("3D/Objects/part.model"), part, &mut bodies).unwrap());
        assert_eq!(assemble_3mf(&bodies, &plate), vec![[[110.0, 0.0, 5.0], [110.0, 1.0, 5.0], [108.0, 0.0, 5.0]], [[100.0, 0.0, 5.0], [100.0, 2.0, 5.0], [99.0, 0.0, 5.0]]]);
        // дюймы — в миллиметры
        let mut bodies = Bodies::new();
        read_3mf_part("a", &part.replace("millimeter", "inch"), &mut bodies).unwrap();
        assert_eq!(assemble_3mf(&bodies, &[])[0][2], [0.0, 50.8, 0.0]);
    }

    #[test]
    fn reads_binary_stl() {
        let mut buf = vec![0u8; 80];
        buf.extend_from_slice(&1u32.to_le_bytes());
        for f in [0.0f32, 0.0, 1.0, 0.0, 0.0, 0.0, 30.0, 0.0, 0.0, 0.0, 15.0, 0.0] {
            buf.extend_from_slice(&f.to_le_bytes());
        }
        buf.extend_from_slice(&[0, 0]);
        let p = std::env::temp_dir().join(format!("verstak_{}.stl", std::process::id()));
        std::fs::write(&p, &buf).unwrap();
        let m = load(&p).unwrap();
        std::fs::remove_file(&p).ok();
        assert_eq!(m.triangles, 1);
        assert_eq!(m.size, [30.0, 15.0, 0.0]);
    }

    #[test]
    fn camera_fits_sphere_in_narrow_view() {
        // точка на краю сферы по горизонтали должна остаться в кадре даже в узкой панели
        let (aspect, r) = (0.6, 1.4);
        let (mvp, _) = camera(0.0, 0.0, 1.0, aspect, r);
        let p = [r, 0.0, 0.0, 1.0];
        let clip: Vec<f32> = (0..4).map(|row| (0..4).map(|k| mvp[k * 4 + row] * p[k]).sum()).collect();
        let ndc_x = clip[0] / clip[3];
        assert!(ndc_x.abs() < 1.0, "x={ndc_x}");
    }

    #[test]
    fn camera_keeps_center_in_view() {
        let (mvp, _) = camera(0.6, 0.3, 1.0, 1.5, 1.4);
        // центр модели (0,0,0) должен проецироваться в центр экрана
        let w = mvp[15];
        assert!(w > 0.0);
        assert!((mvp[12] / w).abs() < 1e-5 && (mvp[13] / w).abs() < 1e-5);
    }
}
