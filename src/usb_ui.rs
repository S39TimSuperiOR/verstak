//! Окно «Флешка»: выгрузить все проекты на флешку (с паролем) и загрузить обратно.

use crate::backup::{self, Drive, Found, Plan, Shared, Source};
use crate::theme;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Instant;

#[derive(PartialEq, Clone, Copy)]
enum Mode {
    Backup,
    Restore,
}

struct Job {
    prog: Shared,
    cancel: Arc<AtomicBool>,
    start: Instant,
    restore: bool,
}

pub struct Usb {
    pub open: bool,
    mode: Mode,
    drives: Vec<Drive>,
    drive: Option<PathBuf>,
    last_drive_scan: Option<Instant>,
    // что выгружать
    projects: bool,
    settings: bool,
    desktop: bool,
    documents: bool,
    downloads: bool,
    skip_build: bool,
    verify: bool,
    pass1: String,
    pass2: String,
    show_pass: bool,
    /// хэш пароля Верстака из настроек (пусто — не задан); приложение обновляет его каждый кадр
    pub lock: String,
    /// при выгрузке без пароля Верстака — сделать введённый пароль паролем Верстака
    remember: bool,
    /// новый хэш, который приложение должно сохранить в настройках
    pub new_lock: Option<String>,
    // подсчёт
    plan: Option<Plan>,
    plan_key: String,
    plan_rx: Option<(Receiver<Plan>, Arc<AtomicBool>)>,
    // загрузка
    found: Vec<Found>,
    found_sel: usize,
    restore_keys: Vec<(String, PathBuf, bool)>,
    job: Option<Job>,
    err: Option<String>,
    /// после загрузки нужно пересканировать проекты
    pub rescan: bool,
}

impl Default for Usb {
    fn default() -> Self {
        Self {
            open: false,
            mode: Mode::Backup,
            drives: Vec::new(),
            drive: None,
            last_drive_scan: None,
            projects: true,
            settings: true,
            desktop: true,
            documents: true,
            downloads: false,
            skip_build: true,
            verify: true,
            pass1: String::new(),
            pass2: String::new(),
            show_pass: false,
            lock: String::new(),
            remember: true,
            new_lock: None,
            plan: None,
            plan_key: String::new(),
            plan_rx: None,
            found: Vec::new(),
            found_sel: 0,
            restore_keys: Vec::new(),
            job: None,
            err: None,
            rescan: false,
        }
    }
}

fn files(n: usize) -> String {
    theme::plural(n, "файл", "файла", "файлов")
}

fn note(ui: &mut egui::Ui, t: &str, c: egui::Color32) {
    ui.add(egui::Label::new(egui::RichText::new(t).small().color(c)).wrap());
}

/// Галочка с пояснением: длинный текст рядом с галочкой не помещается в узкую панель
fn check(ui: &mut egui::Ui, on: &mut bool, text: &str, help: &str) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.spacing_mut().interact_size.y = 22.0;
        ui.checkbox(on, text);
        if !help.is_empty() {
            egui::Frame::new().inner_margin(egui::Margin { left: 20, ..Default::default() }).show(ui, |ui| note(ui, help, theme::text_2()));
        }
    });
}

impl Usb {
    pub fn busy(&self) -> bool {
        self.job.as_ref().is_some_and(|j| !j.prog.lock().map(|p| p.finished).unwrap_or(true))
    }

    /// Прогресс для кнопки в шапке: 0..1
    pub fn fraction(&self) -> Option<f32> {
        let j = self.job.as_ref()?;
        let p = j.prog.lock().ok()?;
        if p.finished {
            return None;
        }
        Some(if p.total_bytes > 0 { p.done_bytes as f32 / p.total_bytes as f32 } else { 0.0 })
    }

    /// Закончили, пока окно было закрыто — показать итог
    pub fn poll(&mut self) {
        if !self.open && self.job.as_ref().is_some_and(|j| j.prog.lock().map(|p| p.finished).unwrap_or(false)) {
            self.open = true;
        }
    }

    pub fn show(&mut self, restore: bool) {
        self.open = true;
        self.mode = if restore { Mode::Restore } else { Mode::Backup };
        self.last_drive_scan = None;
        self.forget_plan();
    }

    /// Закрыть окно (крестиком или Esc): работа, если идёт, продолжается, а пароль из полей стираем
    pub fn close(&mut self) {
        self.open = false;
        self.pass1.clear();
        self.pass2.clear();
        self.err = None;
        self.forget_plan();
    }

    /// Список файлов считаем заново при каждом открытии окна: по старому списку новые файлы не попали бы в архив
    fn forget_plan(&mut self) {
        if let Some((_, cancel)) = self.plan_rx.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.plan = None;
        self.plan_key.clear();
    }

    fn sources(&self, projects_root: &Path) -> Vec<Source> {
        let mut v = Vec::new();
        let mut add = |on: bool, key: &str, path: Option<PathBuf>, split: bool| {
            if let (true, Some(p)) = (on, path) {
                if p.is_dir() {
                    v.push(Source { key: key.into(), path: p, split_top: split });
                }
            }
        };
        add(self.projects, "Projects", Some(projects_root.to_path_buf()), true);
        add(self.settings, "Verstak", Some(crate::config::app_dir()), false);
        add(self.desktop, "Desktop", dirs::desktop_dir(), false);
        add(self.documents, "Documents", dirs::document_dir(), false);
        add(self.downloads, "Downloads", dirs::download_dir(), false);
        v
    }

    fn refresh_drives(&mut self, projects_root: &Path) {
        let now = Instant::now();
        if self.last_drive_scan.is_some_and(|t| now.duration_since(t).as_secs_f32() < 2.0) {
            return;
        }
        self.last_drive_scan = Some(now);
        self.drives = backup::drives(&[projects_root]);
        if self.drive.as_ref().is_none_or(|d| !self.drives.iter().any(|x| &x.mount == d)) {
            self.drive = self.drives.first().map(|d| d.mount.clone());
        }
        if self.mode == Mode::Restore && self.job.is_none() {
            let prev = self.found.get(self.found_sel).map(|f| f.dir.clone());
            self.found = backup::find_backups(&self.drives);
            self.found_sel = prev.and_then(|p| self.found.iter().position(|f| f.dir == p)).unwrap_or(0);
        }
    }

    fn label(key: &str) -> &'static str {
        match key {
            "Projects" => "Проекты",
            "Verstak" => "Настройки Верстака",
            "Desktop" => "Рабочий стол",
            "Documents" => "Документы",
            "Downloads" => "Загрузки",
            _ => "Другое",
        }
    }

    /// Возвращает сообщение для всплывашки (текст, это ошибка?)
    pub fn ui(&mut self, ctx: &egui::Context, projects_root: &Path) -> Option<(String, bool)> {
        if !self.open {
            return None;
        }
        let mut msg = None;
        if self.job.is_none() {
            self.refresh_drives(projects_root);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(if self.job.is_some() { 150 } else { 1000 }));
        let open = theme::dialog(ctx, "Флешка", 520.0, None, |ui| {
            if let Some(m) = self.job_ui(ui) {
                msg = Some(m);
                return;
            }
            if self.job.is_some() {
                return;
            }
            ui.horizontal_wrapped(|ui| {
                if theme::chip(ui, "Выгрузить на флешку", self.mode == Mode::Backup).clicked() {
                    self.mode = Mode::Backup;
                }
                if theme::chip(ui, "Загрузить с флешки", self.mode == Mode::Restore).clicked() && self.mode != Mode::Restore {
                    self.mode = Mode::Restore;
                    self.last_drive_scan = None;
                }
            });
            ui.add_space(6.0);
            match self.mode {
                Mode::Backup => self.backup_ui(ui, projects_root),
                Mode::Restore => self.restore_ui(ui, projects_root),
            }
        });
        if !open {
            self.close();
        }
        msg
    }

    fn drives_ui(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Куда");
        if self.drives.is_empty() {
            note(ui, "Вставь флешку или внешний диск — он появится здесь сам", theme::orange());
        }
        for d in self.drives.clone() {
            let sel = self.drive.as_ref() == Some(&d.mount);
            if ui.radio(sel, d.title()).clicked() {
                self.drive = Some(d.mount.clone());
            }
        }
    }

    fn password_ui(&mut self, ui: &mut egui::Ui, confirm: bool) {
        let hint = if confirm { "Пароль, от 8 символов" } else { "Пароль" };
        ui.horizontal(|ui| {
            let show = theme::button_width(ui, "показать") + 24.0;
            let w = (ui.available_width() - show).clamp(120.0, 260.0);
            ui.add(egui::TextEdit::singleline(&mut self.pass1).password(!self.show_pass).desired_width(w).hint_text(hint));
            ui.checkbox(&mut self.show_pass, "показать");
        });
        if confirm {
            ui.horizontal(|ui| {
                let show = theme::button_width(ui, "показать") + 24.0;
                let w = (ui.available_width() - show).clamp(120.0, 260.0);
                ui.add(egui::TextEdit::singleline(&mut self.pass2).password(!self.show_pass).desired_width(w).hint_text("Ещё раз"));
            });
        }
    }

    fn backup_ui(&mut self, ui: &mut egui::Ui, projects_root: &Path) {
        self.drives_ui(ui);
        ui.add_space(6.0);
        theme::section(ui, "Что");
        let sizes: std::collections::HashMap<String, (usize, u64)> = self.plan.as_ref().map(|p| p.per_source.iter().map(|(k, n, b)| (k.clone(), (*n, *b))).collect()).unwrap_or_default();
        let sz = |k: &str| sizes.get(k).map(|(n, b)| format!("  ·  {}, {}", files(*n), backup::human(*b))).unwrap_or_default();
        check(ui, &mut self.projects, &format!("Проекты{}", sz("Projects")), &projects_root.display().to_string());
        check(ui, &mut self.settings, &format!("Настройки Верстака{}", sz("Verstak")), "И шаблоны проектов, и заготовки");
        let mut folder = |on: &mut bool, dir: Option<PathBuf>, key: &str, help: &str| {
            ui.add_enabled_ui(dir.is_some_and(|p| p.is_dir()), |ui| check(ui, on, &format!("{}{}", Self::label(key), sz(key)), help));
        };
        folder(&mut self.desktop, dirs::desktop_dir(), "Desktop", "");
        folder(&mut self.documents, dirs::document_dir(), "Documents", "");
        folder(&mut self.downloads, dirs::download_dir(), "Downloads", "Обычно там установщики — по умолчанию выключено");
        ui.add_space(6.0);
        check(ui, &mut self.skip_build, "Без папок сборки", "target, build, .pio, node_modules… — они пересоздаются");
        check(ui, &mut self.verify, "Проверить после записи", "Прочитать всё с флешки ещё раз: дольше, зато надёжно");

        // пересчёт размера в фоне, когда поменялся выбор
        let sources = self.sources(projects_root);
        let key = format!("{:?}{}", sources, self.skip_build);
        if key != self.plan_key {
            self.plan_key = key;
            self.plan = None;
            if let Some((_, c)) = &self.plan_rx {
                c.store(true, Ordering::Relaxed);
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let c2 = cancel.clone();
            let skip = self.skip_build;
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let p = backup::plan(&sources, skip, &c2);
                if !c2.load(Ordering::Relaxed) {
                    let _ = tx.send(p);
                    ctx.request_repaint();
                }
            });
            self.plan_rx = Some((rx, cancel));
        }
        if let Some((rx, _)) = &self.plan_rx {
            if let Ok(p) = rx.try_recv() {
                self.plan = Some(p);
                self.plan_rx = None;
            }
        }

        ui.add_space(6.0);
        let drive = self.drive.as_ref().and_then(|m| self.drives.iter().find(|d| &d.mount == m)).cloned();
        match &self.plan {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    note(ui, "Считаю файлы…", theme::text_2());
                });
            }
            Some(p) => {
                let mut line = format!("Всего: {}, {}", files(p.files), backup::human(p.bytes));
                if !p.skipped.is_empty() {
                    line += &format!(" · пропущено папок сборки: {}", p.skipped.len());
                }
                let total = ui.label(egui::RichText::new(line).strong());
                if !p.skipped.is_empty() {
                    let mut list: Vec<String> = p.skipped.iter().take(25).map(|d| d.strip_prefix(projects_root).unwrap_or(d).display().to_string()).collect();
                    if p.skipped.len() > list.len() {
                        list.push(format!("… и ещё {}", p.skipped.len() - list.len()));
                    }
                    total.on_hover_text(format!("Не копирую:\n{}", list.join("\n")));
                }
                if let Some(d) = &drive {
                    if p.bytes > d.free {
                        note(ui, &format!("На флешке свободно {} — может не поместиться (сжатие обычно экономит 10–50%)", backup::human(d.free)), theme::orange());
                    }
                    if d.fat32() && !p.huge.is_empty() {
                        let list: Vec<String> = p.huge.iter().take(3).map(|(f, s)| format!("{} ({})", f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), backup::human(*s))).collect();
                        note(ui, &format!("Флешка в FAT32, а файлы больше 4 ГБ на неё не запишутся: {}. Отформатируй флешку в exFAT или убери такие файлы из проектов", list.join(", ")), theme::orange());
                    }
                }
            }
        }
        ui.add_space(6.0);
        let locked = !self.lock.is_empty();
        let pass_err = if locked {
            // пароль Верстака уже задан: вводим его один раз, им же шифруется архив
            self.password_ui(ui, false);
            note(ui, "Пароль Верстака (Настройки → Данные). Им же шифруется архив — он понадобится, чтобы загрузить проекты с флешки. Забудешь — файлы с флешки не достать никак. Шифрование AES-256; имена файлов видны, содержимое — нет", theme::text_2());
            if !backup::latin(&self.pass1) {
                note(ui, "Русские буквы в пароле: такую копию откроет только Верстак, 7-Zip — нет. Надёжнее сменить пароль на латиницу", theme::orange());
            }
            self.pass1.is_empty().then(String::new)
        } else {
            self.password_ui(ui, true);
            let differ = || (self.pass1 != self.pass2).then(|| "Пароли не совпадают".to_string());
            let e = backup::password_problem(&self.pass1).or_else(differ);
            if let Some(e) = &e {
                if !self.pass1.is_empty() {
                    note(ui, e, theme::orange());
                }
            }
            ui.checkbox(&mut self.remember, "Сделать паролем Верстака — без него никто не выгрузит проекты");
            note(ui, "Сам пароль нигде не сохраняется. Забудешь его — файлы с флешки не достать никак. Шифрование AES-256; имена файлов видны, содержимое — нет", theme::text_2());
            e
        };
        if let Some(e) = &self.err {
            note(ui, e, theme::red());
            if !self.pass1.is_empty() {
                self.err = None; // начали вводить заново — убираем ошибку
            }
        }
        ui.add_space(4.0);
        let fat32_block = drive.as_ref().is_some_and(|d| d.fat32()) && self.plan.as_ref().is_some_and(|p| !p.huge.is_empty());
        let ready = drive.is_some() && self.plan.as_ref().is_some_and(|p| !p.entries.is_empty()) && pass_err.is_none() && !fat32_block;
        ui.horizontal(|ui| {
            if ui.add_enabled_ui(ready, |ui| theme::primary_button(ui, "Выгрузить")).inner.clicked() {
                self.err = None;
                if locked && !crate::lock::check(&self.lock, &self.pass1) {
                    self.pass1.clear();
                    self.err = Some("Неверный пароль Верстака".into());
                    return;
                }
                if !locked && self.remember {
                    match crate::lock::make(&self.pass1) {
                        Ok(h) => self.new_lock = Some(h),
                        Err(e) => self.err = Some(e),
                    }
                }
                if let Some(d) = drive.clone() {
                    let prog: Shared = Default::default();
                    let cancel = Arc::new(AtomicBool::new(false));
                    let (pr, c) = (prog.clone(), cancel.clone());
                    let pass = std::mem::take(&mut self.pass1);
                    self.pass2.clear();
                    let verify = self.verify;
                    let srcs = self.sources(projects_root);
                    let skip = self.skip_build;
                    if let Ok(mut p) = prog.lock() {
                        p.phase = "Считаю файлы".into();
                    }
                    // список — заново: пока вводили пароль, файлы могли появиться
                    std::thread::spawn(move || backup::run_backup(backup::plan(&srcs, skip, &c), srcs, d.mount, pass, verify, pr, c));
                    self.job = Some(Job { prog, cancel, start: Instant::now(), restore: false });
                }
            }
            if let Some(d) = &drive {
                note(ui, &format!("в папку {}…", d.mount.join(backup::PREFIX).display()), theme::text_2());
            }
        });
    }

    fn restore_ui(&mut self, ui: &mut egui::Ui, projects_root: &Path) {
        theme::section(ui, "Копии на подключённых флешках");
        if self.found.is_empty() {
            note(ui, "Не нашёл копий Верстака. Вставь флешку с папкой Verstak-backup_… — она появится здесь сама", theme::orange());
            return;
        }
        let mut changed = false;
        for (i, f) in self.found.iter().enumerate() {
            let mut t = format!("{} · {} · {}, {}", f.dir.display(), f.man.created, files(f.man.files), backup::human(f.man.bytes));
            if !f.man.computer.is_empty() {
                t += &format!(" · с {}", f.man.computer);
            }
            if !f.man.complete {
                t += " · НЕПОЛНАЯ";
            }
            if ui.radio(self.found_sel == i, t).clicked() {
                self.found_sel = i;
                changed = true;
            }
        }
        let Some(f) = self.found.get(self.found_sel).cloned() else { return };
        if !f.man.complete {
            note(ui, "Эта копия не была дописана до конца (отмена или ошибка) — загрузится только то, что успело записаться", theme::orange());
        }
        // куда что загружать
        let keys: Vec<String> = {
            let mut k: Vec<String> = f.man.sources.iter().map(|s| s.key.clone()).collect();
            k.dedup();
            k
        };
        if changed || self.restore_keys.len() != keys.len() || self.restore_keys.iter().zip(&keys).any(|(a, b)| &a.0 != b) {
            let t = backup::targets(projects_root);
            self.restore_keys = keys.iter().filter_map(|k| t.iter().find(|(tk, _)| tk == k).map(|(_, p)| (k.clone(), p.clone(), true))).collect();
        }
        ui.add_space(6.0);
        theme::section(ui, "Что и куда");
        for (k, p, on) in self.restore_keys.iter_mut() {
            ui.checkbox(on, format!("{} → {}", Self::label(k), p.display()));
        }
        note(ui, "Файлы не перезаписываются: одинаковые пропускаются, отличающиеся кладутся рядом как «имя (из копии)». Исключение — настройки Верстака: они заменяются, а текущие уходят в резервные копии.", theme::text_2());
        ui.add_space(6.0);
        self.password_ui(ui, false);
        ui.add_space(8.0);
        let ready = self.pass1.chars().count() >= 1 && self.restore_keys.iter().any(|x| x.2);
        if ui.add_enabled_ui(ready, |ui| theme::primary_button(ui, "Загрузить")).inner.clicked() {
            match backup::check_password(&f, &self.pass1) {
                Err(e) => {
                    self.pass1.clear();
                    self.job = None;
                    self.err = Some(e);
                }
                Ok(()) => {
                    let prog: Shared = Default::default();
                    let cancel = Arc::new(AtomicBool::new(false));
                    let (pr, c) = (prog.clone(), cancel.clone());
                    let pass = std::mem::take(&mut self.pass1);
                    let targets: Vec<(String, PathBuf)> = self.restore_keys.iter().filter(|x| x.2).map(|x| (x.0.clone(), x.1.clone())).collect();
                    std::thread::spawn(move || backup::run_restore(f, pass, targets, pr, c));
                    self.job = Some(Job { prog, cancel, start: Instant::now(), restore: true });
                }
            }
        }
        if let Some(e) = &self.err {
            note(ui, e, theme::red());
            if !self.pass1.is_empty() {
                self.err = None;
            }
        }
    }

    /// Ход работы. Возвращает сообщение один раз — когда работа закончилась и окно закрыли кнопкой «Готово»
    fn job_ui(&mut self, ui: &mut egui::Ui) -> Option<(String, bool)> {
        let job = self.job.as_ref()?;
        let p = job.prog.lock().ok()?.clone();
        let restore = job.restore;
        if !p.finished {
            ui.label(egui::RichText::new(if p.phase.is_empty() { "Готовлюсь…" } else { p.phase.as_str() }).strong());
            let frac = if p.total_bytes > 0 { p.done_bytes as f32 / p.total_bytes as f32 } else { 0.0 };
            let secs = job.start.elapsed().as_secs_f64().max(0.1);
            let speed = p.done_bytes as f64 / secs;
            let eta = if speed > 1.0 && p.total_bytes > p.done_bytes { ((p.total_bytes - p.done_bytes) as f64 / speed) as u64 } else { 0 };
            ui.add(egui::ProgressBar::new(frac.min(1.0)).show_percentage().animate(true));
            note(
                ui,
                &format!(
                    "{} из {} · файлов {} из {} · {}/с · осталось ~{}",
                    backup::human(p.done_bytes),
                    backup::human(p.total_bytes),
                    p.done_files,
                    p.total_files,
                    backup::human(speed as u64),
                    if eta >= 60 { format!("{} мин", eta / 60 + 1) } else { format!("{eta} с") }
                ),
                theme::text_2(),
            );
            let cur: String = p.current.chars().rev().take(70).collect::<Vec<_>>().into_iter().rev().collect();
            note(ui, &cur, theme::text_2());
            if !p.failed.is_empty() {
                note(ui, &format!("Пропущено: {} — список покажу в конце", p.failed.len()), theme::orange());
            }
            ui.add_space(6.0);
            note(ui, "Не вынимай флешку. Окно можно закрыть — работа продолжится, прогресс виден на кнопке «Флешка».", theme::text_2());
            if theme::ghost_button(ui, "Отменить").clicked() {
                job.cancel.store(true, Ordering::Relaxed);
            }
            return None;
        }
        // закончили
        let ok = p.error.is_none();
        if ok {
            // не всё скопировалось — это первое, что надо увидеть: после «Готово» могут стереть диск
            let (text, color) = match (p.failed.is_empty(), restore) {
                (true, true) => ("Загружено", theme::green()),
                (true, false) => ("Готово: проекты на флешке", theme::green()),
                (false, true) => ("Загружено не всё — список ниже", theme::orange()),
                (false, false) => ("Скопировано не всё — эти файлы остались только на компьютере", theme::orange()),
            };
            ui.add(egui::Label::new(egui::RichText::new(text).strong().color(color)).wrap());
            note(ui, &p.summary, theme::text());
            if !restore {
                note(ui, "Теперь извлеки флешку через «Безопасное извлечение устройства» в трее и только потом вынимай.", theme::text_2());
            }
        } else {
            ui.label(egui::RichText::new(p.error.clone().unwrap_or_default()).color(theme::red()));
        }
        if !p.failed.is_empty() {
            egui::CollapsingHeader::new(format!("Не удалось: {}", p.failed.len())).default_open(true).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                    for f in &p.failed {
                        note(ui, f, theme::orange());
                    }
                });
            });
        }
        let mut done = false;
        ui.horizontal(|ui| {
            if let Some(dir) = &p.result {
                if theme::ghost_button(ui, "Открыть на флешке").clicked() {
                    let _ = crate::actions::open_path(dir);
                }
            }
            if theme::primary_button(ui, "Готово").clicked() {
                done = true;
            }
        });
        if done {
            self.job = None;
            self.close();
            if restore && ok {
                self.rescan = true;
            }
            let text = if ok { if restore { p.summary.clone() } else { format!("Выгрузка готова: {}", p.summary) } } else { p.error.unwrap_or_default() };
            return Some((text, !ok));
        }
        None
    }
}
