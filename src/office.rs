//! Word (.docx) и таблицы (.xlsx/.xlsm/.xls/.ods/.csv) — для быстрого просмотра и поиска внутри.

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

/// Сколько строк листа держим в памяти для просмотра
pub const MAX_ROWS: usize = 20_000;

pub fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub fn is_table(p: &Path) -> bool {
    matches!(ext(p).as_str(), "xlsx" | "xlsm" | "xls" | "xlsb" | "ods" | "csv")
}

pub fn is_doc(p: &Path) -> bool {
    ext(p) == "docx"
}

// ------------------------------------------------------------------ таблицы

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    /// Всего строк в листе (может быть больше, чем загружено)
    pub total: usize,
    /// Ячейки с формулами (строка, столбец) — их правят в Excel, не здесь
    pub formulas: std::collections::HashSet<(usize, usize)>,
}

/// Разбить строку CSV с учётом кавычек ("10uF,16V" — одно поле). Разделитель — `,` или `;` (русский Excel)
pub fn csv_fields(line: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => out.push(std::mem::take(&mut cur).trim().to_string()),
            _ => cur.push(c),
        }
    }
    out.push(cur.trim().to_string());
    out
}

fn load_csv(p: &Path) -> Result<Vec<Sheet>, String> {
    let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).into_owned();
    let first = text.lines().next().unwrap_or("");
    let sep = if first.matches(';').count() > first.matches(',').count() { ';' } else { ',' };
    let all: Vec<&str> = text.lines().collect();
    let rows = all.iter().take(MAX_ROWS).map(|l| csv_fields(l, sep)).collect();
    let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    Ok(vec![Sheet { name, rows, total: all.len(), formulas: Default::default() }])
}

pub fn load_table(p: &Path) -> Result<Vec<Sheet>, String> {
    use calamine::Reader as _;
    if ext(p) == "csv" {
        return load_csv(p);
    }
    let mut wb = calamine::open_workbook_auto(p).map_err(|e| format!("Не удалось открыть таблицу: {e}"))?;
    let mut out = Vec::new();
    for name in wb.sheet_names() {
        let Ok(range) = wb.worksheet_range(&name) else { continue };
        // строки и столбцы — абсолютные, с A1 (данные могут начинаться, например, с B3)
        let (r0, c0) = range.start().map(|(r, c)| (r as usize, c as usize)).unwrap_or((0, 0));
        let total = r0 + range.height();
        let mut rows: Vec<Vec<String>> = vec![Vec::new(); r0.min(MAX_ROWS)];
        for r in range.rows().take(MAX_ROWS.saturating_sub(r0)) {
            let mut v = vec![String::new(); c0];
            v.extend(r.iter().map(cell_text));
            while v.last().is_some_and(|c| c.is_empty()) {
                v.pop();
            }
            rows.push(v);
        }
        let mut formulas = std::collections::HashSet::new();
        if let Ok(f) = wb.worksheet_formula(&name) {
            if let Some((fr, fc)) = f.start() {
                for (r, c, v) in f.used_cells() {
                    if !v.is_empty() {
                        formulas.insert((fr as usize + r, fc as usize + c));
                    }
                }
            }
        }
        out.push(Sheet { name, rows, total, formulas });
    }
    if out.is_empty() {
        return Err("В файле нет листов с данными".into());
    }
    Ok(out)
}

fn cell_text(c: &calamine::Data) -> String {
    use calamine::Data;
    match c {
        Data::Empty => String::new(),
        // 12.0 → «12», а не «12.0»; длинные хвосты чисел обрезаем
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        Data::Float(f) => {
            let s = format!("{f:.6}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
        Data::DateTime(d) => {
            let (y, m, day, hh, mm, _, _) = d.to_ymd_hms_milli();
            if hh == 0 && mm == 0 {
                format!("{day:02}.{m:02}.{y}")
            } else {
                format!("{day:02}.{m:02}.{y} {hh:02}:{mm:02}")
            }
        }
        other => other.to_string(),
    }
}

// ------------------------------------------------------------------ Word

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// level 0 — обычный абзац, 1..3 — заголовок
    Para { level: u8, list: bool, runs: Vec<Run> },
    Table(Vec<Vec<String>>),
}

fn zip_part(p: &Path, name: &str) -> Option<String> {
    let f = std::fs::File::open(p).ok()?;
    let mut z = zip::ZipArchive::new(f).ok()?;
    let mut e = z.by_name(name).ok()?;
    let mut s = String::new();
    e.read_to_string(&mut s).ok()?;
    Some(s)
}

fn attr(e: &BytesStart, local: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == local)
        .map(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_else(|_| a.value.to_string()))
}

/// styleId → уровень заголовка (по имени стиля: «heading 1», «Заголовок 2», «Title»);
/// стили списков («List Bullet», «Абзац списка») — уровень 0xFF
pub fn heading_styles(styles: &str) -> HashMap<String, u8> {
    let mut map = HashMap::new();
    let mut r = Reader::from_str(styles);
    let mut cur: Option<String> = None;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                "style" => cur = attr(&e, "styleId"),
                "name" => {
                    if let (Some(id), Some(n)) = (&cur, attr(&e, "val")) {
                        let n = n.to_lowercase();
                        let lvl = if n == "title" || n == "заголовок" {
                            Some(1)
                        } else {
                            n.strip_prefix("heading ").or_else(|| n.strip_prefix("заголовок ")).and_then(|x| x.trim().parse::<u8>().ok())
                        };
                        if let Some(l) = lvl {
                            map.insert(id.clone(), l.clamp(1, 3));
                        } else if n.contains("list") || n.contains("списк") {
                            map.insert(id.clone(), LIST_STYLE);
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    map
}

pub const LIST_STYLE: u8 = 0xFF;

pub fn entity(name: &str) -> &'static str {
    match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        _ => "",
    }
}

pub fn load_docx(p: &Path) -> Result<Vec<Block>, String> {
    if ext(p) == "doc" {
        return Err("Старый формат .doc не читается — открой в Word и сохрани как .docx".into());
    }
    let xml = zip_part(p, "word/document.xml").ok_or("Это не документ Word (.docx) или файл повреждён")?;
    let heads = zip_part(p, "word/styles.xml").map(|s| heading_styles(&s)).unwrap_or_default();
    Ok(parse_document(&xml, &heads))
}

pub fn parse_document(xml: &str, heads: &HashMap<String, u8>) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut r = Reader::from_str(xml);
    // абзац
    let mut runs: Vec<Run> = Vec::new();
    let mut level = 0u8;
    let mut list = false;
    // текущий фрагмент
    let (mut bold, mut italic, mut in_t, mut in_rpr) = (false, false, false, false);
    // таблицы (вложенные сливаем в ячейку верхней)
    let mut tbl_depth = 0usize;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();

    let push_text = |runs: &mut Vec<Run>, t: &str, bold: bool, italic: bool| {
        if let Some(last) = runs.last_mut() {
            if last.bold == bold && last.italic == italic {
                last.text.push_str(t);
                return;
            }
        }
        runs.push(Run { text: t.to_string(), bold, italic });
    };
    let on = |e: &BytesStart| attr(e, "val").map(|v| v != "0" && v != "false" && v != "none").unwrap_or(true);

    while let Ok(ev) = r.read_event() {
        match ev {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(ev, Event::Empty(_));
                match e.local_name().as_ref() {
                    "tbl" if !empty => {
                        tbl_depth += 1;
                        if tbl_depth == 1 {
                            rows.clear();
                        }
                    }
                    "tr" if tbl_depth == 1 && !empty => row.clear(),
                    "tc" if tbl_depth == 1 && !empty => cell.clear(),
                    "p" if !empty => {
                        runs.clear();
                        level = 0;
                        list = false;
                    }
                    "pStyle" => match attr(e, "val").and_then(|v| heads.get(&v).copied()) {
                        Some(LIST_STYLE) => list = true,
                        Some(l) => level = l,
                        None => level = 0,
                    },
                    "numPr" => list = true,
                    "r" if !empty => {
                        bold = false;
                        italic = false;
                    }
                    "rPr" if !empty => in_rpr = true,
                    "b" if in_rpr => bold = on(e),
                    "i" if in_rpr => italic = on(e),
                    "t" if !empty => in_t = true,
                    "tab" if !in_rpr => push_text(&mut runs, "\t", bold, italic),
                    "br" | "cr" => push_text(&mut runs, "\n", bold, italic),
                    _ => {}
                }
            }
            Event::Text(t) if in_t => push_text(&mut runs, &t.xml10_content(), bold, italic),
            Event::GeneralRef(g) if in_t => {
                let s = match g.resolve_char_ref() {
                    Ok(Some(c)) => c.to_string(),
                    _ => entity(&g.into_inner()).to_string(),
                };
                push_text(&mut runs, &s, bold, italic);
            }
            Event::CData(t) if in_t => push_text(&mut runs, &t.into_inner(), bold, italic),
            Event::End(e) => match e.local_name().as_ref() {
                "t" => in_t = false,
                "rPr" => in_rpr = false,
                "p" => {
                    let text: String = runs.iter().map(|r| r.text.as_str()).collect();
                    if tbl_depth > 0 {
                        if !text.trim().is_empty() {
                            if !cell.is_empty() {
                                cell.push('\n');
                            }
                            cell.push_str(text.trim());
                        }
                    } else if !text.trim().is_empty() {
                        blocks.push(Block::Para { level, list, runs: std::mem::take(&mut runs) });
                    }
                    runs.clear();
                }
                "tc" if tbl_depth == 1 => row.push(std::mem::take(&mut cell)),
                "tr" if tbl_depth == 1 => rows.push(std::mem::take(&mut row)),
                "tbl" => {
                    tbl_depth = tbl_depth.saturating_sub(1);
                    if tbl_depth == 0 && !rows.is_empty() {
                        blocks.push(Block::Table(std::mem::take(&mut rows)));
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    blocks
}

/// Весь текст документа или таблицы — для поиска внутри файлов
pub fn extract_text(p: &Path) -> Option<String> {
    if is_doc(p) {
        let blocks = load_docx(p).ok()?;
        let mut s = String::new();
        for b in blocks {
            match b {
                Block::Para { runs, .. } => {
                    s.extend(runs.iter().map(|r| r.text.as_str()));
                    s.push('\n');
                }
                Block::Table(rows) => {
                    for r in rows {
                        s.push_str(&r.join(" | ").replace('\n', " "));
                        s.push('\n');
                    }
                }
            }
        }
        return Some(s);
    }
    if is_table(p) && ext(p) != "csv" {
        let sheets = load_table(p).ok()?;
        let mut s = String::new();
        for sh in sheets {
            for r in sh.rows.iter().take(5000) {
                let line = r.iter().filter(|c| !c.is_empty()).cloned().collect::<Vec<_>>().join(" | ");
                if !line.is_empty() {
                    s.push_str(&line);
                    s.push('\n');
                }
            }
        }
        return Some(s);
    }
    None
}

// ------------------------------------------------------------------ SVG

/// SVG → картинка RGBA, длинная сторона не больше `max_side` (и не меньше 512, чтобы мелкие иконки были чёткими)
pub fn render_svg(p: &Path, max_side: u32) -> Result<image::RgbaImage, String> {
    let data = std::fs::read(p).map_err(|e| e.to_string())?;
    // системные шрифты грузим один раз и только если в SVG есть текст
    static FONTS: std::sync::LazyLock<resvg::usvg::FontdbResolver> = std::sync::LazyLock::new(resvg::usvg::FontdbResolver::system);
    let opt = resvg::usvg::Options { resources_dir: p.parent().map(|d| d.to_path_buf()), ..Default::default() };
    let res = resvg::usvg::Resolvers { font: &*FONTS, ..Default::default() };
    let tree = resvg::usvg::Tree::from_data(&data, &opt, &res).map_err(|e| format!("SVG не читается: {e}"))?;
    let size = tree.size();
    let long = size.width().max(size.height()).max(1.0);
    let scale = (max_side as f32 / long).min((512.0 / long).max(1.0));
    let (w, h) = ((size.width() * scale).ceil().max(1.0) as u32, (size.height() * scale).ceil().max(1.0) as u32);
    let mut pix = resvg::tiny_skia::Pixmap::new(w, h).ok_or("SVG слишком большой")?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pix.as_mut());
    // tiny-skia хранит premultiplied — переводим в обычный RGBA
    let mut out = image::RgbaImage::new(w, h);
    for (i, px) in pix.pixels().iter().enumerate() {
        let c = px.demultiply();
        out.as_mut()[i * 4..i * 4 + 4].copy_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("verstak_office_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn make_docx(path: &Path) {
        let doc = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:pStyle w:val="1"/></w:pPr><w:r><w:t>Паспорт изделия</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">Напряжение </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>220 В &amp; 12 В</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>пункт списка</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Поз.</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Наименование</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:p><w:r><w:t>R1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>10к</w:t></w:r></w:p><w:p><w:r><w:t>0603</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:rPr><w:b w:val="0"/><w:i/></w:rPr><w:t>конец</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="a5"/></w:pPr><w:r><w:t>маркер стилем</w:t></w:r></w:p>
</w:body></w:document>"#;
        let styles = r#"<w:styles xmlns:w="x"><w:style w:type="paragraph" w:styleId="1"><w:name w:val="heading 1"/></w:style><w:style w:styleId="a5"><w:name w:val="List Bullet"/></w:style></w:styles>"#;
        let f = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(doc.as_bytes()).unwrap();
        z.start_file("word/styles.xml", o).unwrap();
        z.write_all(styles.as_bytes()).unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn docx_blocks() {
        let d = tmp("docx");
        let p = d.join("паспорт.docx");
        make_docx(&p);
        let b = load_docx(&p).unwrap();
        assert_eq!(b.len(), 6, "{b:#?}");
        assert!(matches!(&b[5], Block::Para { list: true, level: 0, .. }));
        assert!(matches!(&b[0], Block::Para { level: 1, .. }));
        let Block::Para { runs, .. } = &b[1] else { panic!() };
        assert_eq!(runs[1], Run { text: "220 В & 12 В".into(), bold: true, italic: false });
        assert!(matches!(&b[2], Block::Para { list: true, .. }));
        assert_eq!(b[3], Block::Table(vec![vec!["Поз.".into(), "Наименование".into()], vec!["R1".into(), "10к\n0603".into()]]));
        let Block::Para { runs, .. } = &b[4] else { panic!() };
        assert!(!runs[0].bold && runs[0].italic);
        let t = extract_text(&p).unwrap();
        assert!(t.contains("R1 | 10к 0603") && t.contains("Паспорт изделия"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn csv_semicolon_and_quotes() {
        let d = tmp("csv");
        let p = d.join("bom.csv");
        std::fs::write(&p, "\u{FEFF}Поз;Номинал;Кол\nC1;\"10uF; 16V\";2\n").unwrap();
        let s = load_table(&p).unwrap();
        assert_eq!(s[0].rows[1], vec!["C1", "10uF; 16V", "2"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn svg_render() {
        let d = tmp("svg");
        let p = d.join("logo.svg");
        std::fs::write(&p, r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="10" height="10" fill="#ff0000"/></svg>"##).unwrap();
        let img = render_svg(&p, 2048).unwrap();
        // маленький SVG масштабируется до 512 по длинной стороне
        assert_eq!((img.width(), img.height()), (512, 256));
        assert_eq!(img.get_pixel(10, 10).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(500, 10).0[3], 0);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
