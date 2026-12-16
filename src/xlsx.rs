//! Запись Excel: точечная правка ячеек в существующем .xlsx (остальное — форматирование, формулы,
//! листы, картинки — не трогается) и создание нового .xlsx.

use crate::ooxml::{esc, Package};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, Writer};
use std::collections::{BTreeMap, HashMap};

/// Правки одного листа: строка (с 0) → столбец (с 0) → новый текст
pub type Edits = BTreeMap<usize, BTreeMap<usize, String>>;

pub fn col_name(mut c: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// «B12» → (11, 1)
pub fn parse_ref(r: &str) -> Option<(usize, usize)> {
    let r = r.trim_start_matches('$');
    let letters: String = r.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let digits = r[letters.len()..].trim_start_matches('$');
    if letters.is_empty() || digits.is_empty() {
        return None;
    }
    let mut col = 0usize;
    for ch in letters.chars() {
        col = col * 26 + (ch.to_ascii_uppercase() as u8 - b'A' + 1) as usize;
    }
    Some((digits.parse::<usize>().ok()?.checked_sub(1)?, col - 1))
}

pub fn cell_ref(row: usize, col: usize) -> String {
    format!("{}{}", col_name(col), row + 1)
}

/// Число ли это для Excel. «0603», «+7», «4,7» остаются текстом — иначе Excel их испортит
pub fn as_number(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() || t != s || t.starts_with('+') || t.ends_with('.') || t.len() > 15 {
        return None;
    }
    let b = t.trim_start_matches('-').as_bytes();
    if b.len() > 1 && b[0] == b'0' && b[1].is_ascii_digit() {
        return None;
    }
    if !t.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'-' | b'e' | b'E')) {
        return None;
    }
    t.parse::<f64>().ok().filter(|f| f.is_finite())
}

fn attr(e: &BytesStart, local: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == local)
        .map(|a| a.value.to_string())
}

/// Лист Excel: имя → путь части внутри архива (xl/worksheets/sheetN.xml)
pub fn sheet_parts(pkg: &Package) -> Vec<(String, String)> {
    let Some(wb) = pkg.read("xl/workbook.xml") else { return Vec::new() };
    let rels = pkg.read("xl/_rels/workbook.xml.rels").unwrap_or_default();
    let mut targets = HashMap::new();
    let mut r = Reader::from_str(&rels);
    while let Ok(ev) = r.read_event() {
        match ev {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "Relationship" => {
                if let (Some(id), Some(t)) = (attr(&e, "Id"), attr(&e, "Target")) {
                    let path = if let Some(abs) = t.strip_prefix('/') { abs.to_string() } else { format!("xl/{t}") };
                    targets.insert(id, path);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut r = Reader::from_str(&wb);
    while let Ok(ev) = r.read_event() {
        match ev {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "sheet" => {
                if let (Some(name), Some(id)) = (attr(&e, "name"), attr(&e, "id")) {
                    if let Some(t) = targets.get(&id) {
                        out.push((quick_xml::escape::unescape(&name).map(|c| c.into_owned()).unwrap_or(name), t.clone()));
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

fn new_cell(p: &str, row: usize, col: usize, style: Option<&str>, value: &str, force_text: bool) -> String {
    let r = cell_ref(row, col);
    let s = style.map(|s| format!(" s=\"{s}\"")).unwrap_or_default();
    if value.is_empty() {
        return if style.is_some() { format!("<{p}c r=\"{r}\"{s}/>") } else { String::new() };
    }
    match as_number(value).filter(|_| !force_text) {
        Some(_) => format!("<{p}c r=\"{r}\"{s}><{p}v>{}</{p}v></{p}c>", value.trim()),
        None => format!("<{p}c r=\"{r}\"{s} t=\"inlineStr\"><{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is></{p}c>", esc(value)),
    }
}

fn new_row(p: &str, row: usize, cells: &BTreeMap<usize, String>) -> String {
    let body: String = cells.iter().map(|(c, v)| new_cell(p, row, *c, None, v, false)).collect();
    if body.is_empty() {
        return String::new();
    }
    format!("<{p}row r=\"{}\">{body}</{p}row>", row + 1)
}

/// Внести правки в XML листа. Ячейки, которых не касались, переписываются байт в байт.
pub fn patch_sheet(xml: &str, edits: &Edits) -> Result<String, String> {
    let mut pending = edits.clone();
    let mut r = Reader::from_str(xml);
    let mut w = Writer::new(Vec::with_capacity(xml.len() + 1024));
    let mut p = String::new(); // префикс пространства имён (обычно пустой, иногда «x:»)
    let mut in_sd = false;
    let mut row_edits: Option<(usize, BTreeMap<usize, String>)> = None;
    let mut next_row = 0usize;
    let mut next_col = 0usize;
    let mut skip = 0usize; // глубина пропуска заменённой ячейки
    let mut max_row = edits.keys().last().copied().unwrap_or(0);
    let mut max_col = edits.values().flat_map(|m| m.keys()).max().copied().unwrap_or(0);

    macro_rules! raw {
        ($s:expr) => {
            w.get_mut().extend_from_slice($s.as_bytes())
        };
    }
    let flush_rows_before = |pending: &mut Edits, limit: usize, p: &str, out: &mut Vec<u8>| {
        let keys: Vec<usize> = pending.range(..limit).map(|(k, _)| *k).collect();
        for k in keys {
            if let Some(cells) = pending.remove(&k) {
                out.extend_from_slice(new_row(p, k, &cells).as_bytes());
            }
        }
    };

    loop {
        let ev = r.read_event().map_err(|e| format!("XML листа: {e}"))?;
        if skip > 0 {
            match &ev {
                Event::Start(_) => skip += 1,
                Event::End(_) => skip -= 1,
                Event::Eof => break,
                _ => {}
            }
            continue;
        }
        match ev {
            Event::Eof => break,
            Event::Empty(ref e) if e.local_name().as_ref() == "dimension" => {
                // расширяем диапазон листа, если правки вышли за него
                if let Some((a, b)) = attr(e, "ref").as_deref().and_then(|v| v.split_once(':')) {
                    if let (Some(_), Some((r1, c1))) = (parse_ref(a), parse_ref(b)) {
                        max_row = max_row.max(r1);
                        max_col = max_col.max(c1);
                        let name = e.name().as_ref().to_string();
                        raw!(format!("<{name} ref=\"{a}:{}\"/>", cell_ref(max_row, max_col)));
                        continue;
                    }
                }
                w.write_event(ev.clone()).map_err(|e| e.to_string())?;
            }
            Event::Start(ref e) if e.local_name().as_ref() == "sheetData" => {
                let name = e.name().as_ref().to_string();
                p = name.strip_suffix("sheetData").unwrap_or("").to_string();
                in_sd = true;
                w.write_event(ev.clone()).map_err(|e| e.to_string())?;
            }
            Event::Empty(ref e) if e.local_name().as_ref() == "sheetData" => {
                let name = e.name().as_ref().to_string();
                p = name.strip_suffix("sheetData").unwrap_or("").to_string();
                raw!(format!("<{name}>"));
                flush_rows_before(&mut pending, usize::MAX, &p, w.get_mut());
                raw!(format!("</{name}>"));
            }
            Event::End(ref e) if in_sd && e.local_name().as_ref() == "sheetData" => {
                flush_rows_before(&mut pending, usize::MAX, &p, w.get_mut());
                in_sd = false;
                w.write_event(ev.clone()).map_err(|e| e.to_string())?;
            }
            Event::Start(ref e) | Event::Empty(ref e) if in_sd && e.local_name().as_ref() == "row" => {
                let empty = matches!(ev, Event::Empty(_));
                let row = attr(e, "r").and_then(|v| v.parse::<usize>().ok()).map(|v| v.saturating_sub(1)).unwrap_or(next_row);
                next_row = row + 1;
                next_col = 0;
                flush_rows_before(&mut pending, row, &p, w.get_mut());
                match pending.remove(&row) {
                    Some(cells) => {
                        // строка меняется: «spans» (подсказка Excel) убираем, остальное оставляем
                        let mut ns = BytesStart::new(e.name().as_ref().to_string());
                        for a in e.attributes().flatten() {
                            if a.key.local_name().as_ref() != "spans" {
                                ns.push_attribute(a);
                            }
                        }
                        w.write_event(Event::Start(ns)).map_err(|e| e.to_string())?;
                        if empty {
                            let body: String = cells.iter().map(|(c, v)| new_cell(&p, row, *c, None, v, false)).collect();
                            raw!(body);
                            raw!(format!("</{p}row>"));
                        } else {
                            row_edits = Some((row, cells));
                        }
                    }
                    None => {
                        if !empty {
                            row_edits = Some((row, BTreeMap::new()));
                        }
                        w.write_event(ev.clone()).map_err(|e| e.to_string())?;
                    }
                }
            }
            Event::Start(ref e) | Event::Empty(ref e) if row_edits.is_some() && e.local_name().as_ref() == "c" => {
                let empty = matches!(ev, Event::Empty(_));
                let (row, cells) = row_edits.as_mut().expect("row");
                let col = attr(e, "r").and_then(|v| parse_ref(&v)).map(|x| x.1).unwrap_or(next_col);
                next_col = col + 1;
                // новые ячейки левее этой
                let before: Vec<usize> = cells.range(..col).map(|(k, _)| *k).collect();
                for c in before {
                    let v = cells.remove(&c).unwrap_or_default();
                    raw!(new_cell(&p, *row, c, None, &v, false));
                }
                if let Some(v) = cells.remove(&col) {
                    let style = attr(e, "s");
                    let t = attr(e, "t").unwrap_or_default();
                    let was_text = matches!(t.as_str(), "s" | "inlineStr" | "str");
                    raw!(new_cell(&p, *row, col, style.as_deref(), &v, was_text));
                    if !empty {
                        skip = 1;
                    }
                } else {
                    w.write_event(ev.clone()).map_err(|e| e.to_string())?;
                }
            }
            Event::End(ref e) if row_edits.is_some() && e.local_name().as_ref() == "row" => {
                let (row, cells) = row_edits.take().expect("row");
                for (c, v) in cells {
                    raw!(new_cell(&p, row, c, None, &v, false));
                }
                w.write_event(ev.clone()).map_err(|e| e.to_string())?;
            }
            other => w.write_event(other).map_err(|e| e.to_string())?,
        }
    }
    String::from_utf8(w.into_inner()).map_err(|e| e.to_string())
}

/// Попросить Excel пересчитать формулы при открытии (значения, от которых они зависят, поменялись)
pub fn full_calc_on_load(wb: &str) -> String {
    if let Some(i) = wb.find("<calcPr") {
        let end = wb[i..].find('>').map(|e| i + e).unwrap_or(i);
        if wb[i..end].contains("fullCalcOnLoad") {
            return wb.to_string();
        }
        let close = if wb[..end].ends_with('/') { end - 1 } else { end };
        return format!("{} fullCalcOnLoad=\"1\"{}", &wb[..close], &wb[close..]);
    }
    // префикс корня («x:workbook» → «x:»)
    let prefix = wb
        .match_indices("workbook")
        .find_map(|(i, _)| {
            let lt = wb[..i].rfind('<')?;
            let pre = &wb[lt + 1..i];
            (pre.is_empty() || (pre.ends_with(':') && pre[..pre.len() - 1].chars().all(|c| c.is_alphanumeric() || c == '_'))).then(|| pre.to_string())
        })
        .unwrap_or_default();
    for anchor in ["definedNames>", "externalReferences>", "functionGroups/>", "sheets>"] {
        let close = format!("</{prefix}{anchor}");
        let found = wb.find(&close).map(|i| i + close.len()).or_else(|| {
            let selfc = format!("<{prefix}{anchor}");
            if anchor.ends_with("/>") {
                wb.find(&selfc).map(|i| i + selfc.len())
            } else {
                None
            }
        });
        if let Some(pos) = found {
            return format!("{}<{prefix}calcPr fullCalcOnLoad=\"1\"/>{}", &wb[..pos], &wb[pos..]);
        }
    }
    wb.to_string()
}

/// Сохранить правки в .xlsx. `edits`: имя листа → правки. Возвращает новые байты файла.
pub fn apply(pkg: &Package, edits: &[(String, Edits)]) -> Result<Vec<u8>, String> {
    let parts = sheet_parts(pkg);
    let mut replace = HashMap::new();
    for (name, e) in edits {
        if e.is_empty() {
            continue;
        }
        let part = parts.iter().find(|(n, _)| n == name).map(|(_, p)| p.clone()).ok_or(format!("Лист «{name}» не найден"))?;
        let xml = pkg.read(&part).ok_or(format!("Нет части {part}"))?;
        replace.insert(part, patch_sheet(&xml, e)?);
    }
    if replace.is_empty() {
        return Ok(pkg.bytes.clone());
    }
    if let Some(wb) = pkg.read("xl/workbook.xml") {
        replace.insert("xl/workbook.xml".into(), full_calc_on_load(&wb));
    }
    pkg.rewrite(&replace)
}

/// Новый .xlsx из таблиц. Первая строка каждого листа — жирная (заголовки)
pub fn create(sheets: &[(String, Vec<Vec<String>>)]) -> Result<Vec<u8>, String> {
    let sheets: Vec<(String, Vec<Vec<String>>)> = if sheets.is_empty() { vec![("Лист1".into(), Vec::new())] } else { sheets.to_vec() };
    let mut parts: Vec<(String, String)> = Vec::new();
    let mut ct = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>",
    );
    let mut wb_sheets = String::new();
    let mut rels = String::new();
    let mut used = std::collections::HashSet::new();
    for (i, (name, rows)) in sheets.iter().enumerate() {
        let n = i + 1;
        ct += &format!("<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>");
        // имя листа: до 31 символа, без []:*?/\ и без повторов
        let mut nm: String = name.chars().filter(|c| !"[]:*?/\\".contains(*c)).take(31).collect();
        if nm.trim().is_empty() || !used.insert(nm.to_lowercase()) {
            nm = format!("Лист{n}");
            used.insert(nm.to_lowercase());
        }
        wb_sheets += &format!("<sheet name=\"{}\" sheetId=\"{n}\" r:id=\"rId{n}\"/>", esc(&nm));
        rels += &format!("<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>");
        let cols_n = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let mut cols = String::new();
        if cols_n > 0 {
            cols += "<cols>";
            for c in 0..cols_n {
                let w = rows.iter().take(300).filter_map(|r| r.get(c)).map(|s| s.chars().count()).max().unwrap_or(8).clamp(6, 60) as f32 * 1.15 + 2.0;
                cols += &format!("<col min=\"{0}\" max=\"{0}\" width=\"{w:.1}\" customWidth=\"1\"/>", c + 1);
            }
            cols += "</cols>";
        }
        let mut data = String::new();
        for (ri, row) in rows.iter().enumerate() {
            let mut cells = String::new();
            for (ci, v) in row.iter().enumerate() {
                cells += &new_cell("", ri, ci, if ri == 0 { Some("1") } else { None }, v, false);
            }
            if !cells.is_empty() {
                data += &format!("<row r=\"{}\">{cells}</row>", ri + 1);
            }
        }
        let freeze = if rows.len() > 1 {
            "<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>"
        } else {
            "<sheetViews><sheetView workbookViewId=\"0\"/></sheetViews>"
        };
        parts.push((
            format!("xl/worksheets/sheet{n}.xml"),
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">{freeze}<sheetFormatPr defaultRowHeight=\"15\"/>{cols}<sheetData>{data}</sheetData></worksheet>"),
        ));
    }
    ct += "</Types>";
    let n_st = sheets.len() + 1;
    rels += &format!("<Relationship Id=\"rId{n_st}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>");
    let mut all: Vec<(&str, String)> = vec![
        ("[Content_Types].xml", ct),
        ("_rels/.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>".into()),
        ("xl/workbook.xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>{wb_sheets}</sheets><calcPr fullCalcOnLoad=\"1\"/></workbook>")),
        ("xl/_rels/workbook.xml.rels", format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>")),
        ("xl/styles.xml", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font></fonts><fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"2\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>".into()),
    ];
    for (n, b) in &parts {
        all.push((n.as_str(), b.clone()));
    }
    crate::ooxml::build(&all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs() {
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(25), "Z");
        assert_eq!(col_name(26), "AA");
        assert_eq!(col_name(701), "ZZ");
        assert_eq!(col_name(702), "AAA");
        assert_eq!(parse_ref("AA10"), Some((9, 26)));
        assert_eq!(parse_ref("$B$3"), Some((2, 1)));
        assert_eq!(parse_ref("B0"), None);
    }

    #[test]
    fn numbers() {
        assert_eq!(as_number("12"), Some(12.0));
        assert_eq!(as_number("-0.5"), Some(-0.5));
        assert_eq!(as_number("1e3"), Some(1000.0));
        for s in ["0603", "4,7", "+7", "10k", "", " 5", "1.", "C14663", "1-2"] {
            assert_eq!(as_number(s), None, "{s}");
        }
    }

    #[test]
    fn patch_keeps_untouched_cells() {
        let xml = r#"<?xml version="1.0"?><worksheet xmlns="x"><dimension ref="A1:C2"/><sheetData><row r="1" spans="1:3"><c r="A1" s="1" t="s"><v>0</v></c><c r="B1" s="1" t="s"><v>1</v></c><c r="C1"><f>SUM(A2:B2)</f><v>3</v></c></row><row r="2"><c r="A2"><v>1</v></c><c r="C2" s="2"/></row><row r="5"><c r="A5" t="s"><v>2</v></c></row></sheetData><mergeCells count="0"/></worksheet>"#;
        let mut e = Edits::new();
        e.entry(0).or_default().insert(1, "Новое & имя".into()); // замена строки с общим словарём
        e.entry(1).or_default().insert(1, "2".into()); // новая ячейка в середине строки
        e.entry(1).or_default().insert(2, "".into()); // пустое значение, стиль остаётся
        e.entry(2).or_default().insert(0, "0603".into()); // новая строка между 2 и 5, текст
        e.entry(9).or_default().insert(3, "42".into()); // новая строка в конце
        let out = patch_sheet(xml, &e).unwrap();
        assert!(out.contains(r#"<c r="A1" s="1" t="s"><v>0</v></c>"#), "{out}");
        assert!(out.contains(r#"<c r="B1" s="1" t="inlineStr"><is><t xml:space="preserve">Новое &amp; имя</t></is></c>"#), "{out}");
        assert!(out.contains(r#"<c r="C1"><f>SUM(A2:B2)</f><v>3</v></c>"#));
        assert!(out.contains(r#"<row r="1">"#), "spans убран: {out}");
        assert!(out.contains(r#"<c r="A2"><v>1</v></c><c r="B2"><v>2</v></c><c r="C2" s="2"/></row>"#), "{out}");
        assert!(out.contains(r#"<row r="3"><c r="A3" t="inlineStr"><is><t xml:space="preserve">0603</t></is></c></row><row r="5">"#), "{out}");
        assert!(out.contains(r#"<row r="10"><c r="D10"><v>42</v></c></row></sheetData>"#), "{out}");
        assert!(out.contains(r#"<dimension ref="A1:D10"/>"#), "{out}");
        assert!(out.ends_with("<mergeCells count=\"0\"/></worksheet>"));
    }

    #[test]
    fn calc_flag() {
        assert_eq!(full_calc_on_load(r#"<workbook><sheets><sheet/></sheets><calcPr calcId="1"/></workbook>"#), r#"<workbook><sheets><sheet/></sheets><calcPr calcId="1" fullCalcOnLoad="1"/></workbook>"#);
        assert_eq!(full_calc_on_load(r#"<workbook><sheets><sheet/></sheets><definedNames><d/></definedNames></workbook>"#), r#"<workbook><sheets><sheet/></sheets><definedNames><d/></definedNames><calcPr fullCalcOnLoad="1"/></workbook>"#);
        assert_eq!(full_calc_on_load(r#"<x:workbook><x:sheets></x:sheets></x:workbook>"#), r#"<x:workbook><x:sheets></x:sheets><x:calcPr fullCalcOnLoad="1"/></x:workbook>"#);
    }

    #[test]
    fn create_then_edit_roundtrip() {
        let d = std::env::temp_dir().join(format!("verstak_xlsx_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("bom.xlsx");
        let rows = vec![vec!["Designator".to_string(), "Qty".into(), "Footprint".into()], vec!["R1".into(), "2".into(), "0603".into()]];
        std::fs::write(&p, create(&[("BOM".into(), rows), ("Закупка".into(), vec![])]).unwrap()).unwrap();
        let sheets = crate::office::load_table(&p).unwrap();
        assert_eq!(sheets[0].name, "BOM");
        assert_eq!(sheets[0].rows[1], vec!["R1", "2", "0603"]);
        let pkg = Package::open(&p).unwrap();
        let mut e = Edits::new();
        e.entry(1).or_default().insert(1, "5".into());
        e.entry(2).or_default().insert(0, "C1".into());
        std::fs::write(&p, apply(&pkg, &[("BOM".into(), e)]).unwrap()).unwrap();
        let sheets = crate::office::load_table(&p).unwrap();
        assert_eq!(sheets[0].rows[1], vec!["R1", "5", "0603"]);
        assert_eq!(sheets[0].rows[2][0], "C1");
        assert_eq!(sheets[1].name, "Закупка");
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod real_files {
    /// Правка настоящих файлов: VERSTAK_TEST_XLSX=путь, результат — рядом с суффиксом _edited
    #[test]
    #[ignore]
    fn edit_real_xlsx() {
        let p = std::path::PathBuf::from(std::env::var("VERSTAK_TEST_XLSX").unwrap());
        let pkg = crate::ooxml::Package::open(&p).unwrap();
        let mut e = super::Edits::new();
        e.entry(1).or_default().insert(1, "220nF".into());
        e.entry(2).or_default().insert(4, "3".into());
        e.entry(60).or_default().insert(0, "Новая & строка".into());
        e.entry(60).or_default().insert(4, "7".into());
        let out = super::apply(&pkg, &[("BOM".into(), e)]).unwrap();
        std::fs::write(p.with_file_name("edited.xlsx"), out).unwrap();
    }
}
