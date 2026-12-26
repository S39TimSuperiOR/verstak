//! Конвертер файлов. Результат всегда рядом с исходником и никогда не перезаписывает существующие файлы.

use crate::model3d::{self, Tri};
use crate::shelf::free_path;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Что можно сделать с файлом
#[derive(Debug, Clone, PartialEq)]
pub enum Conv {
    /// KiCad: Gerber+сверловка ZIP, BOM и CPL для JLCPCB/PCBWay
    Production,
    PdfToPng,
    /// Несколько картинок → один PDF (с полки)
    ImagesToPdf,
    ImageTo(&'static str),
    /// Уменьшить до 1920 px и сжать в JPG — для Telegram/сайта
    ImageCompress,
    Ico,
    StlTo3mf,
    ToStl,
    BinToHex(u32),
    HexToBin,
    /// Каждый лист Excel → свой CSV (UTF-8, открывается в Excel и принимается JLCPCB)
    TableToCsv,
    /// CSV/.xls/.ods → .xlsx (значения; первая строка жирная и закреплена)
    TableToXlsx,
}

impl Conv {
    pub fn label(&self) -> String {
        match self {
            Conv::Production => "Для завода: Gerber ZIP + BOM + CPL".into(),
            Conv::PdfToPng => "PDF → PNG (каждая страница)".into(),
            Conv::ImagesToPdf => "Фото → один PDF".into(),
            Conv::ImageTo(e) => format!("→ {}", e.to_uppercase()),
            Conv::ImageCompress => "Сжать для Telegram (1920 px, JPG)".into(),
            Conv::Ico => "→ ICO (иконка 256/64/32/16)".into(),
            Conv::StlTo3mf => "STL → 3MF".into(),
            Conv::ToStl => "→ STL (бинарный)".into(),
            Conv::BinToHex(0) => "BIN → HEX (адрес 0x0)".into(),
            Conv::BinToHex(a) => format!("BIN → HEX (адрес 0x{a:08X})"),
            Conv::HexToBin => "HEX → BIN".into(),
            Conv::TableToCsv => "Excel → CSV (каждый лист)".into(),
            Conv::TableToXlsx => "→ Excel (.xlsx)".into(),
        }
    }
}

fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Доступные преобразования для одного файла
pub fn options_for(p: &Path) -> Vec<Conv> {
    match ext(p).as_str() {
        "kicad_pcb" => vec![Conv::Production],
        "pdf" => vec![Conv::PdfToPng],
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "tif" | "tiff" => {
            let mut v = vec![Conv::ImageCompress, Conv::ImagesToPdf];
            for e in ["png", "jpg", "webp"] {
                if ext(p) != e && !(e == "jpg" && ext(p) == "jpeg") {
                    v.push(Conv::ImageTo(e));
                }
            }
            v.push(Conv::Ico);
            v
        }
        "stl" => vec![Conv::StlTo3mf, Conv::ToStl],
        "3mf" | "obj" => vec![Conv::ToStl],
        "svg" => vec![Conv::ImageTo("png"), Conv::ImageTo("jpg"), Conv::Ico, Conv::ImagesToPdf],
        "xlsx" | "xlsm" => vec![Conv::TableToCsv],
        "xls" | "xlsb" | "ods" => vec![Conv::TableToXlsx, Conv::TableToCsv],
        "csv" => vec![Conv::TableToXlsx],
        "bin" => vec![Conv::BinToHex(0), Conv::BinToHex(0x0800_0000)],
        "hex" | "ihex" => vec![Conv::HexToBin],
        _ => Vec::new(),
    }
}

fn sibling(src: &Path, new_ext: &str, suffix: &str) -> PathBuf {
    let dir = src.parent().unwrap_or(Path::new("."));
    let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    free_path(dir, &format!("{stem}{suffix}.{new_ext}"))
}

/// Выполнить преобразование (PDF → PNG делает поток PDFium, см. preview.rs).
/// `files` — один файл или несколько (для «Фото → один PDF»). Возвращает созданные файлы.
pub fn run(conv: &Conv, files: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let first = files.first().ok_or("нет файлов")?;
    match conv {
        Conv::Production => production(first),
        Conv::PdfToPng => Err("PDF → PNG выполняет поток PDF".into()),
        Conv::ImagesToPdf => images_to_pdf(files).map(|p| vec![p]),
        Conv::ImageTo(e) => files.iter().map(|f| image_to(f, e)).collect(),
        Conv::ImageCompress => files.iter().map(|f| image_compress(f)).collect(),
        Conv::Ico => files.iter().map(|f| image_ico(f)).collect(),
        Conv::StlTo3mf => files.iter().map(|f| write_3mf(&model3d::load_triangles(f)?, &sibling(f, "3mf", ""))).collect(),
        Conv::ToStl => files
            .iter()
            .map(|f| {
                let suffix = if ext(f) == "stl" { "_bin" } else { "" };
                write_stl(&model3d::load_triangles(f)?, &sibling(f, "stl", suffix), "")
            })
            .collect(),
        Conv::BinToHex(addr) => files.iter().map(|f| bin_to_hex(f, *addr)).collect(),
        Conv::HexToBin => files.iter().map(|f| hex_to_bin(f)).collect(),
        Conv::TableToXlsx => files
            .iter()
            .map(|f| {
                let dst = sibling(f, "xlsx", "");
                std::fs::write(&dst, crate::xlsx::create_cells(&crate::office::load_typed(f)?)?).map_err(|e| e.to_string())?;
                Ok(dst)
            })
            .collect(),
        Conv::TableToCsv => {
            let mut out = Vec::new();
            for f in files {
                out.extend(table_to_csv(f)?);
            }
            Ok(out)
        }
    }
}

// ------------------------------------------------------------------ картинки

fn open_image(p: &Path) -> Result<image::DynamicImage, String> {
    if ext(p) == "svg" {
        return crate::office::render_svg(p, 2048).map(image::DynamicImage::ImageRgba8);
    }
    image::open(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// Прозрачное — на белый лист: в JPEG и PDF прозрачности нет, без этого фон логотипа становился чёрным
fn on_white(img: &image::DynamicImage) -> image::DynamicImage {
    if !img.color().has_alpha() {
        return image::DynamicImage::ImageRgb8(img.to_rgb8());
    }
    let rgba = img.to_rgba8();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        image::Rgb([r, g, b].map(|c| ((c as u32 * a as u32 + 255 * (255 - a as u32) + 127) / 255) as u8))
    }))
}

fn image_to(p: &Path, e: &str) -> Result<PathBuf, String> {
    let img = open_image(p)?;
    let out = sibling(p, e, "");
    let img = if e == "jpg" { on_white(&img) } else { img };
    img.save(&out).map_err(|err| format!("{}: {err}", out.display()))?;
    Ok(out)
}

fn save_jpeg(img: &image::DynamicImage, out: &Path, quality: u8) -> Result<(), String> {
    let f = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(f), quality);
    enc.encode_image(&on_white(img)).map_err(|e| e.to_string())
}

fn image_compress(p: &Path) -> Result<PathBuf, String> {
    let img = open_image(p)?;
    let img = if img.width().max(img.height()) > 1920 { img.resize(1920, 1920, image::imageops::FilterType::Lanczos3) } else { img };
    let out = sibling(p, "jpg", "_small");
    save_jpeg(&img, &out, 85)?;
    Ok(out)
}

fn image_ico(p: &Path) -> Result<PathBuf, String> {
    let img = open_image(p)?;
    // квадрат по центру, чтобы иконка не сплющилась
    let side = img.width().min(img.height());
    let sq = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    let out = sibling(p, "ico", "");
    let frames: Vec<image::codecs::ico::IcoFrame> = [256u32, 64, 32, 16]
        .iter()
        .filter_map(|&s| {
            let r = sq.resize_exact(s, s, image::imageops::FilterType::Lanczos3).to_rgba8();
            image::codecs::ico::IcoFrame::as_png(r.as_raw(), s, s, image::ExtendedColorType::Rgba8).ok()
        })
        .collect();
    let f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
    image::codecs::ico::IcoEncoder::new(f).encode_images(&frames).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Картинки → PDF: каждая на своей странице, JPEG внутри (DCTDecode), размер страницы = размер фото при 150 dpi
pub fn images_to_pdf(files: &[PathBuf]) -> Result<PathBuf, String> {
    let imgs: Vec<&PathBuf> = files.iter().filter(|f| matches!(ext(f).as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp" | "tif" | "tiff" | "svg")).collect();
    if imgs.is_empty() {
        return Err("Среди файлов нет картинок".into());
    }
    let mut objs: Vec<Vec<u8>> = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(), Vec::new()];
    let mut kids = Vec::new();
    for p in &imgs {
        let img = open_image(p)?;
        let img = if img.width().max(img.height()) > 3000 { img.resize(3000, 3000, image::imageops::FilterType::Lanczos3) } else { img };
        let rgb = on_white(&img);
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 88).encode_image(&rgb).map_err(|e| e.to_string())?;
        let (w, h) = (rgb.width(), rgb.height());
        let (pw, ph) = (w as f32 * 72.0 / 150.0, h as f32 * 72.0 / 150.0);
        let img_id = objs.len() + 1;
        let mut xo = format!(
            "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            jpg.len()
        )
        .into_bytes();
        xo.extend_from_slice(&jpg);
        xo.extend_from_slice(b"\nendstream");
        objs.push(xo);
        let content = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /Im0 Do Q");
        objs.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes());
        let content_id = objs.len();
        objs.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Contents {content_id} 0 R /Resources << /XObject << /Im0 {img_id} 0 R >> >> >>"
            )
            .into_bytes(),
        );
        kids.push(format!("{} 0 R", objs.len()));
    }
    objs[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len()).into_bytes();
    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    let dst = sibling(imgs[0], "pdf", &if imgs.len() > 1 { format!("_{}_фото", imgs.len()) } else { String::new() });
    std::fs::write(&dst, out).map_err(|e| e.to_string())?;
    Ok(dst)
}

// ------------------------------------------------------------------ таблицы

fn table_to_csv(p: &Path) -> Result<Vec<PathBuf>, String> {
    let sheets = crate::office::load_typed(p)?;
    let many = sheets.len() > 1;
    let q = |s: &str| {
        if s.contains([',', '"', '\n', ';']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    let mut out = Vec::new();
    for (name, rows) in sheets {
        if rows.iter().all(|r| r.iter().all(|c| c.is_empty())) {
            continue;
        }
        let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == ' ' { c } else { '_' }).collect();
        let dst = sibling(p, "csv", &if many { format!("_{}", safe.trim()) } else { String::new() });
        // BOM в начале — чтобы Excel открыл кириллицу правильно
        let mut text = String::from("\u{FEFF}");
        for r in &rows {
            let last = r.iter().rposition(|c| !c.is_empty()).map_or(0, |i| i + 1);
            text += &r[..last].iter().map(|c| q(&c.text())).collect::<Vec<_>>().join(",");
            text.push('\n');
        }
        std::fs::write(&dst, text).map_err(|e| e.to_string())?;
        out.push(dst);
    }
    if out.is_empty() {
        return Err("Все листы пустые".into());
    }
    Ok(out)
}

// ------------------------------------------------------------------ 3D

/// `note` — пометка в заголовке файла, программы её не показывают
pub fn write_stl(tris: &[Tri], out: &Path, note: &str) -> Result<PathBuf, String> {
    let mut f = std::io::BufWriter::new(std::fs::File::create(out).map_err(|e| e.to_string())?);
    let mut header = [0u8; 80];
    for (h, b) in header.iter_mut().zip(b"Verstak binary STL ".iter().chain(note.as_bytes())) {
        *h = *b;
    }
    f.write_all(&header).map_err(|e| e.to_string())?;
    f.write_all(&(tris.len() as u32).to_le_bytes()).map_err(|e| e.to_string())?;
    for t in tris {
        let n = {
            let (a, b, c) = (t[0], t[1], t[2]);
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
            [n[0] / l, n[1] / l, n[2] / l]
        };
        for x in n.iter().chain(t.iter().flatten()) {
            f.write_all(&x.to_le_bytes()).map_err(|e| e.to_string())?;
        }
        f.write_all(&[0, 0]).map_err(|e| e.to_string())?;
    }
    f.flush().map_err(|e| e.to_string())?;
    Ok(out.to_path_buf())
}

pub fn write_3mf(tris: &[Tri], out: &Path) -> Result<PathBuf, String> {
    // общие вершины склеиваем, чтобы файл был компактнее
    let mut index: std::collections::HashMap<[u32; 3], usize> = std::collections::HashMap::new();
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut faces = Vec::with_capacity(tris.len());
    for t in tris {
        let mut f = [0usize; 3];
        for (k, v) in t.iter().enumerate() {
            let key = [v[0].to_bits(), v[1].to_bits(), v[2].to_bits()];
            f[k] = *index.entry(key).or_insert_with(|| {
                verts.push(*v);
                verts.len() - 1
            });
        }
        faces.push(f);
    }
    let mut model = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n<resources><object id=\"1\" type=\"model\"><mesh><vertices>\n",
    );
    for v in &verts {
        model += &format!("<vertex x=\"{}\" y=\"{}\" z=\"{}\"/>\n", v[0], v[1], v[2]);
    }
    model += "</vertices><triangles>\n";
    for f in &faces {
        model += &format!("<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n", f[0], f[1], f[2]);
    }
    model += "</triangles></mesh></object></resources><build><item objectid=\"1\"/></build></model>\n";
    let file = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut z = zip::ZipWriter::new(file);
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let parts = [
        ("[Content_Types].xml", "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/></Types>".to_string()),
        ("_rels/.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/></Relationships>".to_string()),
        ("3D/3dmodel.model", model),
    ];
    for (name, body) in parts {
        z.start_file(name, opt).map_err(|e| e.to_string())?;
        z.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    }
    z.finish().map_err(|e| e.to_string())?;
    Ok(out.to_path_buf())
}

// ------------------------------------------------------------------ прошивки (Intel HEX)

pub fn bin_to_hex_text(data: &[u8], base: u32) -> String {
    let rec = |len: usize, addr: u16, typ: u8, bytes: &[u8]| {
        let mut sum = len as u32 + (addr >> 8) as u32 + (addr & 0xFF) as u32 + typ as u32;
        let mut s = format!(":{len:02X}{addr:04X}{typ:02X}");
        for b in bytes {
            s += &format!("{b:02X}");
            sum += *b as u32;
        }
        s += &format!("{:02X}\n", (0x100 - (sum & 0xFF)) & 0xFF);
        s
    };
    let mut out = String::new();
    let mut upper: Option<u16> = None;
    for (i, chunk) in data.chunks(16).enumerate() {
        let addr = base.wrapping_add((i * 16) as u32);
        let hi = (addr >> 16) as u16;
        if upper != Some(hi) {
            out += &rec(2, 0, 0x04, &hi.to_be_bytes());
            upper = Some(hi);
        }
        out += &rec(chunk.len(), (addr & 0xFFFF) as u16, 0x00, chunk);
    }
    out += ":00000001FF\n";
    out
}

/// Разбор Intel HEX → (начальный адрес, байты; пропуски заполнены 0xFF)
pub fn hex_to_bin_data(text: &str) -> Result<(u32, Vec<u8>), String> {
    let mut chunks: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut upper: u32 = 0;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let raw = line.strip_prefix(':').ok_or(format!("строка {}: нет «:»", n + 1))?;
        let bytes: Vec<u8> = (0..raw.len() / 2)
            .map(|i| u8::from_str_radix(&raw[i * 2..i * 2 + 2], 16))
            .collect::<Result<_, _>>()
            .map_err(|_| format!("строка {}: не шестнадцатеричное число", n + 1))?;
        if bytes.len() < 5 {
            return Err(format!("строка {}: слишком короткая", n + 1));
        }
        if bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0 {
            return Err(format!("строка {}: неверная контрольная сумма", n + 1));
        }
        let len = bytes[0] as usize;
        let addr = u16::from_be_bytes([bytes[1], bytes[2]]) as u32;
        let data = &bytes[4..4 + len.min(bytes.len() - 5)];
        match bytes[3] {
            0x00 => chunks.push((upper + addr, data.to_vec())),
            0x01 => break,
            0x02 => upper = (u16::from_be_bytes([data[0], data[1]]) as u32) << 4,
            0x04 => upper = (u16::from_be_bytes([data[0], data[1]]) as u32) << 16,
            _ => {}
        }
    }
    let start = chunks.iter().map(|c| c.0).min().ok_or("в HEX нет данных")?;
    let end = chunks.iter().map(|c| c.0 + c.1.len() as u32).max().unwrap_or(start);
    if end - start > 64 * 1024 * 1024 {
        return Err("слишком большой разрыв адресов (больше 64 МБ)".into());
    }
    let mut bin = vec![0xFFu8; (end - start) as usize];
    for (a, d) in chunks {
        let o = (a - start) as usize;
        bin[o..o + d.len()].copy_from_slice(&d);
    }
    Ok((start, bin))
}

fn bin_to_hex(p: &Path, base: u32) -> Result<PathBuf, String> {
    let data = std::fs::read(p).map_err(|e| e.to_string())?;
    let out = sibling(p, "hex", &if base == 0 { String::new() } else { format!("_0x{base:08X}") });
    std::fs::write(&out, bin_to_hex_text(&data, base)).map_err(|e| e.to_string())?;
    Ok(out)
}

fn hex_to_bin(p: &Path) -> Result<PathBuf, String> {
    let text = std::fs::read_to_string(p).map_err(|e| e.to_string())?;
    let (start, bin) = hex_to_bin_data(&text)?;
    let out = sibling(p, "bin", &format!("_0x{start:08X}"));
    std::fs::write(&out, bin).map_err(|e| e.to_string())?;
    Ok(out)
}

// ------------------------------------------------------------------ KiCad → производство

/// kicad-cli: в PATH или в стандартной папке установки KiCad
pub fn find_kicad_cli() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "kicad-cli.exe" } else { "kicad-cli" };
    if let Some(paths) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&paths) {
            let p = d.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    // Program Files\KiCad\9.0 или другая папка из списка «Приложения»; новая версия — первой, старше 8 не подходят
    let pf = PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_else(|| "C:\\Program Files".into())).join("KiCad");
    let usual = std::fs::read_dir(pf).into_iter().flatten().flatten().map(|e| e.path());
    let listed = crate::actions::installed().into_iter().filter(|(name, _)| name.starts_with("KiCad")).map(|(_, d)| d);
    newest_kicad(usual.chain(listed).collect()).into_iter().map(|d| d.join("bin").join(exe)).find(|p| p.is_file())
}

/// Папки KiCad от новой версии к старой; без номера в имени — в конце
fn newest_kicad(mut dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    let version = |d: &Path| d.file_name().and_then(|n| n.to_str()?.parse::<f32>().ok());
    dirs.retain(|d| version(d).is_none_or(|v| v >= 8.0));
    dirs.sort_by(|a, b| version(b).partial_cmp(&version(a)).unwrap_or(std::cmp::Ordering::Equal));
    dirs
}

fn kicad(cli: &Path, args: &[&str]) -> Result<(), String> {
    let mut cmd = std::process::Command::new(cli);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| format!("kicad-cli: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(format!("kicad-cli {}: {}", args.get(1).unwrap_or(&""), if msg.is_empty() { String::from_utf8_lossy(&out.stdout).trim().to_string() } else { msg }))
    }
}

/// CPL (pick & place) в формате JLCPCB из CSV kicad-cli (Ref,Val,Package,PosX,PosY,Rot,Side)
pub fn pos_to_cpl(kicad_csv: &str) -> String {
    let mut out = String::from("Designator,Mid X,Mid Y,Layer,Rotation\n");
    for line in kicad_csv.lines().skip(1) {
        let f = crate::office::csv_fields(line, ',');
        if f.len() < 7 {
            continue;
        }
        let layer = if f[6].to_lowercase().starts_with('b') { "Bottom" } else { "Top" };
        out += &format!("{},{}mm,{}mm,{},{}\n", f[0], f[3], f[4], layer, f[5]);
    }
    out
}

fn production(pcb: &Path) -> Result<Vec<PathBuf>, String> {
    let cli = find_kicad_cli().ok_or("Не найден kicad-cli — он ставится вместе с KiCad, нужна версия 8 или новее")?;
    let name = pcb.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "board".into());
    // папка выпуска: releases/ проекта, если есть, иначе рядом с платой
    let base = pcb
        .ancestors()
        .skip(1)
        .take(3)
        .map(|a| a.join("releases"))
        .find(|r| r.is_dir())
        .unwrap_or_else(|| pcb.parent().unwrap_or(Path::new(".")).to_path_buf());
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let out_dir = free_path(&base, &format!("{name}_{date}"));
    let gerb_dir = out_dir.join("gerber");
    std::fs::create_dir_all(&gerb_dir).map_err(|e| e.to_string())?;
    let pcb_s = pcb.to_string_lossy().to_string();
    let g = format!("{}{}", gerb_dir.to_string_lossy(), std::path::MAIN_SEPARATOR);

    let mut layers = crate::pcb::copper_layers(pcb);
    layers.extend(["F.Paste", "B.Paste", "F.SilkS", "B.SilkS", "F.Mask", "B.Mask", "Edge.Cuts"].map(String::from));
    kicad(&cli, &["pcb", "export", "gerbers", "--output", &g, "--layers", &layers.join(","), &pcb_s])?;
    kicad(&cli, &["pcb", "export", "drill", "--output", &g, "--format", "excellon", "--excellon-units", "mm", &pcb_s])?;

    // ZIP для завода
    let zip_path = out_dir.join(format!("{name}_gerber.zip"));
    {
        let file = std::fs::File::create(&zip_path).map_err(|e| e.to_string())?;
        let mut z = zip::ZipWriter::new(file);
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut n = 0;
        for e in std::fs::read_dir(&gerb_dir).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            if p.is_file() {
                z.start_file(e.file_name().to_string_lossy(), opt).map_err(|e| e.to_string())?;
                z.write_all(&std::fs::read(&p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                n += 1;
            }
        }
        z.finish().map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("kicad-cli не создал ни одного Gerber-файла".into());
        }
    }
    let mut made = vec![zip_path];

    // BOM из нашей модели платы (номинал + корпус + LCSC)
    let board = crate::pcb::load(pcb)?;
    let bom_path = out_dir.join(format!("{name}_BOM.csv"));
    std::fs::write(&bom_path, crate::pcb::bom_csv(&crate::pcb::bom(&board))).map_err(|e| e.to_string())?;
    made.push(bom_path);

    // CPL из kicad-cli (координаты считает сам KiCad — так точнее)
    let pos_raw = out_dir.join("pos_kicad.csv");
    let pos_s = pos_raw.to_string_lossy().to_string();
    match kicad(&cli, &["pcb", "export", "pos", "--output", &pos_s, "--format", "csv", "--units", "mm", "--side", "both", &pcb_s]) {
        Ok(()) => {
            let csv = std::fs::read_to_string(&pos_raw).unwrap_or_default();
            let cpl = out_dir.join(format!("{name}_CPL.csv"));
            std::fs::write(&cpl, pos_to_cpl(&csv)).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&pos_raw); // свой промежуточный файл
            made.push(cpl);
        }
        Err(e) => return Err(format!("Gerber и BOM готовы в {}, но CPL не получился: {e}", out_dir.display())),
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_kicad_first() {
        let dirs = [r"D:\Soft\KiCad", r"C:\KiCad\8.0", r"C:\KiCad\7.0", r"C:\KiCad\10.0", r"D:\KiCad\9.0"].map(PathBuf::from).to_vec();
        let names: Vec<String> = newest_kicad(dirs).iter().map(|d| d.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names, ["10.0", "9.0", "8.0", "KiCad"], "старше 8 — не подходит");
    }

    #[test]
    fn transparent_becomes_white_not_black() {
        let mut img = image::RgbaImage::new(3, 1); // (0,0,0,0) — прозрачный
        img.put_pixel(1, 0, image::Rgba([200, 0, 0, 255]));
        img.put_pixel(2, 0, image::Rgba([0, 0, 0, 128]));
        let rgb = on_white(&image::DynamicImage::ImageRgba8(img)).to_rgb8();
        assert_eq!([rgb.get_pixel(0, 0).0, rgb.get_pixel(1, 0).0, rgb.get_pixel(2, 0).0], [[255; 3], [200, 0, 0], [127; 3]]);
    }

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("verstak_conv_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn hex_roundtrip_with_high_address() {
        let data: Vec<u8> = (0..300u32).map(|i| (i * 7) as u8).collect();
        let hex = bin_to_hex_text(&data, 0x0800_FFF0);
        // переход через границу 64 КБ требует второй записи 04
        assert_eq!(hex.matches(":02000004").count(), 2, "{hex}");
        assert!(hex.ends_with(":00000001FF\n"));
        let (start, back) = hex_to_bin_data(&hex).unwrap();
        assert_eq!(start, 0x0800_FFF0);
        assert_eq!(back, data);
        // испорченная контрольная сумма
        let bad = hex.replacen(":10", ":11", 1);
        assert!(hex_to_bin_data(&bad).is_err());
    }

    #[test]
    fn known_hex_line() {
        // классический пример из описания формата Intel HEX
        let (start, bin) = hex_to_bin_data(":0B0010006164647265737320676170A7\n:00000001FF\n").unwrap();
        assert_eq!(start, 0x10);
        assert_eq!(bin, b"address gap");
    }

    #[test]
    fn stl_3mf_obj_roundtrip() {
        let d = tmp("3d");
        let tris: Vec<Tri> = vec![[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]], [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 0.0, 5.0]]];
        let stl = write_stl(&tris, &d.join("a.stl"), "").unwrap();
        let back = model3d::load_triangles(&stl).unwrap();
        assert_eq!(back, tris);
        let m3 = write_3mf(&tris, &d.join("a.3mf")).unwrap();
        assert_eq!(model3d::load_triangles(&m3).unwrap(), tris);
        // OBJ с квадратом (режется на 2 треугольника) и отрицательными индексами
        std::fs::write(d.join("q.obj"), "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\nf -4 -3 -2\n").unwrap();
        assert_eq!(model3d::load_triangles(&d.join("q.obj")).unwrap().len(), 3);
        // конвертация через run() не перезаписывает: второй раз — новое имя
        let o1 = run(&Conv::StlTo3mf, std::slice::from_ref(&stl)).unwrap();
        let o2 = run(&Conv::StlTo3mf, std::slice::from_ref(&stl)).unwrap();
        assert_ne!(o1[0], o2[0]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn images_pdf_ico_and_compress() {
        let d = tmp("img");
        let a = d.join("photo.png");
        image::RgbImage::from_fn(2400, 1200, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 90])).save(&a).unwrap();
        let b = d.join("scan.jpg");
        image::RgbImage::from_fn(300, 400, |_, _| image::Rgb([200, 200, 200])).save(&b).unwrap();
        let small = run(&Conv::ImageCompress, std::slice::from_ref(&a)).unwrap();
        let im = image::open(&small[0]).unwrap();
        assert_eq!(im.width().max(im.height()), 1920);
        let ico = run(&Conv::Ico, std::slice::from_ref(&a)).unwrap();
        assert!(std::fs::metadata(&ico[0]).unwrap().len() > 100);
        let pdf = run(&Conv::ImagesToPdf, &[a.clone(), b.clone()]).unwrap();
        let bytes = std::fs::read(&pdf[0]).unwrap();
        assert!(bytes.starts_with(b"%PDF-1.4"));
        assert_eq!(String::from_utf8_lossy(&bytes).matches("/Type /Page ").count(), 2);
        let webp = run(&Conv::ImageTo("webp"), std::slice::from_ref(&b)).unwrap();
        assert!(webp[0].extension().unwrap() == "webp");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn cpl_from_kicad_pos() {
        let csv = "Ref,Val,Package,PosX,PosY,Rot,Side\n\"C1\",\"100nF\",\"C_0603\",10.5,-20.25,90.0,top\n\"U2\",\"ESP32, \"\"N8\"\"\",\"QFN\",5,5,180,bottom\n";
        let cpl = pos_to_cpl(csv);
        assert_eq!(cpl.lines().nth(1).unwrap(), "C1,10.5mm,-20.25mm,Top,90.0");
        assert_eq!(cpl.lines().nth(2).unwrap(), "U2,5mm,5mm,Bottom,180");
    }

    #[test]
    fn options_by_type() {
        assert_eq!(options_for(Path::new("a.kicad_pcb")), vec![Conv::Production]);
        assert!(options_for(Path::new("x.JPG")).contains(&Conv::ImageTo("png")));
        assert!(!options_for(Path::new("x.jpg")).contains(&Conv::ImageTo("jpg")));
        assert!(options_for(Path::new("fw.bin")).contains(&Conv::BinToHex(0x0800_0000)));
        assert!(options_for(Path::new("notes.cdr")).is_empty());
        assert_eq!(options_for(Path::new("BOM.xlsx")), vec![Conv::TableToCsv]);
        assert_eq!(options_for(Path::new("bom.csv")), vec![Conv::TableToXlsx]);
        assert!(options_for(Path::new("logo.svg")).contains(&Conv::Ico));
    }

    #[test]
    fn svg_to_png_and_ico() {
        let d = tmp("svg");
        let p = d.join("logo.svg");
        std::fs::write(&p, r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><circle cx="50" cy="50" r="40" fill="#0af"/></svg>"##).unwrap();
        let png = run(&Conv::ImageTo("png"), std::slice::from_ref(&p)).unwrap();
        assert_eq!(image::open(&png[0]).unwrap().width(), 512);
        let ico = run(&Conv::Ico, std::slice::from_ref(&p)).unwrap();
        assert!(ico[0].exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
