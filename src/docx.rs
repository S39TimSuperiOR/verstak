//! Правка .docx: текст абзацев и ячеек таблиц, новые и удалённые абзацы.
//! Меняются только тронутые куски word/document.xml — оформление, картинки, колонтитулы остаются.

use crate::ooxml::{esc, Package};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::HashMap;

#[derive(Debug, Clone)]
struct Run {
    start: usize,
    end: usize,
    rpr: String,
    text: String,
    /// начало родительского элемента (абзац или ссылка/вставка) — сливать можно только соседей
    parent: usize,
    /// картинка, поле, сноска, удалённый текст — такой фрагмент не трогаем
    object: bool,
}

#[derive(Debug, Clone)]
pub struct Para {
    start: usize,
    end: usize,
    open_tag: String,
    ppr: String,
    runs: Vec<Run>,
    pub level: u8,
    pub list: bool,
    pub orig: String,
    pub text: String,
    /// можно править (нет картинок и полей)
    pub editable: bool,
    pub deleted: bool,
}

#[derive(Debug, Clone)]
pub struct Cell {
    content_start: usize,
    content_end: usize,
    ppr: String,
    rpr: String,
    pub orig: String,
    pub text: String,
    pub editable: bool,
}

#[derive(Debug, Clone)]
pub enum Item {
    /// индекс в `paras`
    Para(usize),
    /// строки → индексы в `cells`
    Table(Vec<Vec<usize>>),
    /// новый абзац; вставляется в позицию `at` документа
    New { at: usize, ppr: String, rpr: String, text: String, list: bool },
}

pub struct Model {
    pub paras: Vec<Para>,
    pub cells: Vec<Cell>,
    pub items: Vec<Item>,
    /// куда вставлять абзацы «в конец» (перед sectPr тела)
    body_end: usize,
    prefix: String,
}

const OBJECTS: &[&str] = &[
    "drawing", "pict", "object", "fldChar", "instrText", "footnoteReference", "endnoteReference", "delText", "commentReference", "sym", "ruby", "AlternateContent",
];

fn attr(e: &BytesStart, local: &str) -> Option<String> {
    e.attributes().flatten().find(|a| a.key.local_name().as_ref() == local).map(|a| a.value.to_string())
}

fn strip_sect(ppr: &str) -> String {
    match (ppr.find("<w:sectPr"), ppr.rfind("</w:sectPr>")) {
        (Some(a), Some(b)) if b > a => {
            let s = format!("{}{}", &ppr[..a], &ppr[b + "</w:sectPr>".len()..]);
            if s == "<w:pPr></w:pPr>" {
                String::new()
            } else {
                s
            }
        }
        _ => ppr.to_string(),
    }
}

impl Model {
    pub fn parse(xml: &str, heads: &HashMap<String, u8>) -> Model {
        let mut m = Model { paras: Vec::new(), cells: Vec::new(), items: Vec::new(), body_end: xml.rfind("</w:body>").unwrap_or(xml.len()), prefix: "w:".into() };
        let mut r = Reader::from_str(xml);
        let mut stack: Vec<(String, usize)> = Vec::new(); // (локальное имя, начало)
        let mut tbl_depth = 0usize;
        // текущий абзац
        let mut para: Option<Para> = None;
        let mut run: Option<Run> = None;
        let mut rpr_start: Option<usize> = None;
        let mut ppr_start: Option<usize> = None;
        let mut in_t = false;
        // текущая таблица верхнего уровня и ячейка
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut cell: Option<Cell> = None;
        let mut cell_paras: Vec<String> = Vec::new();
        let mut cell_bad = false;
        let mut pos = 0usize;
        while let Ok(ev) = r.read_event() {
            let end = r.buffer_position() as usize;
            let start = pos;
            pos = end;
            let mut close_p = false;
            match &ev {
                Event::Start(e) | Event::Empty(e) => {
                    let empty = matches!(ev, Event::Empty(_));
                    let name = e.local_name().as_ref().to_string();
                    if name == "body" {
                        let q = e.name().as_ref().to_string();
                        m.prefix = q.strip_suffix("body").unwrap_or("w:").to_string();
                    }
                    if name == "sectPr" && tbl_depth == 0 && para.is_none() && stack.last().map(|s| s.0 == "body").unwrap_or(false) {
                        m.body_end = start;
                    }
                    if OBJECTS.contains(&name.as_str()) {
                        if let Some(rn) = run.as_mut() {
                            rn.object = true;
                        } else if let Some(p) = para.as_mut() {
                            // объект вне фрагмента (например, поле в абзаце)
                            if name != "sym" {
                                p.editable = false;
                            }
                        }
                        cell_bad |= tbl_depth > 0;
                    }
                    match name.as_str() {
                        "tbl" if !empty => {
                            tbl_depth += 1;
                            if tbl_depth == 1 {
                                rows.clear();
                            } else {
                                cell_bad = true;
                            }
                        }
                        "tr" if tbl_depth == 1 && !empty => rows.push(Vec::new()),
                        "tc" if tbl_depth == 1 && !empty => {
                            cell = Some(Cell { content_start: end, content_end: end, ppr: String::new(), rpr: String::new(), orig: String::new(), text: String::new(), editable: true });
                            cell_paras.clear();
                            cell_bad = false;
                        }
                        "tcPr" if tbl_depth == 1 && empty => {
                            if let Some(c) = cell.as_mut() {
                                c.content_start = end;
                            }
                        }
                        "p" => {
                            let raw = &xml[start..end];
                            let open_tag = if empty { format!("{}>", raw.trim_end_matches("/>").trim_end()) } else { raw.to_string() };
                            para = Some(Para {
                                start,
                                end,
                                open_tag,
                                ppr: String::new(),
                                runs: Vec::new(),
                                level: 0,
                                list: false,
                                orig: String::new(),
                                text: String::new(),
                                editable: true,
                                deleted: false,
                            });
                        }
                        "pPr" if para.is_some() && run.is_none() => {
                            if empty {
                                if let Some(p) = para.as_mut() {
                                    p.ppr = xml[start..end].to_string();
                                }
                            } else {
                                ppr_start = Some(start);
                            }
                        }
                        "pStyle" if ppr_start.is_some() => {
                            if let Some(p) = para.as_mut() {
                                match attr(e, "val").and_then(|v| heads.get(&v).copied()) {
                                    Some(crate::office::LIST_STYLE) => p.list = true,
                                    Some(l) => p.level = l,
                                    None => {}
                                }
                            }
                        }
                        "numPr" if ppr_start.is_some() => {
                            if let Some(p) = para.as_mut() {
                                p.list = true;
                            }
                        }
                        "r" if !empty && para.is_some() => {
                            let parent = stack.last().map(|s| s.1).unwrap_or(0);
                            run = Some(Run { start, end, rpr: String::new(), text: String::new(), parent, object: false });
                        }
                        "rPr" if run.is_some() => {
                            if empty {
                                if let Some(rn) = run.as_mut() {
                                    rn.rpr = xml[start..end].to_string();
                                }
                            } else {
                                rpr_start = Some(start);
                            }
                        }
                        "t" if run.is_some() && !empty => in_t = true,
                        "tab" if run.is_some() && rpr_start.is_none() => {
                            if let Some(rn) = run.as_mut() {
                                rn.text.push('\t')
                            }
                        }
                        "br" | "cr" if run.is_some() => {
                            if let Some(rn) = run.as_mut() {
                                rn.text.push('\n')
                            }
                        }
                        _ => {}
                    }
                    if !empty {
                        stack.push((name, start));
                    } else if name == "p" {
                        close_p = true;
                    }
                }
                Event::Text(t) if in_t => {
                    if let Some(rn) = run.as_mut() {
                        rn.text.push_str(&t.xml10_content());
                    }
                }
                Event::GeneralRef(g) if in_t => {
                    if let Some(rn) = run.as_mut() {
                        match g.resolve_char_ref() {
                            Ok(Some(c)) => rn.text.push(c),
                            _ => rn.text.push_str(crate::office::entity(&g.clone().into_inner())),
                        }
                    }
                }
                Event::End(e) => {
                    let name = e.local_name().as_ref().to_string();
                    stack.pop();
                    match name.as_str() {
                        "t" => in_t = false,
                        "rPr" => {
                            if let (Some(s), Some(rn)) = (rpr_start.take(), run.as_mut()) {
                                rn.rpr = xml[s..end].to_string();
                            }
                        }
                        "pPr" => {
                            if let (Some(s), Some(p)) = (ppr_start.take(), para.as_mut()) {
                                p.ppr = xml[s..end].to_string();
                            }
                        }
                        "tcPr" if tbl_depth == 1 => {
                            if let Some(c) = cell.as_mut() {
                                c.content_start = end;
                            }
                        }
                        "r" => {
                            if let (Some(mut rn), Some(p)) = (run.take(), para.as_mut()) {
                                rn.end = end;
                                p.runs.push(rn);
                            }
                        }
                        "p" => close_p = true,
                        "tc" if tbl_depth == 1 => {
                            if let Some(mut c) = cell.take() {
                                c.content_end = start;
                                c.orig = cell_paras.join("\n");
                                c.text = c.orig.clone();
                                c.editable = !cell_bad;
                                if let Some(row) = rows.last_mut() {
                                    row.push(m.cells.len());
                                }
                                m.cells.push(c);
                            }
                        }
                        "tbl" => {
                            tbl_depth = tbl_depth.saturating_sub(1);
                            if tbl_depth == 0 {
                                m.items.push(Item::Table(std::mem::take(&mut rows)));
                            }
                        }
                        _ => {}
                    }
                }
                Event::Eof => break,
                _ => {}
            }
            if close_p {
                if let Some(mut p) = para.take() {
                    p.end = end;
                    p.orig = p.runs.iter().map(|r| r.text.as_str()).collect();
                    p.text = p.orig.clone();
                    if tbl_depth == 0 {
                        m.items.push(Item::Para(m.paras.len()));
                        m.paras.push(p);
                    } else if tbl_depth == 1 {
                        if let Some(c) = cell.as_mut() {
                            if cell_paras.is_empty() {
                                c.ppr = p.ppr.clone();
                                c.rpr = p.runs.first().map(|r| r.rpr.clone()).unwrap_or_default();
                            }
                            if !p.editable || p.runs.iter().any(|r| r.object) {
                                cell_bad = true;
                            }
                        }
                        cell_paras.push(p.orig);
                    } else {
                        cell_bad = true;
                    }
                }
            }
        }
        // в абзаце с картинкой/полем текст правим только в Word — иначе можно потерять объект
        for p in &mut m.paras {
            if p.runs.iter().any(|r| r.object) {
                p.editable = false;
            }
        }
        m
    }

    pub fn load(path: &std::path::Path) -> Result<(Package, Model), String> {
        let pkg = Package::open(path)?;
        let xml = pkg.read("word/document.xml").ok_or("Это не документ Word (.docx)")?;
        let heads = pkg.read("word/styles.xml").map(|s| crate::office::heading_styles(&s)).unwrap_or_default();
        Ok((pkg, Model::parse(&xml, &heads)))
    }

    pub fn dirty(&self) -> bool {
        self.paras.iter().any(|p| p.deleted || p.text != p.orig)
            || self.cells.iter().any(|c| c.text != c.orig)
            || self.items.iter().any(|i| matches!(i, Item::New { .. }))
    }

    /// Новый абзац после элемента `idx` списка `items`
    pub fn insert_after(&mut self, idx: usize) {
        let (at, ppr, rpr, list) = match self.items.get(idx) {
            Some(Item::Para(i)) => {
                let p = &self.paras[*i];
                // после заголовка — обычный абзац, после пункта списка — пункт списка
                let ppr = if p.level > 0 { String::new() } else { strip_sect(&p.ppr) };
                // оформление символов переносим, только если весь абзац оформлен одинаково
                let texts: Vec<&Run> = p.runs.iter().filter(|r| !r.object && !r.text.is_empty()).collect();
                let uniform = texts.windows(2).all(|w| w[0].rpr == w[1].rpr);
                let rpr = if p.level > 0 || !uniform { String::new() } else { texts.first().map(|r| r.rpr.clone()).unwrap_or_default() };
                (p.end, ppr, rpr, p.list && p.level == 0)
            }
            Some(Item::New { at, ppr, rpr, list, .. }) => (*at, ppr.clone(), rpr.clone(), *list),
            _ => (self.body_end, String::new(), String::new(), false),
        };
        let item = Item::New { at, ppr, rpr, text: String::new(), list };
        let pos = (idx + 1).min(self.items.len());
        self.items.insert(pos, item);
    }

    /// Можно ли удалить абзац (в нём не хранится разрыв раздела)
    pub fn can_delete(&self, idx: usize) -> bool {
        match self.items.get(idx) {
            Some(Item::Para(i)) => !self.paras[*i].ppr.contains("sectPr") && self.paras[*i].editable,
            Some(Item::New { .. }) => true,
            _ => false,
        }
    }

    pub fn delete(&mut self, idx: usize) {
        match self.items.get(idx) {
            Some(Item::Para(i)) => {
                let i = *i;
                self.paras[i].deleted = true;
            }
            Some(Item::New { .. }) => {
                self.items.remove(idx);
            }
            _ => {}
        }
    }

    fn run_xml(&self, rpr: &str, text: &str) -> String {
        let p = &self.prefix;
        let mut body = String::new();
        let mut cur = String::new();
        let flush = |cur: &mut String, body: &mut String| {
            if !cur.is_empty() {
                body.push_str(&format!("<{p}t xml:space=\"preserve\">{}</{p}t>", esc(cur)));
                cur.clear();
            }
        };
        for ch in text.chars() {
            match ch {
                '\n' => {
                    flush(&mut cur, &mut body);
                    body.push_str(&format!("<{p}br/>"));
                }
                '\t' => {
                    flush(&mut cur, &mut body);
                    body.push_str(&format!("<{p}tab/>"));
                }
                '\r' => {}
                c => cur.push(c),
            }
        }
        flush(&mut cur, &mut body);
        if body.is_empty() {
            return String::new();
        }
        format!("<{p}r>{rpr}{body}</{p}r>")
    }

    /// Замены для изменённого абзаца: (начало, конец, новый XML)
    fn para_patch(&self, para: &Para) -> Vec<(usize, usize, String)> {
        if para.deleted {
            return vec![(para.start, para.end, String::new())];
        }
        if para.text == para.orig {
            return Vec::new();
        }
        let p = &self.prefix;
        let whole = |rpr: &str| (para.start, para.end, format!("{}{}{}</{p}p>", para.open_tag, para.ppr, self.run_xml(rpr, &para.text)));
        if para.runs.is_empty() {
            return vec![whole("")];
        }
        let old: Vec<char> = para.orig.chars().collect();
        let new: Vec<char> = para.text.chars().collect();
        let mut pre = 0;
        while pre < old.len() && pre < new.len() && old[pre] == new[pre] {
            pre += 1;
        }
        let mut suf = 0;
        while suf < old.len() - pre && suf < new.len() - pre && old[old.len() - 1 - suf] == new[new.len() - 1 - suf] {
            suf += 1;
        }
        let (a, b) = (pre, old.len() - suf);
        // границы фрагментов в символах
        let mut bounds = Vec::new();
        let mut acc = 0;
        for r in &para.runs {
            let n = r.text.chars().count();
            bounds.push((acc, acc + n));
            acc += n;
        }
        let touched: Vec<usize> = if a == b {
            // чистая вставка — к фрагменту, где стоит курсор (текстовому)
            let i = (0..para.runs.len())
                .find(|&i| !para.runs[i].object && bounds[i].0 < a && a <= bounds[i].1)
                .or_else(|| (0..para.runs.len()).find(|&i| !para.runs[i].object && bounds[i].0 <= a && a <= bounds[i].1))
                .or_else(|| (0..para.runs.len()).find(|&i| !para.runs[i].object));
            i.into_iter().collect()
        } else {
            (0..para.runs.len()).filter(|&i| bounds[i].0 < b && bounds[i].1 > a).collect()
        };
        let (Some(&f), Some(&l)) = (touched.first(), touched.last()) else { return vec![whole("")] };
        let same_parent = (f..=l).all(|i| para.runs[i].parent == para.runs[f].parent && !para.runs[i].object);
        if !same_parent {
            return vec![whole(&para.runs[f].rpr)];
        }
        let seg_old_start = bounds[f].0;
        let seg_old_end = bounds[l].1;
        let new_seg: String = new[seg_old_start..new.len() - (old.len() - seg_old_end)].iter().collect();
        vec![(para.runs[f].start, para.runs[l].end, self.run_xml(&para.runs[f].rpr, &new_seg))]
    }

    fn cell_patch(&self, c: &Cell) -> Option<(usize, usize, String)> {
        if c.text == c.orig || !c.editable {
            return None;
        }
        let p = &self.prefix;
        let mut xml = String::new();
        for line in c.text.split('\n') {
            xml.push_str(&format!("<{p}p>{}{}</{p}p>", c.ppr, self.run_xml(&c.rpr, line)));
        }
        Some((c.content_start, c.content_end, xml))
    }

    /// Новый document.xml
    pub fn render(&self, xml: &str) -> String {
        let mut patches: Vec<(usize, usize, String)> = Vec::new();
        for para in &self.paras {
            if para.editable || para.deleted {
                patches.extend(self.para_patch(para));
            }
        }
        for c in &self.cells {
            patches.extend(self.cell_patch(c));
        }
        // вставки: в одной точке — в порядке появления
        let mut inserts: Vec<(usize, String)> = Vec::new();
        for it in &self.items {
            if let Item::New { at, ppr, rpr, text, .. } = it {
                let p = &self.prefix;
                let x = format!("<{p}p>{ppr}{}</{p}p>", self.run_xml(rpr, text));
                match inserts.iter_mut().find(|(a, _)| a == at) {
                    Some((_, s)) => s.push_str(&x),
                    None => inserts.push((*at, x)),
                }
            }
        }
        for (at, x) in inserts {
            patches.push((at, at, x));
        }
        // применяем с конца, чтобы смещения не поехали; вставка в точке конца абзаца идёт после замены абзаца
        patches.sort_by(|x, y| y.0.cmp(&x.0).then(y.1.cmp(&x.1)));
        let mut out = xml.to_string();
        for (a, b, s) in patches {
            out.replace_range(a..b, &s);
        }
        out
    }

    pub fn save(&self, pkg: &Package) -> Result<Vec<u8>, String> {
        let xml = pkg.read("word/document.xml").ok_or("нет word/document.xml")?;
        let new = self.render(&xml);
        // проверка: получившийся XML должен читаться
        let mut r = Reader::from_str(&new);
        loop {
            match r.read_event() {
                Ok(Event::Eof) => break,
                Err(e) => return Err(format!("внутренняя ошибка правки XML: {e} — файл не изменён")),
                _ => {}
            }
        }
        let mut rep = HashMap::new();
        rep.insert("word/document.xml".to_string(), new);
        pkg.rewrite(&rep)
    }
}

/// Новый пустой документ Word со стилями заголовков
pub fn create(title: &str) -> Result<Vec<u8>, String> {
    let w = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let doc = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document {w}><w:body><w:p><w:pPr><w:pStyle w:val=\"Title\"/></w:pPr><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p><w:p/><w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"850\" w:bottom=\"1134\" w:left=\"1701\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>",
        esc(title)
    );
    let style = |id: &str, name: &str, size: u32, bold: bool, before: u32| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before=\"{before}\" w:after=\"120\"/></w:pPr><w:rPr>{}<w:sz w:val=\"{size}\"/></w:rPr></w:style>",
            if bold { "<w:b/>" } else { "" }
        )
    };
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles {w}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"24\"/><w:lang w:val=\"ru-RU\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>{}{}{}{}</w:styles>",
        style("Title", "Title", 44, true, 0),
        style("Heading1", "heading 1", 32, true, 240),
        style("Heading2", "heading 2", 28, true, 200),
        style("Heading3", "heading 3", 24, true, 160),
    );
    crate::ooxml::build(&[
        ("[Content_Types].xml", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>".into()),
        ("_rels/.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>".into()),
        ("word/_rels/document.xml.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>".into()),
        ("word/document.xml", doc),
        ("word/styles.xml", styles),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0"?><w:document xmlns:w="w"><w:body><w:p w14:paraId="1"><w:pPr><w:pStyle w:val="H"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>Заголовок</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">Питание </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>220 В</w:t></w:r><w:bookmarkStart w:id="0"/><w:r><w:t xml:space="preserve"> и связь</w:t></w:r></w:p><w:p><w:r><w:drawing>IMG</w:drawing></w:r></w:p><w:tbl><w:tr><w:tc><w:tcPr><w:tcW w:w="1"/></w:tcPr><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>R1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>10к</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:pPr><w:sectPr><w:pgSz/></w:sectPr></w:pPr></w:p><w:sectPr><w:pgSz/></w:sectPr></w:body></w:document>"#;

    fn model() -> Model {
        let mut h = HashMap::new();
        h.insert("H".to_string(), 1u8);
        Model::parse(XML, &h)
    }

    #[test]
    fn parse_structure() {
        let m = model();
        assert_eq!(m.paras.len(), 4);
        assert_eq!(m.paras[0].level, 1);
        assert_eq!(m.paras[1].orig, "Питание 220 В и связь");
        assert!(!m.paras[2].editable, "картинка");
        assert_eq!(m.cells.len(), 2);
        assert_eq!(m.cells[0].orig, "R1");
        assert!(!m.dirty());
        assert!(!m.can_delete(4), "абзац с разрывом раздела");
        assert_eq!(&XML[m.body_end..m.body_end + 9], "<w:sectPr");
    }

    #[test]
    fn edit_inside_one_run_keeps_others() {
        let mut m = model();
        m.paras[1].text = "Питание 12 В и связь".into();
        let out = m.render(XML);
        assert!(out.contains(r#"<w:r><w:t xml:space="preserve">Питание </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">12 В</w:t></w:r><w:bookmarkStart w:id="0"/>"#), "{out}");
        assert!(out.contains("<w:drawing>IMG</w:drawing>"));
    }

    #[test]
    fn edit_across_runs_and_cells_and_inserts() {
        let mut m = model();
        m.paras[1].text = "Питание от сети".into();
        m.cells[0].text = "R1\nR2".into();
        m.insert_after(0);
        if let Item::New { text, .. } = &mut m.items[1] {
            *text = "Новый & абзац".into();
        }
        m.insert_after(m.items.len() - 1);
        if let Some(Item::New { text, .. }) = m.items.last_mut() {
            *text = "в конце".into();
        }
        assert!(m.dirty());
        let out = m.render(XML);
        assert!(out.contains(r#"<w:r><w:t xml:space="preserve">Питание </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">от сети</w:t></w:r></w:p>"#), "{out}");
        assert!(out.contains(r#"Заголовок</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">Новый &amp; абзац</w:t></w:r></w:p>"#), "после заголовка — обычный абзац: {out}");
        assert!(out.contains(r#"<w:tcPr><w:tcW w:w="1"/></w:tcPr><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t xml:space="preserve">R1</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t xml:space="preserve">R2</w:t></w:r></w:p></w:tc>"#), "{out}");
        assert!(out.contains(r#"в конце</w:t></w:r></w:p><w:sectPr>"#), "{out}");
        quick_xml::Reader::from_str(&out);
    }

    #[test]
    fn delete_and_newlines() {
        let mut m = model();
        m.delete(0);
        m.paras[1].text = "Питание 220 В\nи связь\tтаб".into();
        let out = m.render(XML);
        assert!(!out.contains("Заголовок"));
        assert!(out.contains(r#"<w:t xml:space="preserve"> и связь</w:t>"#) || out.contains("<w:br/>"), "{out}");
        assert!(out.contains("<w:br/>") && out.contains("<w:tab/>"), "{out}");
    }

    #[test]
    fn create_and_edit_real_file() {
        let d = std::env::temp_dir().join(format!("verstak_docx_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("new.docx");
        std::fs::write(&p, create("Паспорт & ТУ").unwrap()).unwrap();
        let blocks = crate::office::load_docx(&p).unwrap();
        assert!(matches!(&blocks[0], crate::office::Block::Para { level: 1, .. }), "{blocks:?}");
        let (pkg, mut m) = Model::load(&p).unwrap();
        m.paras[1].text = "Первый абзац".into();
        m.insert_after(1);
        if let Item::New { text, .. } = &mut m.items[2] {
            *text = "Второй".into();
        }
        std::fs::write(&p, m.save(&pkg).unwrap()).unwrap();
        let t = crate::office::extract_text(&p).unwrap();
        assert_eq!(t, "Паспорт & ТУ\nПервый абзац\nВторой\n");
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod real_files {
    #[test]
    #[ignore]
    fn edit_real_docx() {
        let p = std::path::PathBuf::from(std::env::var("VERSTAK_TEST_DOCX").unwrap());
        let (pkg, mut m) = super::Model::load(&p).unwrap();
        // абзац со смешанным оформлением: меняем только жирную часть
        let i = m.paras.iter().position(|p| p.orig.contains("220 В / 12 В")).unwrap();
        m.paras[i].text = m.paras[i].text.replace("220 В / 12 В", "230 В / 24 В");
        let c = m.cells.iter().position(|c| c.orig == "до 6 Вт").unwrap();
        m.cells[c].text = "до 8 Вт".into();
        let item = m.items.iter().position(|it| matches!(it, super::Item::Para(x) if *x == i)).unwrap();
        m.insert_after(item);
        if let super::Item::New { text, .. } = &mut m.items[item + 1] {
            *text = "Добавлено в Верстаке".into();
        }
        std::fs::write(p.with_file_name("edited.docx"), m.save(&pkg).unwrap()).unwrap();
    }
}
