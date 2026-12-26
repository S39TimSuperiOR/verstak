//! Запись Excel: точечная правка ячеек в существующем .xlsx (остальное — форматирование, формулы,
//! листы, картинки — не трогается) и создание нового .xlsx.

use crate::ooxml::{esc, Package};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, Writer};
use std::collections::{BTreeMap, HashMap, HashSet};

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

/// Число, набранное по-русски: «5,2», «1 200,50»
fn russian_number(s: &str) -> Option<String> {
    let parts: Vec<&str> = s.split([' ', '\u{a0}', '\u{202f}']).collect();
    let thousands = parts[1..].iter().all(|p| p.split([',', '.']).next().is_some_and(|d| d.len() == 3 && d.bytes().all(|b| b.is_ascii_digit())));
    let t = parts.concat().replace(',', ".");
    as_number(&t).filter(|_| thousands).map(|_| t)
}

/// Дней от начала календаря Excel; первые два месяца 1900 года он считает со сдвигом на день
pub fn day_serial(y: i32, m: u32, d: u32) -> Option<f64> {
    let days = (chrono::NaiveDate::from_ymd_opt(y, m, d)? - chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?).num_days();
    let days = if days <= 60 { days - 1 } else { days };
    (days >= 0).then_some(days as f64)
}

/// «25.12.2026», «25.12.26 14:30», «2026-12-25», «8:05» → число, которым Excel хранит дату и время
fn date_serial(s: &str, from_1904: bool) -> Option<f64> {
    let (date, time) = match s.trim().split_once(' ') {
        Some((d, t)) => (Some(d), Some(t.trim())),
        None if s.contains(':') => (None, Some(s.trim())),
        None => (Some(s.trim()), None),
    };
    let numbers = |s: &str, sep: &[char]| s.split(sep).map(|x| x.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
    let mut out = 0.0;
    if let Some(d) = date {
        let (y, m, d) = match numbers(d, &['.', '/', '-'])?.as_slice() {
            [y, m, d] if *y > 31 => (*y, *m, *d),
            [d, m, y] => (if *y < 100 { y + 2000 } else { *y }, *m, *d),
            _ => return None,
        };
        out = day_serial(y as i32, m, d)? - if from_1904 { 1462.0 } else { 0.0 };
    }
    if let Some(t) = time {
        let (h, m, s) = match numbers(t, &[':'])?.as_slice() {
            [h, m] => (*h, *m, 0),
            [h, m, s] => (*h, *m, *s),
            _ => return None,
        };
        if m > 59 || s > 59 {
            return None;
        }
        out += (h * 3600 + m * 60 + s) as f64 / 86400.0;
    }
    (out >= 0.0).then_some(out)
}

/// Формат ячейки показывает дату или время: «dd.mm.yyyy», «[h]:mm»
fn is_date_format(code: &str) -> bool {
    let (mut out, mut it, mut bracket) = (String::new(), code.chars(), false);
    while let Some(c) = it.next() {
        match c {
            '"' => while it.next().is_some_and(|q| q != '"') {},
            '\\' | '_' | '*' => {
                it.next();
            }
            '[' => bracket = true,
            ']' => bracket = false,
            ';' => break,
            _ if !bracket => out.push(c.to_ascii_lowercase()),
            _ => {}
        }
    }
    !out.contains("general") && out.contains(['d', 'm', 'y', 'h', 's'])
}

/// Стили ячеек, которые показывают дату или время, и с какого года книга считает дни
#[derive(Default)]
pub struct Dates {
    styles: HashSet<String>,
    from_1904: bool,
}

impl Dates {
    fn of(pkg: &Package) -> Self {
        let mut out = Self::default();
        let xml = pkg.read("xl/styles.xml").unwrap_or_default();
        let mut own: HashMap<String, bool> = HashMap::new();
        for_each_tag(&xml, "numFmt", |e| {
            if let (Some(id), Some(code)) = (attr(e, "numFmtId"), attr(e, "formatCode")) {
                own.insert(id, quick_xml::escape::unescape(&code).is_ok_and(|c| is_date_format(&c)));
            }
        });
        let builtin = |id: &str| id.parse::<u16>().is_ok_and(|n| matches!(n, 14..=22 | 27..=36 | 45..=47 | 50..=58));
        let (mut r, mut inside, mut n) = (Reader::from_str(&xml), false, 0);
        while let Ok(ev) = r.read_event() {
            match ev {
                Event::Start(e) if e.local_name().as_ref() == "cellXfs" => inside = true,
                Event::End(e) if e.local_name().as_ref() == "cellXfs" => break,
                Event::Start(e) | Event::Empty(e) if inside && e.local_name().as_ref() == "xf" => {
                    let id = attr(&e, "numFmtId").unwrap_or_default();
                    if own.get(&id).copied().unwrap_or_else(|| builtin(&id)) {
                        out.styles.insert(n.to_string());
                    }
                    n += 1;
                }
                Event::Eof => break,
                _ => {}
            }
        }
        for_each_tag(&pkg.read("xl/workbook.xml").unwrap_or_default(), "workbookPr", |e| {
            out.from_1904 = attr(e, "date1904").is_some_and(|v| v == "1" || v == "true");
        });
        out
    }
}

/// Что было в ячейке до правки: от этого зависит, как понимать новое значение
#[derive(Clone, Copy)]
enum Was {
    /// ничего
    New,
    Text,
    /// число: «5,2» — тоже число, а не текст
    Number,
    /// дата или время; `true` — книга считает дни с 1904 года
    Date(bool),
}

/// Значение для Excel, если это число; None — записать текстом
fn number_for(value: &str, was: Was) -> Option<String> {
    match was {
        Was::Text => None,
        Was::New => as_number(value).map(|_| value.to_string()),
        Was::Number => russian_number(value),
        Was::Date(from_1904) => date_serial(value, from_1904).map(|n| n.to_string()).or_else(|| russian_number(value)),
    }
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

/// Заголовки «умных таблиц» по листам. Excel сверяет их с описанием таблицы и, если поправить
/// только ячейку, считает файл повреждённым
pub fn table_titles(pkg: &Package) -> HashMap<String, HashSet<(usize, usize)>> {
    let mut out: HashMap<String, HashSet<(usize, usize)>> = HashMap::new();
    for (sheet, part) in sheet_parts(pkg) {
        let Some((dir, file)) = part.rsplit_once('/') else { continue };
        let Some(rels) = pkg.read(&format!("{dir}/_rels/{file}.rels")) else { continue };
        for_each_tag(&rels, "Relationship", |e| {
            let Some(target) = attr(e, "Target").filter(|t| t.contains("/tables/")) else { return };
            let Some(table) = target.rsplit('/').next().and_then(|n| pkg.read(&format!("xl/tables/{n}"))) else { return };
            for_each_tag(&table, "table", |e| {
                if attr(e, "headerRowCount").as_deref() == Some("0") {
                    return;
                }
                let area = attr(e, "ref").unwrap_or_default();
                let (a, b) = area.split_once(':').unwrap_or((&area, &area));
                if let (Some((row, c0)), Some((_, c1))) = (parse_ref(a), parse_ref(b)) {
                    out.entry(sheet.clone()).or_default().extend((c0..=c1).map(|c| (row, c)));
                }
            });
        });
    }
    out
}

fn for_each_tag(xml: &str, tag: &str, mut f: impl FnMut(&BytesStart)) {
    let mut r = Reader::from_str(xml);
    while let Ok(ev) = r.read_event() {
        match ev {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == tag => f(&e),
            Event::Eof => break,
            _ => {}
        }
    }
}

fn new_cell(p: &str, row: usize, col: usize, style: Option<&str>, value: &str, was: Was) -> String {
    let r = cell_ref(row, col);
    let s = style.map(|s| format!(" s=\"{s}\"")).unwrap_or_default();
    if value.is_empty() {
        return if style.is_some() { format!("<{p}c r=\"{r}\"{s}/>") } else { String::new() };
    }
    match number_for(value, was) {
        Some(n) => format!("<{p}c r=\"{r}\"{s}><{p}v>{n}</{p}v></{p}c>"),
        None => format!("<{p}c r=\"{r}\"{s} t=\"inlineStr\"><{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is></{p}c>", esc(value)),
    }
}

fn new_row(p: &str, row: usize, cells: &BTreeMap<usize, String>) -> String {
    let body: String = cells.iter().map(|(c, v)| new_cell(p, row, *c, None, v, Was::New)).collect();
    if body.is_empty() {
        return String::new();
    }
    format!("<{p}row r=\"{}\">{body}</{p}row>", row + 1)
}

/// Внести правки в XML листа. Ячейки, которых не касались, переписываются байт в байт.
pub fn patch_sheet(xml: &str, edits: &Edits, dates: &Dates) -> Result<String, String> {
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
                            let body: String = cells.iter().map(|(c, v)| new_cell(&p, row, *c, None, v, Was::New)).collect();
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
                    raw!(new_cell(&p, *row, c, None, &v, Was::New));
                }
                if let Some(v) = cells.remove(&col) {
                    let style = attr(e, "s");
                    let t = attr(e, "t").unwrap_or_default();
                    let date = style.as_ref().is_some_and(|s| dates.styles.contains(s));
                    let was = match t.as_str() {
                        "s" | "inlineStr" | "str" => Was::Text,
                        "" | "n" if date => Was::Date(dates.from_1904),
                        "" | "n" if !empty => Was::Number,
                        _ => Was::New,
                    };
                    raw!(new_cell(&p, *row, col, style.as_deref(), &v, was));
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
                    raw!(new_cell(&p, row, c, None, &v, Was::New));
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
    let dates = Dates::of(pkg);
    let mut replace = HashMap::new();
    for (name, e) in edits {
        if e.is_empty() {
            continue;
        }
        let part = parts.iter().find(|(n, _)| n == name).map(|(_, p)| p.clone()).ok_or(format!("Лист «{name}» не найден"))?;
        let xml = pkg.read(&part).ok_or(format!("Нет части {part}"))?;
        replace.insert(part, patch_sheet(&xml, e, &dates)?);
    }
    if replace.is_empty() {
        return Ok(pkg.bytes.clone());
    }
    if let Some(wb) = pkg.read("xl/workbook.xml") {
        replace.insert("xl/workbook.xml".into(), full_calc_on_load(&wb));
    }
    pkg.rewrite(&replace)
}

/// Значение ячейки как оно есть — для копий и конвертеров, где нельзя терять ни цифры, ни даты
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Text(String),
    Num(f64),
    /// дата или дата со временем: дни по календарю Excel
    Date(f64),
    /// время суток или длительность, в днях
    Time(f64),
}

impl Cell {
    /// Текст, набранный руками или взятый из CSV: «12» — число, «0603» — текст
    pub fn parse(s: &str) -> Self {
        let s = s.trim();
        as_number(s).map(Cell::Num).unwrap_or_else(|| Cell::Text(s.to_string()))
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Cell::Text(s) if s.is_empty())
    }

    /// Точный текст: числа со всеми знаками
    pub fn text(&self) -> String {
        match self {
            Cell::Text(s) => s.clone(),
            Cell::Num(n) => n.to_string(),
            Cell::Date(d) => {
                let days = chrono::Days::new(d.trunc() as u64 + (*d < 60.0) as u64);
                let day = chrono::NaiveDate::from_ymd_opt(1899, 12, 30).and_then(|z| z.checked_add_days(days)).map(|d| d.format("%d.%m.%Y").to_string());
                let time = if d.fract() > 0.0 { format!(" {}", Cell::Time(d.fract()).text()) } else { String::new() };
                day.unwrap_or_default() + &time
            }
            Cell::Time(t) => {
                let s = (t * 86400.0).round() as u64;
                let sec = if s % 60 > 0 { format!(":{:02}", s % 60) } else { String::new() };
                format!("{:02}:{:02}{sec}", s / 3600, s / 60 % 60)
            }
        }
    }

    fn xml(&self, row: usize, col: usize) -> String {
        // номера стилей — из styles.xml ниже: 1 — жирный, 2 — дата, 3 — дата и время, 4 — время
        let num = |style: usize, n: f64| format!("<c r=\"{}\" s=\"{style}\"><v>{n}</v></c>", cell_ref(row, col));
        match self {
            Cell::Text(s) => new_cell("", row, col, if row == 0 { Some("1") } else { None }, s, Was::Text),
            Cell::Num(n) => num((row == 0) as usize, *n),
            Cell::Date(d) => num(if d.fract() > 0.0 { 3 } else { 2 }, *d),
            Cell::Time(t) => num(4, *t),
        }
    }
}

/// Новый .xlsx из текста, набранного руками или взятого из CSV
pub fn create(sheets: &[(String, Vec<Vec<String>>)]) -> Result<Vec<u8>, String> {
    let cells = |rows: &Vec<Vec<String>>| rows.iter().map(|r| r.iter().map(|s| Cell::parse(s)).collect()).collect();
    create_cells(&sheets.iter().map(|(n, rows)| (n.clone(), cells(rows))).collect::<Vec<_>>())
}

/// Новый .xlsx из таблиц. Первая строка каждого листа — жирная (заголовки)
pub fn create_cells(sheets: &[(String, Vec<Vec<Cell>>)]) -> Result<Vec<u8>, String> {
    let sheets: Vec<(String, Vec<Vec<Cell>>)> = if sheets.is_empty() { vec![("Лист1".into(), Vec::new())] } else { sheets.to_vec() };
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
                let w = rows.iter().take(300).filter_map(|r| r.get(c)).map(|v| v.text().chars().count()).max().unwrap_or(8).clamp(6, 60) as f32 * 1.15 + 2.0;
                cols += &format!("<col min=\"{0}\" max=\"{0}\" width=\"{w:.1}\" customWidth=\"1\"/>", c + 1);
            }
            cols += "</cols>";
        }
        let mut data = String::new();
        for (ri, row) in rows.iter().enumerate() {
            let mut cells = String::new();
            for (ci, v) in row.iter().enumerate() {
                if !v.is_empty() {
                    cells += &v.xml(ri, ci);
                }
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
        ("xl/styles.xml", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font></fonts><fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"5\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/><xf numFmtId=\"14\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/><xf numFmtId=\"22\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/><xf numFmtId=\"46\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>".into()),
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

    /// Поправил количество или дату — формулы и фильтры Excel по-прежнему видят число и дату
    #[test]
    fn numbers_and_dates_stay_themselves() {
        let styles = r#"<styleSheet><numFmts><numFmt numFmtId="170" formatCode="[$-419]d\ mmm;@"/><numFmt numFmtId="171" formatCode="0.0&quot; m&quot;"/></numFmts><cellStyleXfs><xf numFmtId="14"/></cellStyleXfs><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="170"/><xf numFmtId="171"/><xf numFmtId="20"/></cellXfs></styleSheet>"#;
        let pkg = |wb: &str| Package { bytes: crate::ooxml::build(&[("xl/styles.xml", styles.into()), ("xl/workbook.xml", wb.into())]).unwrap() };
        let dates = Dates::of(&pkg("<workbook/>"));
        assert_eq!(dates.styles, ["1", "2", "4"].iter().map(|s| s.to_string()).collect());
        let cell = |old: &str, new: &str, dates: &Dates| {
            let mut e = Edits::new();
            e.entry(0).or_default().insert(0, new.into());
            let xml = patch_sheet(&format!("<worksheet><sheetData><row r=\"1\">{old}</row></sheetData></worksheet>"), &e, dates).unwrap();
            let value = |tag: &str| xml.split_once(&format!("<{tag}")).and_then(|x| x.1.split_once('>')).and_then(|x| x.1.split_once('<')).map(|x| x.0.to_string());
            value("v").map(|v| format!("={v}")).or(value("t ")).unwrap_or_default()
        };
        let (num, date, time) = (r#"<c r="A1" s="3"><v>4</v></c>"#, r#"<c r="A1" s="1"><v>46377</v></c>"#, r#"<c r="A1" s="4"><v>0.5</v></c>"#);
        assert_eq!(cell(num, "5,2", &dates), "=5.2");
        assert_eq!(cell(num, "1 200,50", &dates), "=1200.50");
        assert_eq!(cell(num, "10k", &dates), "10k");
        assert_eq!(cell(r#"<c r="A1" t="s"><v>0</v></c>"#, "4,7", &dates), "4,7", "в текстовой ячейке это номинал");
        assert_eq!(cell("", "4,7", &dates), "4,7", "в новой — тоже");
        for s in ["25.12.2026", "25.12.26", "25/12/2026", "2026-12-25"] {
            assert_eq!(cell(date, s, &dates), "=46381", "{s}");
        }
        assert_eq!(cell(r#"<c r="A1" s="2"/>"#, "25.12.2026 12:00", &dates), "=46381.5", "пустая ячейка с форматом даты");
        assert_eq!(cell(time, "18:00", &dates), "=0.75");
        assert_eq!(cell(date, "не позже пятницы", &dates), "не позже пятницы");
        assert_eq!(cell(date, "31.02.2026", &dates), "31.02.2026");
        assert_eq!(cell(date, "25.12.2026", &Dates::of(&pkg(r#"<workbook><workbookPr date1904="1"/></workbook>"#))), "=44919");
        assert_eq!((day_serial(1899, 12, 31), day_serial(1900, 3, 1), day_serial(1800, 1, 1)), (Some(0.0), Some(61.0), None));
    }

    #[test]
    fn finds_titles_of_smart_tables() {
        let rel = |t: &str| format!(r#"<Relationships><Relationship Id="rId1" Type="t" Target="{t}"/></Relationships>"#);
        let bytes = crate::ooxml::build(&[
            ("xl/workbook.xml", r#"<workbook><sheets><sheet name="Детали" sheetId="1" r:id="rId1"/></sheets></workbook>"#.into()),
            ("xl/_rels/workbook.xml.rels", rel("worksheets/sheet1.xml")),
            ("xl/worksheets/sheet1.xml", "<worksheet/>".into()),
            ("xl/worksheets/_rels/sheet1.xml.rels", rel("../tables/table1.xml")),
            ("xl/tables/table1.xml", r#"<table id="1" ref="B3:D9"><tableColumns count="3"/></table>"#.into()),
        ])
        .unwrap();
        let t = table_titles(&Package { bytes });
        assert_eq!(t["Детали"], [(2, 1), (2, 2), (2, 3)].into_iter().collect());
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
        let out = patch_sheet(xml, &e, &Dates::default()).unwrap();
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
    /// Правим по ячейке в таблицах из списка VERSTAK_TEST_XLSX_LIST (сами файлы только читаем): меняется ровно она,
    /// число остаётся числом, дата — датой, а остальные части файла — байт в байт
    #[test]
    #[ignore]
    fn edits_touch_one_cell() {
        use super::Cell;
        use crate::{office, ooxml::Package};
        let list = std::fs::read_to_string(std::env::var("VERSTAK_TEST_XLSX_LIST").unwrap()).unwrap();
        let tmp = std::env::temp_dir().join(format!("verstak_cells_{}.xlsx", std::process::id()));
        let (mut books, mut edits) = (0, [0; 4]);
        for path in list.lines().map(std::path::Path::new) {
            let (Ok(pkg), Ok(before), Ok(shown)) = (Package::open(path), office::load_typed(path), office::load_table(path)) else { continue };
            books += 1;
            let sheets: Vec<String> = super::sheet_parts(&pkg).into_iter().map(|p| p.1).collect();
            for (s, (name, rows)) in before.iter().enumerate() {
                let locked = |at: &(usize, usize)| shown[s].formulas.contains(at) || shown[s].titles.contains(at);
                let cells: Vec<(usize, usize)> =
                    rows.iter().enumerate().flat_map(|(r, row)| row.iter().enumerate().filter(|c| !c.1.is_empty()).map(move |c| (r, c.0))).filter(|at| !locked(at)).collect();
                for &(r, c) in cells.iter().step_by((cells.len() / 12).max(1)) {
                    let day = super::day_serial(2026, 12, 16).unwrap();
                    let (kind, value, want) = match &rows[r][c] {
                        Cell::Text(t) => (0, format!("{t} & <я>"), Cell::Text(format!("{t} & <я>"))),
                        Cell::Num(_) => (1, "5,25".into(), Cell::Num(5.25)),
                        Cell::Date(_) => (2, "16.12.2026".into(), Cell::Date(day)),
                        Cell::Time(_) => (3, "12:00".into(), Cell::Time(0.5)),
                    };
                    let mut e = super::Edits::new();
                    e.entry(r).or_default().insert(c, value);
                    let out = Package { bytes: super::apply(&pkg, &[(name.clone(), e)]).unwrap() };
                    std::fs::write(&tmp, &out.bytes).unwrap();
                    let mut expect = before.clone();
                    expect[s].1[r][c] = want;
                    assert!(office::load_typed(&tmp).unwrap() == expect, "книга {books}, лист {s}, ячейка {}", super::cell_ref(r, c));
                    let part = |p: &Package, i: usize| {
                        use std::io::Read;
                        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&p.bytes)).unwrap();
                        let mut f = z.by_index(i).unwrap();
                        let mut data = Vec::new();
                        f.read_to_end(&mut data).unwrap();
                        (f.name().unwrap().to_string(), data)
                    };
                    let n = zip::ZipArchive::new(std::io::Cursor::new(&pkg.bytes)).unwrap().len();
                    assert_eq!(zip::ZipArchive::new(std::io::Cursor::new(&out.bytes)).unwrap().len(), n);
                    for i in 0..n {
                        let (was, now) = (part(&pkg, i), part(&out, i));
                        assert_eq!(was.0, now.0);
                        assert!(was.1 == now.1 || was.0 == "xl/workbook.xml" || sheets.contains(&was.0), "книга {books}: изменилась часть {}", was.0);
                    }
                    edits[kind] += 1;
                }
            }
        }
        let _ = std::fs::remove_file(&tmp);
        println!("книг {books}, правок: текст {}, числа {}, даты {}, время {}", edits[0], edits[1], edits[2], edits[3]);
    }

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
