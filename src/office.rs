//! Word (.docx) и таблицы (.xlsx/.xlsm/.xls/.ods/.csv) — для быстрого просмотра и поиска внутри.

use crate::xlsx::Cell;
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
    /// заголовки «умных таблиц» Excel: их текст записан ещё и в описании таблицы, поэтому здесь не правим
    pub titles: std::collections::HashSet<(usize, usize)>,
}

/// Одна строка таблицы CSV: ячейки и сам текст строки, как он записан в файле
pub struct Record {
    pub cells: Vec<String>,
    pub raw: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Enc {
    Utf8 { bom: bool },
    /// так сохраняет CSV русский Excel
    Cp1251,
    /// читаем, но не пишем (почему)
    ViewOnly(&'static str),
}

/// Файл CSV со всем, что нужно, чтобы записать его обратно таким же
pub struct Csv {
    pub rows: Vec<Record>,
    /// `,` или `;` (русский Excel)
    pub sep: char,
    pub enc: Enc,
    pub nl: &'static str,
    /// последняя строка кончается переводом строки
    pub end_nl: bool,
}

/// Разобрать текст CSV. Кавычки действуют и через перевод строки: ячейка может быть в несколько строк
pub fn csv_records(text: &str, sep: char) -> Vec<Record> {
    let mut rows = Vec::new();
    let (mut cells, mut cur) = (Vec::new(), String::new());
    let (mut quoted, mut start) = (false, 0);
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' if quoted => {
                if chars.next_if(|(_, n)| *n == '"').is_some() {
                    cur.push('"');
                } else {
                    quoted = false;
                }
            }
            // кавычка открывает ячейку только в её начале: в «дисплей 5"» это просто дюймы
            '"' if cur.trim().is_empty() => {
                cur.clear();
                quoted = true;
            }
            _ if quoted => cur.push(c),
            _ if c == sep => cells.push(std::mem::take(&mut cur)),
            '\n' => {
                if cur.ends_with('\r') {
                    cur.pop();
                }
                cells.push(std::mem::take(&mut cur));
                rows.push(Record { cells: std::mem::take(&mut cells), raw: text[start..i].trim_end_matches('\r').to_string() });
                start = i + 1;
            }
            _ => cur.push(c),
        }
    }
    if start < text.len() {
        cells.push(cur);
        rows.push(Record { cells, raw: text[start..].to_string() });
    }
    rows
}

/// Одна строка CSV → ячейки без пробелов по краям
pub fn csv_fields(line: &str, sep: char) -> Vec<String> {
    csv_records(line, sep).into_iter().next().map(|r| r.cells.iter().map(|c| c.trim().to_string()).collect()).unwrap_or_default()
}

/// Текст файла и его кодировка. Не UTF-8 — значит, Windows-1251: так пишут русский Excel и старые программы.
/// В ней у каждого байта своя буква, поэтому `encode` вернёт ровно те же байты.
pub fn decode(bytes: &[u8]) -> (String, Enc) {
    let (body, bom) = match encoding_rs::Encoding::for_bom(bytes) {
        Some((e, n)) if e == encoding_rs::UTF_8 => (&bytes[n..], true),
        Some((e, _)) => return (e.decode(bytes).0.into_owned(), Enc::ViewOnly("Кодировка UTF-16 — только просмотр")),
        None => (bytes, false),
    };
    if let Ok(t) = std::str::from_utf8(body) {
        return (t.to_string(), Enc::Utf8 { bom });
    }
    // UTF-8 с парой битых байтов: русские буквы в нём всё ещё читаются, а в Windows-1251 вышла бы каша
    let t = String::from_utf8_lossy(body);
    let bad = t.matches('\u{FFFD}').count();
    if bom || t.chars().filter(|c| !c.is_ascii()).count() > bad * 2 {
        return (t.into_owned(), Enc::ViewOnly("В файле повреждённые символы — только просмотр, чтобы не испортить остальное"));
    }
    (encoding_rs::WINDOWS_1251.decode_without_bom_handling(bytes).0.into_owned(), Enc::Cp1251)
}

/// Обратно в байты в той же кодировке
pub fn encode(text: String, enc: Enc) -> Result<Vec<u8>, String> {
    match enc {
        Enc::Utf8 { bom } => Ok(if bom { format!("\u{FEFF}{text}").into_bytes() } else { text.into_bytes() }),
        Enc::Cp1251 => {
            let odd = |c: &char| encoding_rs::WINDOWS_1251.encode(c.encode_utf8(&mut [0; 4])).2;
            match text.chars().find(odd) {
                Some(c) => Err(format!("Файл в кодировке Windows-1251, символа «{c}» в ней нет — замени его")),
                None => Ok(encoding_rs::WINDOWS_1251.encode(&text).0.into_owned()),
            }
        }
        Enc::ViewOnly(why) => Err(why.into()),
    }
}

pub fn read_csv(p: &Path) -> Result<Csv, String> {
    let (text, enc) = decode(&std::fs::read(p).map_err(|e| e.to_string())?);
    let first = text.lines().next().unwrap_or("");
    let sep = if first.matches(';').count() > first.matches(',').count() { ';' } else { ',' };
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    Ok(Csv { rows: csv_records(&text, sep), sep, enc, nl, end_nl: text.is_empty() || text.ends_with('\n') })
}

/// Записать таблицу в том же виде, в каком был файл `was`: кодировка, разделитель, переводы строк.
/// Строки, которых не касались, остаются в файле буква в букву.
pub fn write_csv(was: &Csv, rows: &[Vec<String>]) -> Result<Vec<u8>, String> {
    let quote = |s: &String| {
        // пробел по краям тоже в кавычки: иначе другая программа его отбросит
        if s.contains([was.sep, '"', '\n', '\r']) || s.trim() != s { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.clone() }
    };
    let same: HashMap<&[String], &str> = was.rows.iter().map(|r| (r.cells.as_slice(), r.raw.as_str())).collect();
    let lines: Vec<String> = rows
        .iter()
        .map(|r| same.get(r.as_slice()).map(|raw| raw.to_string()).unwrap_or_else(|| r.iter().map(quote).collect::<Vec<_>>().join(&was.sep.to_string())))
        .collect();
    let mut text = lines.join(was.nl);
    if was.end_nl && !lines.is_empty() {
        text += was.nl;
    }
    encode(text, was.enc)
}

fn load_csv(p: &Path) -> Result<Vec<Sheet>, String> {
    let csv = read_csv(p)?;
    let total = csv.rows.len();
    let rows = csv.rows.into_iter().take(MAX_ROWS).map(|r| r.cells).collect();
    let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    Ok(vec![Sheet { name, rows, total, formulas: Default::default(), titles: Default::default() }])
}

pub fn load_table(p: &Path) -> Result<Vec<Sheet>, String> {
    use calamine::Reader as _;
    if ext(p) == "csv" {
        return load_csv(p);
    }
    let mut wb = calamine::open_workbook_auto(p).map_err(|e| format!("Не удалось открыть таблицу: {e}"))?;
    let mut titles = match ext(p).as_str() {
        "xlsx" | "xlsm" => crate::ooxml::Package::open(p).map(|pkg| crate::xlsx::table_titles(&pkg)).unwrap_or_default(),
        _ => Default::default(),
    };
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
        let titles = titles.remove(&name).unwrap_or_default();
        out.push(Sheet { name, rows, total, formulas, titles });
    }
    if out.is_empty() {
        return Err("В файле нет листов с данными".into());
    }
    Ok(out)
}

/// Все строки таблицы, значения без округления — для копий и конвертеров
pub fn load_typed(p: &Path) -> Result<Vec<(String, Vec<Vec<Cell>>)>, String> {
    use calamine::Reader as _;
    if ext(p) == "csv" {
        let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        return Ok(vec![(name, read_csv(p)?.rows.iter().map(|r| r.cells.iter().map(|s| Cell::parse(s)).collect()).collect())]);
    }
    let mut wb = calamine::open_workbook_auto(p).map_err(|e| format!("Не удалось открыть таблицу: {e}"))?;
    let mut out = Vec::new();
    for name in wb.sheet_names() {
        let Ok(range) = wb.worksheet_range(&name) else { continue };
        let (r0, c0) = range.start().map(|(r, c)| (r as usize, c as usize)).unwrap_or((0, 0));
        let empty = |_| Cell::Text(String::new());
        let mut rows: Vec<Vec<Cell>> = vec![Vec::new(); r0];
        rows.extend(range.rows().map(|r| (0..c0).map(empty).chain(r.iter().map(cell_value)).collect()));
        out.push((name, rows));
    }
    if out.is_empty() { Err("В файле нет листов с данными".into()) } else { Ok(out) }
}

fn cell_value(c: &calamine::Data) -> Cell {
    use calamine::Data;
    match c {
        Data::Int(n) => Cell::Num(*n as f64),
        Data::Float(n) => Cell::Num(*n),
        // календарь книги (с 1900 или 1904 года) calamine учитывает сам
        Data::DateTime(d) if !d.is_duration() && d.as_f64() >= 1.0 => {
            let (y, m, day, ..) = d.to_ymd_hms_milli();
            crate::xlsx::day_serial(y.into(), m.into(), day.into()).map(|n| Cell::Date(n + d.as_f64().fract())).unwrap_or(Cell::Num(d.as_f64()))
        }
        Data::DateTime(d) => Cell::Time(d.as_f64()),
        // так хранит даты LibreOffice
        Data::DateTimeIso(s) => match chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").or_else(|_| chrono::NaiveDateTime::parse_from_str(&format!("{s}T00:00:00"), "%Y-%m-%dT%H:%M:%S")) {
            Ok(t) => {
                use chrono::{Datelike, Timelike};
                let day = crate::xlsx::day_serial(t.year(), t.month(), t.day());
                day.map(|n| Cell::Date(n + t.num_seconds_from_midnight() as f64 / 86400.0)).unwrap_or(Cell::Text(s.clone()))
            }
            Err(_) => Cell::Text(s.clone()),
        },
        other => Cell::Text(cell_text(other)),
    }
}

fn cell_text(c: &calamine::Data) -> String {
    use calamine::Data;
    match c {
        Data::Empty => String::new(),
        // 12.0 → «12», а не «12.0»; длинные хвосты чисел обрезаем
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        Data::Float(f) => {
            let s = format!("{f:.6}");
            // 0,0000001 (100 нФ в фарадах) — не ноль: такие числа показываем целиком
            if s.parse::<f64>().is_ok_and(|r| (r - f).abs() <= f.abs() * 1e-4) { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { f.to_string() }
        }
        Data::DateTime(d) if d.is_duration() || d.as_f64() < 1.0 => Cell::Time(d.as_f64()).text(),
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
