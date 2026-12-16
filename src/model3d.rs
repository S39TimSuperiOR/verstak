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
    match ext.as_str() {
        "stl" => load_stl(path),
        "3mf" => load_3mf(path),
        "obj" => load_obj(path),
        _ => Err(format!("Формат .{ext} пока не поддерживается")),
    }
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

/// 3MF — это zip с XML: <vertex x y z/> и <triangle v1 v2 v3/> внутри каждого <mesh>.
fn load_3mf(path: &Path) -> Result<Vec<Tri>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Не zip-архив 3MF: {e}"))?;
    let mut tris = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().map(|n| n.to_ascii_lowercase()).unwrap_or_default();
        if !name.ends_with(".model") {
            continue;
        }
        let mut xml = String::new();
        entry.read_to_string(&mut xml).map_err(|e| e.to_string())?;
        parse_3mf_model(&xml, &mut tris);
    }
    Ok(tris)
}

fn attr(tag: &str, name: &str) -> Option<f32> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    let end = tag[start..].find('"')? + start;
    tag[start..end].trim().parse().ok()
}

pub fn parse_3mf_model(xml: &str, tris: &mut Vec<[[f32; 3]; 3]>) {
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut rest = xml;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[..gt];
        rest = &rest[gt + 1..];
        // имена тегов могут быть с префиксом пространства имён (m:vertex)
        let name = tag.split_whitespace().next().unwrap_or("");
        let local = name.rsplit(':').next().unwrap_or(name);
        let tag_sp = format!(" {}", tag.replace(['\n', '\t', '\r'], " "));
        match local {
            "mesh" => verts.clear(),
            "vertex" => {
                if let (Some(x), Some(y), Some(z)) = (attr(&tag_sp, "x"), attr(&tag_sp, "y"), attr(&tag_sp, "z")) {
                    verts.push([x, y, z]);
                }
            }
            "triangle" => {
                let idx = |n| attr(&tag_sp, n).map(|v| v as usize);
                if let (Some(a), Some(b), Some(c)) = (idx("v1"), idx("v2"), idx("v3")) {
                    if a < verts.len() && b < verts.len() && c < verts.len() {
                        tris.push([verts[a], verts[b], verts[c]]);
                    }
                }
            }
            _ => {}
        }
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
        let mut tris = Vec::new();
        parse_3mf_model(xml, &mut tris);
        assert_eq!(tris.len(), 3, "битый индекс 99 пропускается, вторая сетка со своими индексами");
        let m = build(&tris).unwrap();
        assert_eq!(m.triangles, 3);
        assert_eq!(m.size, [10.0, 20.0, 5.0]);
        // отцентровано и уложено в куб [-1, 1]
        assert!(m.verts.chunks(6).all(|v| v[0].abs() <= 1.0001 && v[1].abs() <= 1.0001 && v[2].abs() <= 1.0001));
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
