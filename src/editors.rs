//! Редакторы прямо в панели: простой текст, таблицы (Excel/CSV), документы Word.
//! Сохранение — только по кнопке/Ctrl+S, через safe::save (копия оригинала + защита от открытого в Office файла).

use crate::office::{self, Sheet};
use crate::theme;
use eframe::egui;
use egui::Color32;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const MAX_TEXT: u64 = 5 * 1024 * 1024;

fn bar_note(ui: &mut egui::Ui, text: &str, color: Color32) {
    ui.label(egui::RichText::new(text).small().color(color));
}

// ================================================================== текст

pub struct TextView {
    path: PathBuf,
    text: String,
    orig: String,
    crlf: bool,
    bom: bool,
    readonly: Option<String>,
    mtime: Option<SystemTime>,
}

impl TextView {
    pub fn load(path: &Path) -> Result<Self, String> {
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if meta.len() > MAX_TEXT {
            return Err(format!("Файл большой ({} МБ) — открой в редакторе", meta.len() / 1024 / 1024));
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        if bytes.iter().take(8192).any(|b| *b == 0) {
            return Err("Это не текстовый файл".into());
        }
        let bom = bytes.starts_with(b"\xEF\xBB\xBF");
        let body = if bom { &bytes[3..] } else { &bytes[..] };
        let (text, readonly) = match std::str::from_utf8(body) {
            Ok(s) => (s.to_string(), None),
            Err(_) => (String::from_utf8_lossy(body).into_owned(), Some("Кодировка не UTF-8 (скорее всего Windows-1251) — только просмотр, чтобы не испортить файл".to_string())),
        };
        let crlf = text.contains("\r\n");
        let text = text.replace("\r\n", "\n");
        Ok(Self { path: path.to_path_buf(), orig: text.clone(), text, crlf, bom, readonly, mtime: crate::safe::mtime(path) })
    }

    pub fn dirty(&self) -> bool {
        self.text != self.orig
    }

    pub fn save(&mut self) -> Result<PathBuf, String> {
        if let Some(r) = &self.readonly {
            return Err(r.clone());
        }
        let mut out = if self.crlf { self.text.replace('\n', "\r\n") } else { self.text.clone() };
        if self.bom {
            out.insert(0, '\u{FEFF}');
        }
        let saved = crate::safe::save(&self.path, out.as_bytes(), self.mtime)?;
        if saved == self.path {
            self.orig = self.text.clone();
            self.mtime = crate::safe::mtime(&self.path);
        }
        Ok(saved)
    }

    pub fn info(&self) -> String {
        let lines = self.text.lines().count();
        let mut s = format!("{lines} строк");
        if self.crlf {
            s += " · CRLF";
        }
        if self.dirty() {
            s += " · изменён";
        }
        s
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, zoom: f32) {
        if let Some(r) = &self.readonly {
            bar_note(ui, r, theme::ORANGE);
        }
        let mono = !matches!(office::ext(&self.path).as_str(), "txt" | "md" | "markdown" | "log");
        let font = if mono { egui::FontId::monospace(13.0 * zoom) } else { egui::FontId::proportional(14.0 * zoom) };
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            let mut te = egui::TextEdit::multiline(&mut self.text)
                .font(font)
                .desired_width(f32::INFINITY)
                .desired_rows(30)
                .lock_focus(true)
                .interactive(self.readonly.is_none());
            if mono {
                te = te.code_editor();
            }
            ui.add(te);
        });
    }
}

// ================================================================== таблицы

#[derive(Clone, Copy, PartialEq)]
enum TableFmt {
    Csv { sep: char, bom: bool, crlf: bool },
    Xlsx,
    /// .xls/.xlsb/.ods — читаем, но пишем только копию в .xlsx
    Foreign,
}

pub struct TableView {
    path: PathBuf,
    sheets: Vec<Sheet>,
    fmt: TableFmt,
    mtime: Option<SystemTime>,
    cur: usize,
    filter: String,
    key: Option<(usize, String, usize)>,
    shown: Vec<usize>,
    widths: Vec<f32>,
    note: Option<(String, f64)>,
    sel: Option<(usize, usize)>,
    bar: String,
    focus_bar: bool,
    bar_id: Option<egui::Id>,
    /// правки по листам (для .xlsx — точечная запись)
    edits: Vec<crate::xlsx::Edits>,
    /// для CSV: добавляли/удаляли строки
    structure: bool,
    /// лист был длиннее, чем загрузили (MAX_ROWS) — править нельзя, иначе потеряем хвост
    truncated: bool,
    /// «сохранить копией в xlsx» — путь новой копии, если сделали
    pub open_next: Option<PathBuf>,
}

impl TableView {
    pub fn load(path: &Path) -> Result<Self, String> {
        let sheets = office::load_table(path)?;
        let fmt = match office::ext(path).as_str() {
            "csv" => {
                let bytes = std::fs::read(path).unwrap_or_default();
                let text = String::from_utf8_lossy(&bytes);
                let first = text.lines().next().unwrap_or("");
                let sep = if first.matches(';').count() > first.matches(',').count() { ';' } else { ',' };
                TableFmt::Csv { sep, bom: bytes.starts_with(b"\xEF\xBB\xBF"), crlf: text.contains("\r\n") }
            }
            "xlsx" | "xlsm" => TableFmt::Xlsx,
            _ => TableFmt::Foreign,
        };
        let n = sheets.len();
        let mut t = Self {
            path: path.to_path_buf(),
            sheets,
            fmt,
            mtime: crate::safe::mtime(path),
            cur: 0,
            filter: String::new(),
            key: None,
            shown: Vec::new(),
            widths: Vec::new(),
            note: None,
            sel: None,
            bar: String::new(),
            focus_bar: false,
            bar_id: None,
            edits: vec![Default::default(); n],
            structure: false,
            truncated: false,
            open_next: None,
        };
        t.truncated = t.sheets.iter().any(|s| s.total > s.rows.len());
        t.measure();
        Ok(t)
    }

    pub fn dirty(&self) -> bool {
        self.structure || self.edits.iter().any(|e| !e.is_empty())
    }

    fn measure(&mut self) {
        let sh = &self.sheets[self.cur];
        let cols = sh.rows.iter().take(400).map(|r| r.len()).max().unwrap_or(0).max(1);
        self.widths = (0..cols)
            .map(|c| {
                let n = sh.rows.iter().take(400).filter_map(|r| r.get(c)).map(|s| s.lines().next().unwrap_or("").chars().count()).max().unwrap_or(0);
                (n as f32 * 7.4 + 18.0).clamp(54.0, 320.0)
            })
            .collect();
    }

    fn refilter(&mut self) {
        let sh = &self.sheets[self.cur];
        let key = (self.cur, self.filter.to_lowercase(), sh.rows.len());
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let words: Vec<&str> = key.1.split_whitespace().collect();
        self.shown = (1..sh.rows.len())
            .filter(|&i| {
                words.is_empty() || {
                    let line = sh.rows[i].join(" ").to_lowercase();
                    words.iter().all(|w| line.contains(w))
                }
            })
            .collect();
        self.key = Some(key);
    }

    fn cell(&self, r: usize, c: usize) -> &str {
        self.sheets[self.cur].rows.get(r).and_then(|row| row.get(c)).map(String::as_str).unwrap_or("")
    }

    fn set_cell(&mut self, r: usize, c: usize, v: String) {
        let sh = &mut self.sheets[self.cur];
        while sh.rows.len() <= r {
            sh.rows.push(Vec::new());
        }
        let row = &mut sh.rows[r];
        while row.len() <= c {
            row.push(String::new());
        }
        if row[c] == v {
            return;
        }
        row[c] = v.clone();
        self.edits[self.cur].entry(r).or_default().insert(c, v);
        self.key = None;
    }

    fn select(&mut self, r: usize, c: usize) {
        self.sel = Some((r, c));
        self.bar = self.cell(r, c).to_string();
    }

    fn editable(&self) -> Result<(), String> {
        if self.fmt == TableFmt::Foreign {
            return Err("Этот формат (.xls/.ods) только для чтения — нажми «Копия в .xlsx» и правь её".into());
        }
        if self.truncated {
            return Err(format!("В листе больше {} строк — правь такой файл в Excel", office::MAX_ROWS));
        }
        Ok(())
    }

    pub fn save(&mut self) -> Result<PathBuf, String> {
        self.editable()?;
        let data = match self.fmt {
            TableFmt::Csv { sep, bom, crlf } => {
                let nl = if crlf { "\r\n" } else { "\n" };
                let q = |s: &str| {
                    if s.contains([sep, '"', '\n', '\r']) {
                        format!("\"{}\"", s.replace('"', "\"\""))
                    } else {
                        s.to_string()
                    }
                };
                let mut out = if bom { String::from("\u{FEFF}") } else { String::new() };
                for r in &self.sheets[0].rows {
                    out += &r.iter().map(|c| q(c)).collect::<Vec<_>>().join(&sep.to_string());
                    out += nl;
                }
                out.into_bytes()
            }
            TableFmt::Xlsx => {
                let pkg = crate::ooxml::Package::open(&self.path)?;
                let edits: Vec<(String, crate::xlsx::Edits)> = self.sheets.iter().zip(&self.edits).map(|(s, e)| (s.name.clone(), e.clone())).collect();
                crate::xlsx::apply(&pkg, &edits)?
            }
            TableFmt::Foreign => unreachable!(),
        };
        let saved = crate::safe::save(&self.path, &data, self.mtime)?;
        if saved == self.path {
            // перечитываем — так видно ровно то, что записано
            let (cur, sel) = (self.cur, self.sel);
            *self = Self::load(&self.path)?;
            self.cur = cur.min(self.sheets.len() - 1);
            self.measure();
            if let Some((r, c)) = sel {
                self.select(r, c);
            }
        }
        Ok(saved)
    }

    /// Копия .xls/.ods/.csv в новый .xlsx рядом
    fn copy_to_xlsx(&mut self) -> Result<PathBuf, String> {
        let sheets: Vec<(String, Vec<Vec<String>>)> = self.sheets.iter().map(|s| (s.name.clone(), s.rows.clone())).collect();
        let data = crate::xlsx::create(&sheets)?;
        let dir = self.path.parent().unwrap_or(Path::new("."));
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let dst = crate::shelf::free_path(dir, &format!("{stem}.xlsx"));
        std::fs::write(&dst, data).map_err(|e| e.to_string())?;
        Ok(dst)
    }

    pub fn info(&self) -> String {
        let sh = &self.sheets[self.cur];
        let cols = sh.rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let more = if sh.total > sh.rows.len() { format!(" (показано {})", sh.rows.len()) } else { String::new() };
        let dirty = if self.dirty() { " · изменена" } else { "" };
        format!("{} строк × {} столбцов{more}{dirty}", sh.rows.len().max(sh.total), cols)
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        let can_edit = self.editable();
        // --- листы, фильтр, кнопки
        ui.horizontal_wrapped(|ui| {
            if self.sheets.len() > 1 {
                for i in 0..self.sheets.len() {
                    let label = if self.edits[i].is_empty() { self.sheets[i].name.clone() } else { format!("{} •", self.sheets[i].name) };
                    if theme::chip(ui, &label, i == self.cur).clicked() && i != self.cur {
                        self.cur = i;
                        self.sel = None;
                        self.measure();
                    }
                }
            }
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Фильтр строк: R1, 100nF…").desired_width(170.0));
            if can_edit.is_ok() {
                if theme::ghost_button(ui, "+ строка").on_hover_text("Добавить пустую строку в конец").clicked() {
                    let r = self.sheets[self.cur].rows.len().max(1);
                    self.sheets[self.cur].rows.push(Vec::new());
                    if matches!(self.fmt, TableFmt::Csv { .. }) {
                        self.structure = true;
                    }
                    self.filter.clear();
                    self.key = None;
                    self.select(r, 0);
                    self.focus_bar = true;
                }
                if theme::ghost_button(ui, "+ столбец").clicked() {
                    self.widths.push(90.0);
                }
                if let (TableFmt::Csv { .. }, Some((r, _))) = (self.fmt, self.sel) {
                    if r > 0 && theme::ghost_button(ui, "Удалить строку").on_hover_text(format!("Строка {}", r + 1)).clicked() {
                        self.sheets[0].rows.remove(r);
                        self.structure = true;
                        self.sel = None;
                        self.key = None;
                    }
                }
            } else if self.fmt == TableFmt::Foreign && theme::ghost_button(ui, "Копия в .xlsx").on_hover_text("Сохранить значения в новый файл .xlsx рядом и открыть его").clicked() {
                match self.copy_to_xlsx() {
                    Ok(p) => self.open_next = Some(p),
                    Err(e) => self.note = Some((e, now)),
                }
            }
        });
        self.refilter();

        // --- строка формул: адрес + значение выбранной ячейки
        // Enter/Tab в строке формул забираем себе до того, как их увидит поле ввода
        let bar_focused = self.bar_id.is_some_and(|id| ui.memory(|m| m.has_focus(id)));
        let (enter, tab, shift) = if bar_focused {
            ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::Enter), i.consume_key(egui::Modifiers::NONE, egui::Key::Tab), i.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter)))
        } else {
            (false, false, false)
        };
        if let Some((r, c)) = self.sel {
            if enter {
                self.select(r + 1, c);
                self.focus_bar = true;
            } else if shift && r > 1 {
                self.select(r - 1, c);
                self.focus_bar = true;
            } else if tab {
                self.select(r, c + 1);
                self.focus_bar = true;
            }
        }
        ui.horizontal(|ui| {
            let addr = self.sel.map(|(r, c)| crate::xlsx::cell_ref(r, c)).unwrap_or_else(|| "—".into());
            ui.label(egui::RichText::new(addr).monospace().color(theme::accent().a));
            let formula = self.sel.map(|s| self.sheets[self.cur].formulas.contains(&s)).unwrap_or(false);
            let enabled = self.sel.is_some() && can_edit.is_ok() && !formula;
            let hint = if formula {
                "в ячейке формула — правь её в Excel"
            } else if let Err(e) = &can_edit {
                e.as_str()
            } else if self.sel.is_none() {
                "выбери ячейку"
            } else {
                "значение ячейки · Enter — ниже, Shift+Enter — выше, Tab — правее"
            };
            let resp = ui.add_enabled(enabled, egui::TextEdit::singleline(&mut self.bar).hint_text(hint).desired_width(f32::INFINITY).id_salt("cellbar").lock_focus(true));
            self.bar_id = Some(resp.id);
            if self.focus_bar && enabled {
                resp.request_focus();
                self.focus_bar = false;
            }
            if resp.changed() {
                if let Some((r, c)) = self.sel {
                    let v = self.bar.clone();
                    self.set_cell(r, c, v);
                }
            }
        });
        let hint = match &self.note {
            Some((v, t)) if now - t < 2.5 => v.clone(),
            _ => format!("Строк: {} · клик — выбрать, двойной — править, Ctrl+C — копировать", self.shown.len()),
        };
        bar_note(ui, &hint, theme::TEXT_2);
        ui.add_space(4.0);

        // --- клавиатура, когда ни одно поле не в фокусе
        let nothing_focused = ui.memory(|m| m.focused().is_none());
        if nothing_focused {
            if let Some((r, c)) = self.sel {
                let (up, down, left, right, enter, copy, del) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::ArrowUp),
                        i.key_pressed(egui::Key::ArrowDown),
                        i.key_pressed(egui::Key::ArrowLeft),
                        i.key_pressed(egui::Key::ArrowRight),
                        i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::F2),
                        i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                        i.key_pressed(egui::Key::Delete),
                    )
                });
                if up && r > 1 {
                    self.select(r - 1, c);
                }
                if down {
                    self.select(r + 1, c);
                }
                if left && c > 0 {
                    self.select(r, c - 1);
                }
                if right {
                    self.select(r, c + 1);
                }
                if enter {
                    self.focus_bar = true;
                }
                if copy {
                    let v = self.cell(r, c).to_string();
                    ui.ctx().copy_text(v.clone());
                    self.note = Some((format!("Скопировано: {}", v.chars().take(40).collect::<String>()), now));
                }
                if del && can_edit.is_ok() && !self.sheets[self.cur].formulas.contains(&(r, c)) {
                    self.set_cell(r, c, String::new());
                    self.bar.clear();
                }
            }
        }

        let sh = &self.sheets[self.cur];
        if sh.rows.is_empty() && can_edit.is_err() {
            ui.label("Лист пустой");
            return;
        }
        let ncols = self.widths.len().max(sh.rows.iter().map(|r| r.len()).max().unwrap_or(0));
        while self.widths.len() < ncols {
            self.widths.push(90.0);
        }
        let sel = self.sel;
        let accent = theme::accent().a;
        let mut clicked: Option<(usize, usize, bool)> = None;
        let formulas = &sh.formulas;
        let edited = &self.edits[self.cur];
        let draw = |ui: &mut egui::Ui, r: usize, c: usize, text: &str, strong: bool, clicked: &mut Option<(usize, usize, bool)>| {
            let rect = ui.max_rect();
            if sel == Some((r, c)) {
                ui.painter().rect_filled(rect.expand(1.0), 3.0, theme::with_alpha(accent, 0.22));
                ui.painter().rect_stroke(rect.expand(1.0), 3.0, egui::Stroke::new(1.5, accent), egui::StrokeKind::Inside);
            }
            let first = text.lines().next().unwrap_or("");
            let mut rt = egui::RichText::new(first).size(12.5).color(theme::TEXT);
            if strong {
                rt = rt.family(theme::semibold());
            }
            if formulas.contains(&(r, c)) {
                rt = rt.italics();
            }
            if edited.get(&r).is_some_and(|m| m.contains_key(&c)) {
                rt = rt.color(theme::accent().b);
            }
            let resp = ui.add(egui::Label::new(rt).truncate().selectable(false).sense(egui::Sense::click()));
            // клик по пустому месту ячейки тоже выбирает её
            let area = ui.interact(rect, ui.scope_id().with(("cell", r, c)), egui::Sense::click());
            if resp.clicked() || area.clicked() {
                *clicked = Some((r, c, false));
            }
            if resp.double_clicked() || area.double_clicked() {
                *clicked = Some((r, c, true));
            }
            if text.len() > first.len() || first.chars().count() > 40 {
                resp.on_hover_text(text);
            }
        };
        let empty: Vec<String> = Vec::new();
        egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
            let mut tb = egui_extras::TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(egui_extras::Column::exact(38.0));
            for w in &self.widths {
                tb = tb.column(egui_extras::Column::initial(*w).at_least(30.0).clip(true));
            }
            if let Some((r, _)) = sel {
                if let Some(pos) = self.shown.iter().position(|&x| x == r) {
                    tb = tb.scroll_to_row(pos, None);
                }
            }
            let header = sh.rows.first().unwrap_or(&empty);
            tb.header(24.0, |mut row| {
                row.col(|ui| {
                    ui.label(egui::RichText::new("1").small().color(theme::TEXT_2));
                });
                for c in 0..ncols {
                    row.col(|ui| draw(ui, 0, c, header.get(c).map(String::as_str).unwrap_or(""), true, &mut clicked));
                }
            })
            .body(|body| {
                body.rows(22.0, self.shown.len(), |mut row| {
                    let i = self.shown[row.index()];
                    let r = sh.rows.get(i).unwrap_or(&empty);
                    row.col(|ui| {
                        ui.label(egui::RichText::new((i + 1).to_string()).small().color(theme::TEXT_2));
                    });
                    for c in 0..ncols {
                        row.col(|ui| draw(ui, i, c, r.get(c).map(String::as_str).unwrap_or(""), false, &mut clicked));
                    }
                });
            });
        });
        if let Some((r, c, dbl)) = clicked {
            if let Some(id) = self.bar_id {
                ui.memory_mut(|m| m.surrender_focus(id));
            }
            self.select(r, c);
            if dbl {
                self.focus_bar = true;
            }
        }
    }
}

// ================================================================== Word

pub struct DocView {
    path: PathBuf,
    pub blocks: Vec<office::Block>,
    edit: Option<(crate::ooxml::Package, crate::docx::Model)>,
    mtime: Option<SystemTime>,
    pub error: Option<String>,
    /// сразу открыть в режиме правки (новый файл)
    pub start_editing: bool,
}

impl DocView {
    pub fn load(path: &Path) -> Result<Self, String> {
        Ok(Self { path: path.to_path_buf(), blocks: office::load_docx(path)?, edit: None, mtime: crate::safe::mtime(path), error: None, start_editing: false })
    }

    pub fn dirty(&self) -> bool {
        self.edit.as_ref().is_some_and(|(_, m)| m.dirty())
    }

    pub fn words(&self) -> usize {
        self.blocks
            .iter()
            .map(|x| match x {
                office::Block::Para { runs, .. } => runs.iter().map(|r| r.text.split_whitespace().count()).sum::<usize>(),
                office::Block::Table(rows) => rows.iter().flatten().map(|c| c.split_whitespace().count()).sum::<usize>(),
            })
            .sum()
    }

    fn begin_edit(&mut self) {
        match crate::docx::Model::load(&self.path) {
            Ok(x) => {
                self.edit = Some(x);
                self.mtime = crate::safe::mtime(&self.path);
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn save(&mut self) -> Result<PathBuf, String> {
        let Some((pkg, m)) = &self.edit else { return Err("Нечего сохранять".into()) };
        let data = m.save(pkg)?;
        let saved = crate::safe::save(&self.path, &data, self.mtime)?;
        if saved == self.path {
            self.blocks = office::load_docx(&self.path)?;
            self.edit = None;
            self.begin_edit();
        }
        Ok(saved)
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, zoom: f32) {
        if self.start_editing {
            self.start_editing = false;
            self.begin_edit();
        }
        ui.horizontal(|ui| {
            if self.edit.is_none() {
                if theme::ghost_button(ui, "Редактировать").on_hover_text("Править текст абзацев и таблиц").clicked() {
                    self.begin_edit();
                }
            } else {
                let dirty = self.dirty();
                if theme::ghost_button(ui, "Просмотр").on_hover_text(if dirty { "Правки останутся до сохранения" } else { "Выйти из правки" }).clicked() {
                    if !dirty {
                        self.edit = None;
                    } else {
                        self.error = Some("Сначала сохрани (Ctrl+S) или отмени правки".into());
                    }
                }
            }
        });
        if self.edit.is_some() {
            bar_note(ui, "Правка текста · Ctrl+S — сохранить · оформление нового текста берётся от соседнего", theme::TEXT_2);
        }
        if let Some(e) = &self.error {
            bar_note(ui, e, theme::ORANGE);
        }
        match &mut self.edit {
            None => doc_ui(ui, &self.blocks, zoom),
            Some((_, m)) => doc_edit_ui(ui, m, zoom),
        }
    }
}

fn doc_edit_ui(ui: &mut egui::Ui, m: &mut crate::docx::Model, zoom: f32) {
    use crate::docx::Item;
    let mut insert: Option<usize> = None;
    let mut delete: Option<usize> = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let w = ui.available_width().min(760.0 * zoom);
        ui.set_max_width(w);
        for idx in 0..m.items.len() {
            let can_del = m.can_delete(idx);
            let item = m.items[idx].clone();
            match item {
                Item::Para(i) => {
                    let p = &mut m.paras[i];
                    if p.deleted {
                        continue;
                    }
                    let size = match p.level {
                        1 => 21.0,
                        2 => 17.5,
                        3 => 15.5,
                        _ => 14.0,
                    } * zoom;
                    let family = if p.level > 0 { theme::semibold() } else { egui::FontFamily::Proportional };
                    let changed = p.text != p.orig;
                    ui.horizontal_top(|ui| {
                        if p.list {
                            ui.label(egui::RichText::new("•").color(theme::TEXT_2));
                        }
                        if p.editable {
                            let mut te = egui::TextEdit::multiline(&mut p.text)
                                .id_salt(("dp", i))
                                .font(egui::FontId::new(size, family))
                                .desired_rows(1)
                                .desired_width(w - 84.0)
                                .hint_text("пустой абзац");
                            if !changed {
                                // без рамки — читается как документ; рамка появляется у изменённых абзацев
                                te = te.frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(4, 2)));
                            }
                            fixed(ui, w - 84.0, |ui| {
                                ui.add(te);
                            });
                        } else {
                            ui.vertical(|ui| {
                                ui.set_width(w - 84.0);
                                ui.label(egui::RichText::new(if p.text.is_empty() { "[картинка]" } else { p.text.as_str() }).size(size).color(theme::TEXT_2));
                                bar_note(ui, "картинка или поле — этот абзац правится в Word", theme::TEXT_2);
                            });
                        }
                        para_buttons(ui, idx, can_del, &mut insert, &mut delete);
                    });
                }
                Item::New { .. } => {
                    if let Item::New { text, list, .. } = &mut m.items[idx] {
                        ui.horizontal_top(|ui| {
                            if *list {
                                ui.label(egui::RichText::new("•").color(theme::TEXT_2));
                            }
                            fixed(ui, w - 84.0, |ui| {
                                ui.add(egui::TextEdit::multiline(text).id_salt(("dn", idx)).font(egui::FontId::proportional(14.0 * zoom)).desired_rows(1).desired_width(w - 84.0).hint_text("новый абзац"));
                            });
                            para_buttons(ui, idx, true, &mut insert, &mut delete);
                        });
                    }
                }
                Item::Table(rows) => {
                    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
                    let col_w = ((w - 40.0) / cols as f32 - 10.0).max(50.0);
                    egui::Frame::new().fill(Color32::from_white_alpha(10)).stroke(egui::Stroke::new(1.0, Color32::from_white_alpha(28))).corner_radius(8).inner_margin(8).show(ui, |ui| {
                        egui::ScrollArea::horizontal().id_salt(("dt", idx)).show(ui, |ui| {
                            egui::Grid::new(("dtg", idx)).spacing([6.0, 4.0]).show(ui, |ui| {
                                for row in &rows {
                                    for &ci in row {
                                        let c = &mut m.cells[ci];
                                        if c.editable {
                                            fixed(ui, col_w, |ui| {
                                                ui.add(egui::TextEdit::multiline(&mut c.text).id_salt(("dc", ci)).desired_rows(1).desired_width(col_w).font(egui::FontId::proportional(13.0 * zoom)));
                                            });
                                        } else {
                                            ui.add_sized([col_w, 0.0], egui::Label::new(egui::RichText::new(&c.text).color(theme::TEXT_2)).wrap())
                                                .on_hover_text("В ячейке картинка или вложенная таблица — правь в Word");
                                        }
                                    }
                                    ui.end_row();
                                }
                            });
                        });
                    });
                }
            }
        }
        ui.add_space(8.0);
        if theme::ghost_button(ui, "+ абзац в конец").clicked() {
            insert = Some(usize::MAX);
        }
        ui.add_space(20.0);
    });
    if let Some(i) = delete {
        m.delete(i);
    }
    if let Some(i) = insert {
        if i == usize::MAX {
            m.insert_after(usize::MAX);
        } else {
            m.insert_after(i);
        }
    }
}

/// Колонка фиксированной ширины (поле ввода внутри переносит строки, а не растягивается)
fn fixed(ui: &mut egui::Ui, w: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(w);
        add(ui);
    });
}

fn para_buttons(ui: &mut egui::Ui, idx: usize, can_del: bool, insert: &mut Option<usize>, delete: &mut Option<usize>) {
    if ui.small_button("+").on_hover_text("Абзац ниже").clicked() {
        *insert = Some(idx);
    }
    if can_del && ui.small_button("×").on_hover_text("Удалить абзац").clicked() {
        *delete = Some(idx);
    }
}

pub fn doc_ui(ui: &mut egui::Ui, blocks: &[office::Block], zoom: f32) {
    use egui::text::{LayoutJob, TextFormat};
    use office::Block;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let w = ui.available_width().min(760.0 * zoom);
        ui.set_max_width(w);
        ui.spacing_mut().item_spacing.y = 6.0;
        if blocks.is_empty() {
            bar_note(ui, "Документ пустой — нажми «Редактировать»", theme::TEXT_2);
        }
        for b in blocks {
            match b {
                Block::Para { level, list, runs } => {
                    let (size, gap) = match level {
                        1 => (22.0, 12.0),
                        2 => (18.0, 9.0),
                        3 => (15.5, 6.0),
                        _ => (14.0, 0.0),
                    };
                    ui.add_space(gap);
                    let mut job = LayoutJob { wrap: egui::text::TextWrapping { max_width: w, ..Default::default() }, ..Default::default() };
                    if *list {
                        job.append("•  ", 6.0, TextFormat { font_id: egui::FontId::proportional(size * zoom), color: theme::TEXT_2, ..Default::default() });
                    }
                    for r in runs {
                        let family = if r.bold || *level > 0 { theme::semibold() } else { egui::FontFamily::Proportional };
                        job.append(
                            &r.text.replace('\t', "    "),
                            0.0,
                            TextFormat { font_id: egui::FontId::new(size * zoom, family), color: theme::TEXT, italics: r.italic, ..Default::default() },
                        );
                    }
                    ui.label(job);
                }
                Block::Table(rows) => {
                    ui.add_space(4.0);
                    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
                    let col_w = ((w - 24.0) / cols as f32 - 10.0).max(40.0);
                    egui::Frame::new()
                        .fill(Color32::from_white_alpha(10))
                        .stroke(egui::Stroke::new(1.0, Color32::from_white_alpha(28)))
                        .corner_radius(8)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            egui::ScrollArea::horizontal().id_salt(rows.as_ptr()).show(ui, |ui| {
                                egui::Grid::new(rows.as_ptr()).striped(true).spacing([10.0, 6.0]).show(ui, |ui| {
                                    for (ri, r) in rows.iter().enumerate() {
                                        for c in 0..cols {
                                            let t = r.get(c).map(String::as_str).unwrap_or("");
                                            let rt = egui::RichText::new(t).size(13.0 * zoom).color(theme::TEXT);
                                            let rt = if ri == 0 { rt.family(theme::semibold()) } else { rt };
                                            ui.allocate_ui_with_layout(egui::vec2(col_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                                ui.set_width(col_w);
                                                ui.add(egui::Label::new(rt).wrap());
                                            });
                                        }
                                        ui.end_row();
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            }
        }
        ui.add_space(20.0);
    });
}

// ================================================================== новые файлы

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum NewKind {
    Xlsx,
    Docx,
    Md,
    Txt,
}

impl NewKind {
    pub const ALL: [NewKind; 4] = [NewKind::Xlsx, NewKind::Docx, NewKind::Md, NewKind::Txt];
    pub fn label(self) -> &'static str {
        match self {
            NewKind::Xlsx => "Таблица Excel (.xlsx)",
            NewKind::Docx => "Документ Word (.docx)",
            NewKind::Md => "Заметка (.md)",
            NewKind::Txt => "Текст (.txt)",
        }
    }
    fn default_name(self) -> &'static str {
        match self {
            NewKind::Xlsx => "Таблица",
            NewKind::Docx => "Документ",
            NewKind::Md => "Заметки",
            NewKind::Txt => "Текст",
        }
    }
    fn ext(self) -> &'static str {
        match self {
            NewKind::Xlsx => "xlsx",
            NewKind::Docx => "docx",
            NewKind::Md => "md",
            NewKind::Txt => "txt",
        }
    }
}

/// Создать новый файл в папке проекта (в docs/, если она есть). Существующие файлы не трогаются.
pub fn create_file(project: &Path, kind: NewKind, name: &str) -> Result<PathBuf, String> {
    let dir = ["docs", "doc", "Документы"].iter().map(|d| project.join(d)).find(|d| d.is_dir()).unwrap_or_else(|| project.to_path_buf());
    let base: String = name.trim().chars().filter(|c| !"<>:\"/\\|?*".contains(*c)).collect();
    let base = if base.is_empty() { kind.default_name().to_string() } else { base };
    let path = crate::shelf::free_path(&dir, &format!("{base}.{}", kind.ext()));
    let date = chrono::Local::now().format("%d.%m.%Y").to_string();
    let data = match kind {
        NewKind::Xlsx => crate::xlsx::create(&[("Лист1".into(), vec![vec!["Наименование".into(), "Кол-во".into(), "Примечание".into()]])])?,
        NewKind::Docx => crate::docx::create(&base)?,
        NewKind::Md => format!("# {base}\n\n_{date}_\n\n").into_bytes(),
        NewKind::Txt => Vec::new(),
    };
    std::fs::write(&path, data).map_err(|e| format!("Не удалось создать файл: {e}"))?;
    Ok(path)
}

/// Переименовать файл в той же папке; занятое имя не перезаписывается
pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let clean: String = new_name.trim().chars().filter(|c| !"<>:\"/\\|?*".contains(*c)).collect();
    if clean.is_empty() {
        return Err("Пустое имя".into());
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    let name = if ext.is_empty() || clean.to_lowercase().ends_with(&format!(".{}", ext.to_lowercase())) { clean } else { format!("{clean}.{ext}") };
    let dst = path.parent().unwrap_or(Path::new(".")).join(&name);
    if dst == path {
        return Ok(dst);
    }
    // на Windows имена без учёта регистра: «bom.xlsx» → «BOM.xlsx» — тот же файл
    let same_ci = dst.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase();
    if dst.exists() && !same_ci {
        return Err(format!("Файл «{name}» уже есть"));
    }
    if let Some(lock) = crate::safe::office_lock(path) {
        return Err(format!("Файл открыт в Office ({}) — закрой его", lock.display()));
    }
    std::fs::rename(path, &dst).map_err(|e| format!("Не удалось переименовать: {e}"))?;
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_files_and_rename() {
        let d = std::env::temp_dir().join(format!("verstak_new_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("docs")).unwrap();
        let x = create_file(&d, NewKind::Xlsx, "BOM платы").unwrap();
        assert_eq!(x, d.join("docs").join("BOM платы.xlsx"));
        let x2 = create_file(&d, NewKind::Xlsx, "BOM платы").unwrap();
        assert_ne!(x, x2, "не перезаписывает");
        let w = create_file(&d, NewKind::Docx, "Паспорт: v1").unwrap();
        assert!(office::load_docx(&w).is_ok());
        let md = create_file(&d, NewKind::Md, "").unwrap();
        assert!(std::fs::read_to_string(&md).unwrap().starts_with("# Заметки"));
        let r = rename(&md, "Идеи").unwrap();
        assert_eq!(r.file_name().unwrap(), "Идеи.md");
        let t = create_file(&d, NewKind::Md, "Черновик").unwrap();
        assert!(rename(&t, "Идеи").is_err(), "занятое имя не перезаписывается");
        assert!(t.exists());
        assert_eq!(rename(&t, "идеи 2.md").unwrap().file_name().unwrap(), "идеи 2.md");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn text_roundtrip_keeps_crlf_and_bom() {
        let d = std::env::temp_dir().join(format!("verstak_txt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("cfg.ini");
        std::fs::write(&p, "\u{FEFF}a=1\r\nb=2\r\n").unwrap();
        let mut t = TextView::load(&p).unwrap();
        assert_eq!(t.text, "a=1\nb=2\n");
        t.text.push_str("c=3\n");
        assert!(t.dirty());
        // в тестах резервная копия пишется в папку настроек — направим её во временную
        let saved = t.save().unwrap();
        assert_eq!(saved, p);
        assert_eq!(std::fs::read(&p).unwrap(), "\u{FEFF}a=1\r\nb=2\r\nc=3\r\n".as_bytes());
        assert!(!t.dirty());
        // не UTF-8 — только чтение
        let q = d.join("old.txt");
        std::fs::write(&q, [0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]).unwrap();
        let mut t = TextView::load(&q).unwrap();
        t.text.push('x');
        assert!(t.save().is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn csv_edit_save() {
        let d = std::env::temp_dir().join(format!("verstak_csvedit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("bom.csv");
        std::fs::write(&p, "Поз;Номинал\r\nC1;\"10uF; 16V\"\r\nR1;10k\r\n").unwrap();
        let mut t = TableView::load(&p).unwrap();
        t.set_cell(2, 1, "4.7k".into());
        t.sheets[0].rows.remove(1);
        t.structure = true;
        t.save().unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "Поз;Номинал\r\nR1;4.7k\r\n");
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod real_files {
    /// Новые файлы для проверки внешними программами: VERSTAK_TEST_OUT=папка
    #[test]
    #[ignore]
    fn write_new_files() {
        let d = std::path::PathBuf::from(std::env::var("VERSTAK_TEST_OUT").unwrap());
        super::create_file(&d, super::NewKind::Xlsx, "new").unwrap();
        super::create_file(&d, super::NewKind::Docx, "new").unwrap();
    }
}
