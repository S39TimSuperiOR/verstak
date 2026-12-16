//! Окно «GitHub»: какие проекты на GitHub, «Сохранить версию», первая загрузка в приватный репозиторий.
//! Список проектов — в файле `<папка проектов>/.verstak-github.toml` (переезжает вместе с проектами).

use crate::git::{self, Account, Finding, Prepared, Status};
use crate::theme;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

pub const LIST_FILE: &str = ".verstak-github.toml";

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct RepoList {
    #[serde(default, rename = "repo")]
    pub repos: Vec<RepoEntry>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct RepoEntry {
    /// путь относительно папки проектов (или полный)
    pub path: String,
    /// имя репозитория на GitHub
    pub name: String,
    #[serde(default)]
    pub description: String,
}

impl RepoList {
    pub fn load(root: &Path) -> Self {
        std::fs::read_to_string(root.join(LIST_FILE)).ok().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self, root: &Path) -> Result<(), String> {
        let body = format!("# Проекты, которые Верстак ведёт на GitHub (правится из окна «GitHub»)\n\n{}", toml::to_string_pretty(self).map_err(|e| e.to_string())?);
        std::fs::write(root.join(LIST_FILE), body).map_err(|e| e.to_string())
    }
}

pub fn abs(root: &Path, p: &str) -> PathBuf {
    let pb = PathBuf::from(p.replace('/', std::path::MAIN_SEPARATOR_STR));
    if pb.is_absolute() {
        pb
    } else {
        root.join(pb)
    }
}

struct PublishDlg {
    dir: PathBuf,
    name: String,
    description: String,
    created_git: bool,
    prep_rx: Option<Receiver<Result<Prepared, String>>>,
    prep: Option<Result<Prepared, String>>,
    restart_history: bool,
    confirm_secrets: bool,
    /// нажали «Загрузить публично» — показываем предупреждение и ждём подтверждения
    ask_public: bool,
}

struct SaveDlg {
    dir: PathBuf,
    message: String,
    check_rx: Option<Receiver<Result<Vec<Finding>, String>>>,
    findings: Option<Result<Vec<Finding>, String>>,
    confirm_secrets: bool,
    history: Vec<(String, String, String)>,
}

type JobRx = Receiver<Result<String, String>>;
type Job = (String, JobRx, Option<(PathBuf, RepoEntry)>);
type Action = Option<Box<dyn FnOnce(&mut GitHubUi)>>;

#[derive(Default)]
pub struct GitHubUi {
    pub open: bool,
    account: Option<Result<Account, String>>,
    account_rx: Option<Receiver<Result<Account, String>>>,
    pub statuses: HashMap<PathBuf, Status>,
    status_rx: Option<Receiver<Vec<(PathBuf, Status)>>>,
    last_refresh: Option<Instant>,
    publish: Option<PublishDlg>,
    save: Option<SaveDlg>,
    job: Option<Job>,
    add_path: String,
    pub msg: Option<(String, bool)>,
}

fn note(ui: &mut egui::Ui, t: &str, c: egui::Color32) {
    ui.label(egui::RichText::new(t).small().color(c));
}

impl GitHubUi {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Обновить статусы (в фоне)
    pub fn refresh(&mut self, root: &Path, force: bool) {
        if self.status_rx.is_some() {
            return;
        }
        if !force && self.last_refresh.is_some_and(|t| t.elapsed().as_secs() < 15) {
            return;
        }
        self.last_refresh = Some(Instant::now());
        let dirs: Vec<PathBuf> = RepoList::load(root).repos.iter().map(|r| abs(root, &r.path)).collect();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let v = dirs.into_iter().filter(|d| d.is_dir()).map(|d| (d.clone(), git::status(&d))).collect();
            let _ = tx.send(v);
        });
        self.status_rx = Some(rx);
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.status_rx {
            if let Ok(v) = rx.try_recv() {
                self.statuses = v.into_iter().collect();
                self.status_rx = None;
            }
        }
        if let Some(rx) = &self.account_rx {
            if let Ok(a) = rx.try_recv() {
                self.account = Some(a);
                self.account_rx = None;
            }
        }
    }

    fn load_account(&mut self) {
        if self.account_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(git::account());
        });
        self.account_rx = Some(rx);
    }

    /// Статус для карточки проекта: репозиторий в этой папке, над ней или под ней
    pub fn status_for(&self, project: &Path) -> Option<(&PathBuf, &Status)> {
        self.statuses.iter().find(|(d, _)| d.as_path() == project).or_else(|| self.statuses.iter().find(|(d, _)| d.starts_with(project) || project.starts_with(d)))
    }

    pub fn show(&mut self) {
        self.open = true;
        if self.account.is_none() {
            self.load_account();
        }
    }

    /// Открыть «Сохранить версию» для папки
    pub fn open_save(&mut self, dir: PathBuf) {
        self.show();
        self.start_save(dir);
    }

    fn start_save(&mut self, dir: PathBuf) {
        let (tx, rx) = mpsc::channel();
        let d = dir.clone();
        std::thread::spawn(move || {
            let r = (|| {
                git::stage_all(&d)?;
                git::scan_staged(&d)
            })();
            let _ = tx.send(r);
        });
        let history = git::log(&dir, 8);
        self.save = Some(SaveDlg { dir, message: String::new(), check_rx: Some(rx), findings: None, confirm_secrets: false, history });
    }

    fn start_publish(&mut self, dir: PathBuf, name: String, description: String) {
        let created_git = !dir.join(".git").exists();
        let (tx, rx) = mpsc::channel();
        let d = dir.clone();
        std::thread::spawn(move || {
            let _ = tx.send(git::prepare(&d));
        });
        self.publish = Some(PublishDlg { dir, name, description, created_git, prep_rx: Some(rx), prep: None, restart_history: true, confirm_secrets: false, ask_public: false });
    }

    fn run_job(&mut self, label: &str, f: impl FnOnce() -> Result<String, String> + Send + 'static, add: Option<(PathBuf, RepoEntry)>) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        self.job = Some((label.to_string(), rx, add));
    }

    pub fn ui(&mut self, ctx: &egui::Context, root: &Path) {
        self.poll();
        // закончилась работа (загрузка/сохранение)?
        if let Some((label, rx, add)) = &self.job {
            if let Ok(r) = rx.try_recv() {
                match r {
                    Ok(m) => {
                        if let Some((_, entry)) = add {
                            let mut list = RepoList::load(root);
                            if !list.repos.iter().any(|x| x.path == entry.path) {
                                list.repos.push(entry.clone());
                            }
                            let _ = list.save(root);
                        }
                        self.msg = Some((m, false));
                        self.publish = None;
                        self.save = None;
                    }
                    Err(e) => self.msg = Some((format!("{label}: {e}"), true)),
                }
                self.job = None;
                self.refresh(root, true);
            }
        }
        if !self.open {
            return;
        }
        self.refresh(root, false);
        ctx.request_repaint_after(std::time::Duration::from_millis(if self.job.is_some() { 200 } else { 2000 }));
        let mut open = true;
        let area = ctx.content_rect();
        let w = (area.width() - 56.0).clamp(300.0, 560.0);
        egui::Window::new("GitHub")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size([w, (area.height() - 130.0).clamp(300.0, 760.0)])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(w);
                    if self.publish.is_some() {
                        self.publish_ui(ui, root);
                    } else if self.save.is_some() {
                        self.save_ui(ui);
                    } else {
                        self.list_ui(ui, root);
                    }
                });
            });
        if !open {
            self.open = false;
            self.cancel_publish();
            if let Some(s) = self.save.take() {
                git::unstage_all(&s.dir);
            }
        }
    }

    fn cancel_publish(&mut self) {
        if let Some(p) = self.publish.take() {
            if self.job.is_some() {
                return;
            }
            if p.created_git && !git::status(&p.dir).has_commits {
                // папку .git, которую создали только что и в которой ещё нет версий, убираем — как будто ничего не было
                let _ = std::fs::remove_dir_all(p.dir.join(".git"));
            } else {
                git::unstage_all(&p.dir);
            }
        }
    }

    fn account_line(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| match &self.account {
            None => {
                ui.spinner();
                note(ui, "Проверяю вход в GitHub…", theme::TEXT_2);
            }
            Some(Ok(a)) => {
                ui.label(egui::RichText::new(format!("Аккаунт: {}", a.login)).strong());
                note(ui, "все новые репозитории — приватные, видишь только ты", theme::TEXT_2);
            }
            Some(Err(e)) => {
                ui.label(egui::RichText::new(e).color(theme::ORANGE));
                if ui.small_button("Проверить снова").clicked() {
                    self.account = None;
                    self.load_account();
                }
            }
        });
    }

    fn list_ui(&mut self, ui: &mut egui::Ui, root: &Path) {
        self.account_line(ui);
        if let Some((label, _, _)) = &self.job {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("{label}…"));
            });
        }
        ui.add_space(6.0);
        let list = RepoList::load(root);
        let (on_gh, local): (Vec<_>, Vec<_>) = list.repos.iter().cloned().partition(|r| self.statuses.get(&abs(root, &r.path)).is_some_and(|s| s.remote.is_some()));
        let mut action: Action = None;

        ui.label(egui::RichText::new("На GitHub").strong());
        if on_gh.is_empty() {
            note(ui, "Пока ничего. Загрузи проект из списка ниже.", theme::TEXT_2);
        }
        for r in &on_gh {
            let dir = abs(root, &r.path);
            let st = self.statuses.get(&dir).cloned().unwrap_or_default();
            theme::glass_card(ui, false, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&r.name).strong());
                    let col = if st.changes.is_empty() && st.ahead == 0 && st.behind == 0 { theme::GREEN } else { theme::ORANGE };
                    theme::pill(ui, &st.summary(), col);
                });
                note(ui, &r.path, theme::TEXT_2);
                ui.horizontal_wrapped(|ui| {
                    let busy = self.job.is_some();
                    if ui.add_enabled(!busy, egui::Button::new("Сохранить версию")).on_hover_text("Все изменения — одной версией с описанием, и сразу на GitHub").clicked() {
                        let d = dir.clone();
                        action = Some(Box::new(move |s: &mut Self| s.start_save(d)));
                    }
                    if st.behind > 0 && ui.add_enabled(!busy, egui::Button::new("Получить с GitHub")).clicked() {
                        let d = dir.clone();
                        action = Some(Box::new(move |s: &mut Self| s.run_job("Получаю с GitHub", move || git::pull(&d), None)));
                    }
                    if let Some(url) = &st.remote {
                        if ui.button("Открыть на GitHub").clicked() {
                            let _ = open::that_detached(url);
                        }
                    }
                });
            });
            ui.add_space(4.0);
        }

        ui.add_space(8.0);
        ui.label(egui::RichText::new("Ещё не на GitHub").strong());
        if local.is_empty() {
            note(ui, "Все проекты из списка уже на GitHub.", theme::TEXT_2);
        }
        for r in &local {
            let dir = abs(root, &r.path);
            theme::glass_card(ui, false, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&r.name).strong());
                    if !dir.is_dir() {
                        theme::pill(ui, "папки нет", theme::RED);
                    }
                });
                note(ui, &r.path, theme::TEXT_2);
                if !r.description.is_empty() {
                    note(ui, &r.description, theme::TEXT_2);
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(dir.is_dir() && self.job.is_none(), egui::Button::new("Загрузить на GitHub…")).clicked() {
                        let (d, n, desc) = (dir.clone(), r.name.clone(), r.description.clone());
                        action = Some(Box::new(move |s: &mut Self| s.start_publish(d, n, desc)));
                    }
                    if ui.small_button("Убрать из списка").on_hover_text("Только из этого списка — папка и файлы остаются").clicked() {
                        let (path, rt) = (r.path.clone(), root.to_path_buf());
                        action = Some(Box::new(move |_s: &mut Self| {
                            let mut l = RepoList::load(&rt);
                            l.repos.retain(|x| x.path != path);
                            let _ = l.save(&rt);
                        }));
                    }
                });
            });
            ui.add_space(4.0);
        }

        ui.add_space(8.0);
        ui.label(egui::RichText::new("Добавить проект").strong());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.add_path).hint_text("путь к папке, например 03_Music_Box\\music_box").desired_width(260.0));
            if ui.button("Добавить").clicked() {
                let p = abs(root, self.add_path.trim());
                if p.is_dir() {
                    let rel = p.strip_prefix(root).map(|x| x.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| p.display().to_string());
                    let name = git::repo_name(&p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                    let mut l = RepoList::load(root);
                    if !l.repos.iter().any(|x| x.path == rel) {
                        l.repos.push(RepoEntry { path: rel, name, description: String::new() });
                        let _ = l.save(root);
                    }
                    self.add_path.clear();
                    self.refresh(root, true);
                } else {
                    self.msg = Some(("Такой папки нет".into(), true));
                }
            }
        });
        note(ui, "Совет: сохраняй версию каждый раз, когда что-то заработало, — с понятным описанием.", theme::TEXT_2);
        if let Some(a) = action {
            a(self);
            self.refresh(root, true);
        }
    }

    fn publish_ui(&mut self, ui: &mut egui::Ui, root: &Path) {
        let Some(p) = &mut self.publish else { return };
        if let Some(rx) = &p.prep_rx {
            if let Ok(r) = rx.try_recv() {
                p.prep = Some(r);
                p.prep_rx = None;
            }
        }
        ui.label(egui::RichText::new("Загрузить на GitHub").heading());
        note(ui, &p.dir.display().to_string(), theme::TEXT_2);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Имя репозитория");
            ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(220.0));
        });
        ui.horizontal(|ui| {
            ui.label("Описание");
            ui.add(egui::TextEdit::singleline(&mut p.description).desired_width(260.0));
        });
        ui.add_space(6.0);
        let mut ready = false;
        let mut cancel = false;
        let mut go = false;
        match &p.prep {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    note(ui, "Проверяю файлы и ищу пароли…", theme::TEXT_2);
                });
            }
            Some(Err(e)) => {
                ui.label(egui::RichText::new(e).color(theme::RED));
            }
            Some(Ok(pr)) => {
                ui.label(format!("Попадёт файлов: {}", pr.files));
                note(ui, "Не попадут файлы из .gitignore: сборка, логи, архивы, secrets.h…", theme::TEXT_2);
                let mut blocked = false;
                if !pr.big.is_empty() {
                    blocked = true;
                    ui.label(egui::RichText::new("Файлы больше 95 МБ — GitHub их не примет, добавь в .gitignore:").color(theme::RED));
                    for (f, s) in &pr.big {
                        note(ui, &format!("{f} ({})", crate::backup::human(*s)), theme::RED);
                    }
                }
                if !pr.findings.is_empty() {
                    ui.label(egui::RichText::new(format!("Похоже на пароли ({}):", pr.findings.len())).color(theme::ORANGE));
                    for f in pr.findings.iter().take(12) {
                        note(ui, &format!("{}:{}   {}", f.file, f.line, f.text), theme::ORANGE);
                    }
                    if pr.findings.len() > 12 {
                        note(ui, &format!("…и ещё {}", pr.findings.len() - 12), theme::ORANGE);
                    }
                    note(ui, "Лучше вынести их в secrets.h (он в .gitignore). Если это не пароли — подтверди:", theme::TEXT_2);
                    ui.checkbox(&mut p.confirm_secrets, "Проверил, это не секреты — загружать");
                }
                if pr.old_history {
                    ui.checkbox(&mut p.restart_history, "Начать историю заново (старая останется на компьютере в .git_old_local — в ней могут быть пароли)");
                }
                ready = !blocked && (pr.findings.is_empty() || p.confirm_secrets) && pr.files > 0 && !p.name.trim().is_empty();
            }
        }
        ui.add_space(8.0);
        let mut public = false;
        if p.ask_public {
            ui.label(egui::RichText::new("Публичный репозиторий увидят все в интернете: код можно будет читать, скачивать и копировать.").color(theme::ORANGE));
            note(
                ui,
                "Потом его можно снова сделать приватным (Settings на github.com), но копии, которые кто-то успел скачать, останутся у них.",
                theme::TEXT_2,
            );
            ui.horizontal(|ui| {
                if ui.add_enabled(ready && self.job.is_none(), egui::Button::new(egui::RichText::new("Да, загрузить публично").strong().color(theme::ORANGE))).clicked() {
                    go = true;
                    public = true;
                }
                if ui.button("Назад").clicked() {
                    p.ask_public = false;
                }
            });
        } else {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(ready && self.job.is_none(), egui::Button::new(egui::RichText::new("Загрузить приватно").strong()))
                    .on_hover_text("Видишь только ты")
                    .clicked()
                {
                    go = true;
                }
                if ui
                    .add_enabled(ready && self.job.is_none(), egui::Button::new("Загрузить публично…"))
                    .on_hover_text("Увидят все — для программ, которые хочешь раздавать (как Верстак)")
                    .clicked()
                {
                    p.ask_public = true;
                }
                if ui.button("Отмена").clicked() {
                    cancel = true;
                }
            });
        }
        if let Some((label, _, _)) = &self.job {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("{label}… (большой проект — до пары минут)"));
            });
        }
        if cancel {
            self.cancel_publish();
            return;
        }
        if go {
            let (dir, name, desc) = (p.dir.clone(), p.name.trim().to_string(), p.description.clone());
            let restart = p.restart_history && p.prep.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|x| x.old_history));
            let rel = dir.strip_prefix(root).map(|x| x.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| dir.display().to_string());
            let entry = RepoEntry { path: rel, name: name.clone(), description: desc.clone() };
            let add = Some((dir.clone(), entry));
            self.run_job(
                "Загружаю на GitHub",
                move || {
                    if restart {
                        git::restart_history(&dir)?;
                    }
                    let acc = git::account()?;
                    let url = git::publish(&dir, "Первая версия", || git::create_repo(&name, &desc, !public), Some(&acc))?;
                    Ok(format!("Готово: {url} ({})", if public { "публичный" } else { "приватный" }))
                },
                add,
            );
        }
    }

    fn save_ui(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &mut self.save else { return };
        if let Some(rx) = &s.check_rx {
            if let Ok(r) = rx.try_recv() {
                s.findings = Some(r);
                s.check_rx = None;
            }
        }
        let st = git::status(&s.dir);
        ui.label(egui::RichText::new("Сохранить версию").heading());
        note(ui, &s.dir.display().to_string(), theme::TEXT_2);
        ui.add_space(6.0);
        if st.changes.is_empty() {
            note(ui, if st.ahead > 0 { "Новых изменений нет, но есть неотправленные версии — отправлю их на GitHub" } else { "Изменений нет — всё уже сохранено" }, theme::TEXT_2);
        } else {
            ui.label(format!("Изменено файлов: {}", st.changes.len()));
            egui::ScrollArea::vertical().id_salt("changes").max_height(140.0).show(ui, |ui| {
                for (code, f) in st.changes.iter().take(200) {
                    let (t, c) = match code.as_str() {
                        "A" | "??" => ("новый", theme::GREEN),
                        "D" => ("удалён", theme::RED),
                        "R" => ("переименован", theme::TEXT_2),
                        _ => ("изменён", theme::ORANGE),
                    };
                    ui.horizontal(|ui| {
                        theme::pill(ui, t, c);
                        note(ui, f, theme::TEXT);
                    });
                }
            });
        }
        ui.add_space(6.0);
        ui.label("Что поменял?");
        let r = ui.add(egui::TextEdit::multiline(&mut s.message).hint_text("Например: исправил расчёт цены за литр").desired_rows(2).desired_width(f32::INFINITY));
        if s.message.is_empty() && !r.has_focus() {
            r.request_focus();
        }
        let mut blocked = false;
        match &s.findings {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    note(ui, "Ищу пароли в изменениях…", theme::TEXT_2);
                });
                blocked = true;
            }
            Some(Err(e)) => {
                ui.label(egui::RichText::new(e).color(theme::RED));
                blocked = true;
            }
            Some(Ok(f)) if !f.is_empty() => {
                ui.label(egui::RichText::new(format!("Похоже на пароли ({}):", f.len())).color(theme::ORANGE));
                for x in f.iter().take(10) {
                    note(ui, &format!("{}:{}   {}", x.file, x.line, x.text), theme::ORANGE);
                }
                ui.checkbox(&mut s.confirm_secrets, "Проверил, это не секреты");
                blocked = !s.confirm_secrets;
            }
            _ => {}
        }
        let need_msg = !st.changes.is_empty();
        let ready = !blocked && (!need_msg || !s.message.trim().is_empty()) && (need_msg || st.ahead > 0);
        let mut go = false;
        let mut back = false;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(ready && self.job.is_none(), egui::Button::new(egui::RichText::new("Сохранить и отправить").strong())).clicked() {
                go = true;
            }
            if ui.button("Назад").clicked() {
                back = true;
            }
        });
        if let Some((label, _, _)) = &self.job {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("{label}…"));
            });
        }
        if !s.history.is_empty() {
            ui.add_space(8.0);
            egui::CollapsingHeader::new("Последние версии").default_open(false).show(ui, |ui| {
                for (id, date, msg) in &s.history {
                    note(ui, &format!("{date}  ·  {msg}  ({id})"), theme::TEXT_2);
                }
            });
        }
        if back {
            git::unstage_all(&s.dir);
            self.save = None;
            return;
        }
        if go {
            let (dir, msg) = (s.dir.clone(), s.message.trim().to_string());
            let msg = if msg.is_empty() { "Обновление".to_string() } else { msg };
            self.run_job(
                "Сохраняю версию",
                move || {
                    let acc = git::account().ok();
                    git::save_version(&dir, &msg, acc.as_ref())
                },
                None,
            );
        }
    }
}

