//! Правка .docx: текст абзацев и ячеек таблиц, новые и удалённые абзацы.
//! Меняются только тронутые куски word/document.xml — оформление, картинки, колонтитулы остаются.

use crate::ooxml::{esc, Package};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::HashMap;
use std::ops::Range;

#[derive(Debug, Clone)]
struct Run {
    start: usize,
    end: usize,
    rpr: String,
    text: String,
    /// начало ссылки, если фрагмент внутри неё
    link: Option<usize>,
    /// картинка, поле, сноска, удалённый текст, разрыв страницы — такой фрагмент не трогаем
    object: bool,
}

#[derive(Debug, Clone)]
pub struct Para {
    start: usize,
    end: usize,
    /// где стоит `</w:p>`; у `<w:p/>` его нет
    tail: Option<usize>,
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
    paras: Vec<Para>,
    /// тексты абзацев, каждый с новой строки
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

/// Что внутри фрагмента мы умеем прочитать и записать обратно. Всё остальное делает его «объектом»
const TEXT: &[&str] = &["rPr", "t", "tab", "br", "cr", "lastRenderedPageBreak", "noBreakHyphen", "softHyphen"];

/// Отличия двух списков: какой кусок старого каким куском нового стал
fn diff<T: PartialEq>(old: &[T], new: &[T]) -> Vec<(Range<usize>, Range<usize>)> {
    let pre = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suf = old[pre..].iter().rev().zip(new[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (o, n) = (&old[pre..old.len() - suf], &new[pre..new.len() - suf]);
    if o.is_empty() && n.is_empty() {
        return Vec::new();
    }
    if o.is_empty() || n.is_empty() || o.len() * n.len() > 4_000_000 {
        return vec![(pre..pre + o.len(), pre..pre + n.len())];
    }
    // самая длинная общая часть; `lcs[i * w + j]` — её длина для хвостов o[i..] и n[j..]
    let w = n.len() + 1;
    let mut lcs = vec![0u32; (o.len() + 1) * w];
    for i in (0..o.len()).rev() {
        for j in (0..n.len()).rev() {
            lcs[i * w + j] = if o[i] == n[j] { lcs[(i + 1) * w + j + 1] + 1 } else { lcs[(i + 1) * w + j].max(lcs[i * w + j + 1]) };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j, mut a, mut b) = (0, 0, 0, 0); // a и b — где началось отличие
    loop {
        let end = i == o.len() && j == n.len();
        if end || (i < o.len() && j < n.len() && o[i] == n[j]) {
            if a < i || b < j {
                out.push((pre + a..pre + i, pre + b..pre + j));
            }
            if end {
                return out;
            }
            (i, j) = (i + 1, j + 1);
            (a, b) = (i, j);
        } else if j == n.len() || (i < o.len() && lcs[(i + 1) * w + j] > lcs[i * w + j + 1]) {
            i += 1;
        } else {
            j += 1;
        }
    }
}

/// Слова и отдельные знаки между ними
fn words(s: &str) -> Vec<&str> {
    let (mut out, mut from, mut word) = (Vec::new(), 0, false);
    for (i, c) in s.char_indices() {
        let was = std::mem::replace(&mut word, c.is_alphanumeric());
        if i > from && !(was && word) {
            out.push(&s[from..i]);
            from = i;
        }
    }
    if from < s.len() {
        out.push(&s[from..]);
    }
    out
}

/// Правки текста: байты [начало, конец) старого → новый текст. Сравниваем по словам: правка первого
/// и последнего слова не задевает то, что между ними
fn hunks(old: &str, new: &str) -> Vec<(usize, usize, String)> {
    let (o, n) = (words(old), words(new));
    let at = |v: &[&str], i: usize| v[..i].iter().map(|s| s.len()).sum::<usize>();
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| a.zip(b).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum::<usize>();
    diff(&o, &n)
        .into_iter()
        .map(|(a, b)| {
            let (from, was, now) = (at(&o, a.start), o[a].concat(), n[b].concat());
            let pre = same(&mut was.chars(), &mut now.chars());
            let suf = same(&mut was[pre..].chars().rev(), &mut now[pre..].chars().rev());
            (from + pre, from + was.len() - suf, now[pre..now.len() - suf].to_string())
        })
        .collect()
}

fn attr(e: &BytesStart, local: &str) -> Option<String> {
    e.attributes().flatten().find(|a| a.key.local_name().as_ref() == local).map(|a| a.value.to_string())
}

/// Имена всех элементов, кроме тех, что внутри `skip`
#[cfg(test)]
fn for_names(xml: &str, skip: &[&str], mut f: impl FnMut(&str)) {
    let mut r = Reader::from_str(xml);
    let mut style = 0;
    loop {
        match r.read_event().expect("XML") {
            Event::Start(e) if style > 0 || skip.contains(&e.name().as_ref()) => style += 1,
            Event::End(_) if style > 0 => style -= 1,
            Event::Start(e) | Event::Empty(e) if style == 0 => f(e.name().as_ref()),
            Event::Eof => break,
            _ => {}
        }
    }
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
        let mut cell: Option<Vec<Para>> = None;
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
                    let page_break = name == "br" && matches!(attr(e, "type").as_deref(), Some("page" | "column"));
                    if stack.last().is_some_and(|s| s.0 == "r") && (page_break || !TEXT.contains(&name.as_str())) {
                        if let Some(rn) = run.as_mut() {
                            rn.object = true;
                        }
                        cell_bad |= tbl_depth > 0;
                    }
                    if name == "oMath" {
                        // формула: её буквы — не текст абзаца
                        if let Some(p) = para.as_mut() {
                            p.editable = false;
                        }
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
                            cell = Some(Vec::new());
                            cell_bad = false;
                        }
                        "p" => {
                            let raw = &xml[start..end];
                            let open_tag = if empty { format!("{}>", raw.trim_end_matches("/>").trim_end()) } else { raw.to_string() };
                            para = Some(Para {
                                start,
                                end,
                                tail: None,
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
                        // у формул и рисунков свои «r» — с другой приставкой
                        "r" if !empty && para.is_some() && e.name().as_ref().strip_suffix('r') == Some(&m.prefix) => {
                            let link = stack.iter().rev().find(|s| s.0 == "hyperlink").map(|s| s.1);
                            run = Some(Run { start, end, rpr: String::new(), text: String::new(), link, object: false });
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
                        "br" | "cr" if run.is_some() && !page_break => {
                            if let Some(rn) = run.as_mut() {
                                rn.text.push('\n')
                            }
                        }
                        "noBreakHyphen" | "softHyphen" => {
                            if let Some(rn) = run.as_mut() {
                                rn.text.push(if name == "softHyphen" { '\u{ad}' } else { '\u{2011}' })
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
                        "r" => {
                            if let (Some(mut rn), Some(p)) = (run.take(), para.as_mut()) {
                                rn.end = end;
                                p.runs.push(rn);
                            }
                        }
                        "p" => {
                            if let Some(p) = para.as_mut() {
                                p.tail = Some(start);
                            }
                            close_p = true;
                        }
                        "tc" if tbl_depth == 1 => {
                            if let Some(paras) = cell.take() {
                                let orig = paras.iter().map(|p| p.orig.as_str()).collect::<Vec<_>>().join("\n");
                                if let Some(row) = rows.last_mut() {
                                    row.push(m.cells.len());
                                }
                                m.cells.push(Cell { editable: !cell_bad && !paras.is_empty(), text: orig.clone(), orig, paras });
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
                        cell_bad |= !p.editable;
                        if let Some(c) = cell.as_mut() {
                            c.push(p);
                        }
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

    /// Новый абзац после элемента `idx` списка `items`; такого нет — в конец документа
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
        let pos = idx.saturating_add(1).min(self.items.len());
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
            let tag = match ch {
                '\n' => "br",
                '\t' => "tab",
                '\u{2011}' => "noBreakHyphen",
                '\u{ad}' => "softHyphen",
                c => {
                    // служебные знаки (попадают при вставке) в XML запрещены: Word такой файл не откроет
                    if !c.is_control() {
                        cur.push(c);
                    }
                    continue;
                }
            };
            flush(&mut cur, &mut body);
            body.push_str(&format!("<{p}{tag}/>"));
        }
        flush(&mut cur, &mut body);
        if body.is_empty() {
            return String::new();
        }
        format!("<{p}r>{rpr}{body}</{p}r>")
    }

    /// Оформление для нового текста рядом с абзацем: как у его последнего фрагмента, а в пустом — как у знака абзаца
    fn text_style(&self, para: &Para) -> String {
        let free = || para.runs.iter().rev().filter(|r| r.link.is_none() && !r.object);
        if let Some(r) = free().find(|r| !r.text.is_empty()).or_else(|| free().next()) {
            return r.rpr.clone();
        }
        let (open, close) = (format!("<{}rPr>", self.prefix), format!("</{}rPr>", self.prefix));
        let mark = para.ppr.find(&open).and_then(|a| para.ppr[a..].find(&close).map(|b| &para.ppr[a..a + b + close.len()])).unwrap_or("");
        // отметки режима исправлений бывают только у знака абзаца
        if ["ins", "del", "moveFrom", "moveTo", "rPrChange"].iter().any(|t| mark.contains(&format!("<{}{t}", self.prefix))) { String::new() } else { mark.to_string() }
    }

    /// Замены для изменённого абзаца: (начало, конец, новый XML). Переписываются только фрагменты,
    /// которых коснулась правка: у остальных остаются оформление, ссылки, закладки
    fn para_patch(&self, para: &Para) -> Vec<(usize, usize, String)> {
        if para.deleted {
            return vec![(para.start, para.end, String::new())];
        }
        if para.text == para.orig {
            return Vec::new();
        }
        let Some(tail) = para.tail else {
            return vec![(para.start, para.end, format!("{}{}</{}p>", para.open_tag, self.run_xml("", &para.text), self.prefix))];
        };
        let mut len = 0;
        let bounds: Vec<(usize, usize)> = para.runs.iter().map(|r| (len, { len += r.text.len(); len })).collect();
        let mut texts = vec![String::new(); para.runs.len()];
        let keep = |texts: &mut [String], from: usize, to: usize| {
            for (t, (s, e)) in texts.iter_mut().zip(&bounds) {
                if from.max(*s) < to.min(*e) {
                    t.push_str(&para.orig[from.max(*s)..to.min(*e)]);
                }
            }
        };
        let (mut out, mut pos) = (Vec::new(), 0);
        for (a, b, new) in hunks(&para.orig, &para.text) {
            keep(&mut texts, pos, a);
            pos = b;
            let left = bounds.iter().position(|(s, e)| *s < a && a <= *e);
            let right = bounds.iter().position(|(s, e)| *s <= a && a < *e);
            // на стыке продолжаем левый фрагмент, но напечатанное после ссылки частью ссылки не делаем
            let free = |i: &usize| para.runs[*i].link.is_none();
            match if a < b || left == right { right } else { left.filter(free).or(right.filter(free)) } {
                Some(i) => texts[i].push_str(&new),
                None => {
                    let at = right.and_then(|i| para.runs[i].link).unwrap_or(tail);
                    out.push((at, at, self.run_xml(&self.text_style(para), &new)));
                }
            }
        }
        keep(&mut texts, pos, len);
        for (r, t) in para.runs.iter().zip(&texts) {
            if *t != r.text {
                out.push((r.start, r.end, self.run_xml(&r.rpr, t)));
            }
        }
        out
    }

    /// Замены для изменённой ячейки: её строки раскладываются по прежним абзацам
    fn cell_patch(&self, c: &Cell) -> Vec<(usize, usize, String)> {
        if c.text == c.orig || !c.editable {
            return Vec::new();
        }
        let (old, new): (Vec<&str>, Vec<&str>) = (c.orig.split('\n').collect(), c.text.split('\n').collect());
        // чей абзац каждая старая строка: перенос внутри абзаца — тоже новая строка
        let owner: Vec<usize> = c.paras.iter().enumerate().flat_map(|(i, p)| vec![i; p.orig.split('\n').count()]).collect();
        let mut lines: Vec<Vec<&str>> = vec![Vec::new(); c.paras.len()];
        let mut out = Vec::new();
        let (mut o, mut n) = (0, 0);
        for (a, b) in diff(&old, &new).into_iter().chain([(old.len()..old.len(), new.len()..new.len())]) {
            while o < a.start {
                lines[owner[o]].push(new[n]);
                (o, n) = (o + 1, n + 1);
            }
            for (o, n) in a.clone().zip(b.clone()) {
                lines[owner[o]].push(new[n]);
            }
            (o, n) = (a.end, b.end);
            let extra = &new[(b.start + a.len()).min(b.end)..b.end];
            if extra.is_empty() {
                continue;
            }
            match a.end.checked_sub(1).map(|i| owner[i]) {
                // строку добавили внутрь абзаца с переносами
                Some(i) if owner.get(a.end) == Some(&i) => lines[i].extend(extra),
                after => {
                    let like = &c.paras[after.unwrap_or(0)];
                    let at = if after.is_some() { like.end } else { like.start };
                    let p = &self.prefix;
                    out.push((at, at, extra.iter().map(|l| format!("<{p}p>{}{}</{p}p>", like.ppr, self.run_xml(&self.text_style(like), l))).collect()));
                }
            }
        }
        for (p, l) in c.paras.iter().zip(lines) {
            out.extend(self.para_patch(&Para { deleted: l.is_empty(), text: l.join("\n"), ..p.clone() }));
        }
        out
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
        assert!(out.contains(r#"<w:r><w:t xml:space="preserve">Питание </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">от сети</w:t></w:r><w:bookmarkStart w:id="0"/></w:p>"#), "{out}");
        assert!(out.contains(r#"Заголовок</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">Новый &amp; абзац</w:t></w:r></w:p>"#), "после заголовка — обычный абзац: {out}");
        assert!(out.contains(r#"<w:tcPr><w:tcW w:w="1"/></w:tcPr><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>R1</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t xml:space="preserve">R2</w:t></w:r></w:p></w:tc>"#), "{out}");
        assert!(out.contains(r#"в конце</w:t></w:r></w:p><w:sectPr>"#), "{out}");
        quick_xml::Reader::from_str(&out);
    }

    fn doc(body: &str) -> String {
        format!(r#"<w:document xmlns:w="w" xmlns:m="m"><w:body>{body}</w:body></w:document>"#)
    }

    fn bold(t: &str) -> String {
        format!(r#"<w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">{t}</w:t></w:r>"#)
    }

    fn plain(t: &str) -> String {
        format!(r#"<w:r><w:t xml:space="preserve">{t}</w:t></w:r>"#)
    }

    /// Правка первого и последнего слова не задевает жирное между ними
    #[test]
    fn formatting_between_edits_survives() {
        let xml = doc(&format!("<w:p>{}{}{}</w:p>", plain("Питание "), bold("220 В"), plain(", ток 2 А")));
        let mut m = Model::parse(&xml, &HashMap::new());
        m.paras[0].text = "Вход 220 В, ток 3 А".into();
        assert_eq!(m.render(&xml), doc(&format!("<w:p>{}{}{}</w:p>", plain("Вход "), bold("220 В"), plain(", ток 3 А"))));
        assert_eq!(hunks("a б в", "a б в"), vec![]);
        assert_eq!(hunks("М3 и М4", "М3 и М5"), vec![(9, 10, "5".to_string())]);
        assert_eq!(hunks("", "новый"), vec![(0, 0, "новый".to_string())]);
    }

    #[test]
    fn cell_keeps_formatting_of_its_lines() {
        let line = |a: &str, b: &str| format!(r#"<w:p><w:pPr><w:jc w:val="left"/></w:pPr>{}{}</w:p>"#, bold(a), plain(b));
        let cell = |ps: &str| doc(&format!("<w:tbl><w:tr><w:tc><w:tcPr/>{ps}</w:tc></w:tr></w:tbl>"));
        let xml = cell(&(line("Вход:", " 12 В") + &line("Выход:", " 5 В")));
        let render = |text: &str| {
            let mut m = Model::parse(&xml, &HashMap::new());
            assert_eq!(m.cells[0].orig, "Вход: 12 В\nВыход: 5 В");
            m.cells[0].text = text.into();
            m.render(&xml)
        };
        assert_eq!(render("Вход: 24 В\nВыход: 5 В"), cell(&(line("Вход:", " 24 В") + &line("Выход:", " 5 В"))));
        assert_eq!(render("Выход: 5 В"), cell(&line("Выход:", " 5 В")), "удалили первую строку");
        let added = r#"<w:p><w:pPr><w:jc w:val="left"/></w:pPr>"#.to_string() + &plain("Ток: 2 А") + "</w:p>";
        assert_eq!(render("Вход: 12 В\nТок: 2 А\nВыход: 5 В"), cell(&(line("Вход:", " 12 В") + &added + &line("Выход:", " 5 В"))));
        assert_eq!(render("Ток: 2 А\nВход: 12 В\nВыход: 5 В"), cell(&(added + &line("Вход:", " 12 В") + &line("Выход:", " 5 В"))));
        assert_eq!(render(""), cell(r#"<w:p><w:pPr><w:jc w:val="left"/></w:pPr></w:p>"#), "очистили ячейку");
    }

    #[test]
    fn links_formulas_and_page_breaks_survive() {
        let link = |t: &str| format!(r#"<w:hyperlink r:id="rId5">{}</w:hyperlink>"#, bold(t));
        let formula = r#"<m:oMath><m:r><m:t>F=ma</m:t></m:r></m:oMath>"#;
        let page = r#"<w:r><w:br w:type="page"/></w:r>"#;
        let xml = doc(&format!("<w:p>{}{}</w:p><w:p>{}{formula}</w:p><w:p>{page}{}</w:p>", plain("Сайт: "), link("пример"), plain("Сила "), plain("Глава")));
        let mut m = Model::parse(&xml, &HashMap::new());
        assert_eq!(m.paras.iter().map(|p| (p.orig.as_str(), p.editable)).collect::<Vec<_>>(), [("Сайт: пример", true), ("Сила ", false), ("Глава", false)]);
        m.paras[0].text = "Сайт: примеры — старый".into();
        let out = m.render(&xml);
        assert!(out.contains(&format!("{}{}</w:p>", link("примеры"), plain(" — старый"))) || out.contains(&format!("{}{}</w:p>", link("пример"), plain("ы — старый"))), "{out}");
        m.paras[0].text = "Сайт: новый пример".into();
        let out = m.render(&xml);
        assert!(out.contains(&format!("{}{}</w:p>", plain("Сайт: новый "), link("пример"))), "{out}");
        assert!(out.contains(formula) && out.contains(page));
    }

    #[test]
    fn empty_paragraph_takes_style_of_its_mark() {
        let ppr = r#"<w:pPr><w:jc w:val="center"/><w:rPr><w:sz w:val="18"/></w:rPr></w:pPr>"#;
        let xml = doc(&format!("<w:p>{ppr}</w:p><w:p/>"));
        let mut m = Model::parse(&xml, &HashMap::new());
        m.paras[0].text = "мелко".into();
        m.paras[1].text = "не\u{2011}раз\u{b}рывно".into();
        let want = format!(r#"<w:p>{ppr}<w:r><w:rPr><w:sz w:val="18"/></w:rPr><w:t xml:space="preserve">мелко</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">не</w:t><w:noBreakHyphen/><w:t xml:space="preserve">разрывно</w:t></w:r></w:p>"#);
        assert_eq!(m.render(&xml), doc(&want));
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
    /// Правим каждый абзац и каждую ячейку документов из списка VERSTAK_TEST_DOCX_LIST (на диск ничего не пишем):
    /// текст получается ровно тот, что набран, а картинки, ссылки, поля, формулы и закладки все на месте
    #[test]
    #[ignore]
    fn edits_keep_everything_else() {
        let list = std::fs::read_to_string(std::env::var("VERSTAK_TEST_DOCX_LIST").unwrap()).unwrap();
        let (mut docs, mut edits) = (0, 0);
        for f in list.lines() {
            let Ok((pkg, _)) = super::Model::load(std::path::Path::new(f)) else { continue };
            docs += 1;
            let xml = pkg.read("word/document.xml").unwrap();
            let parse = |x: &str| super::Model::parse(x, &Default::default());
            // всё, кроме самого текста и его оформления; переставленные строки — ещё и без оформления абзацев
            let count = |x: &str, k: usize| {
                let mut out = std::collections::BTreeMap::new();
                super::for_names(x, if k < 2 { &["w:rPr"] } else { &["w:rPr", "w:pPr"] }, |n| *out.entry(n.to_string()).or_insert(0) += 1);
                for n in ["w:t", "w:r", "w:rPr", "w:pPr", "w:lastRenderedPageBreak"].iter().chain(if k > 0 { &["w:br", "w:tab"][..] } else { &[] }) {
                    out.remove(*n);
                }
                out
            };
            type Edit = fn(&str) -> String;
            let ways: [Edit; 3] = [|s| format!("Я{s}!"), |s| s.replace(' ', "  "), |s| s.split('\n').map(|l| l.chars().rev().collect::<String>()).collect::<Vec<_>>().join("\n")];
            for (k, way) in ways.iter().enumerate() {
                let mut m = parse(&xml);
                for (text, orig, on) in m.paras.iter_mut().map(|p| (&mut p.text, &p.orig, p.editable)).chain(m.cells.iter_mut().map(|c| (&mut c.text, &c.orig, c.editable))) {
                    if on {
                        *text = way(orig);
                        edits += 1;
                    }
                }
                let out = m.render(&xml);
                let again = parse(&out);
                let texts = |m: &super::Model, new: bool| -> Vec<String> { m.paras.iter().map(|p| if new { &p.orig } else { &p.text }).chain(m.cells.iter().map(|c| if new { &c.orig } else { &c.text })).cloned().collect() };
                for (a, b) in texts(&m, false).iter().zip(&texts(&again, true)) {
                    assert_eq!(a, b, "документ {docs}, способ {k}");
                }
                assert_eq!(count(&out, k), count(&xml, k), "документ {docs}, способ {k}");
            }
        }
        println!("документов {docs}, правок {edits}");
    }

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
