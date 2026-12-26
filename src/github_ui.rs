//! Окно «GitHub»: какие проекты на GitHub, «Сохранить версию», первая загрузка в приватный репозиторий.
//! Список проектов — в файле `<папка проектов>/.verstak-github.toml` (переезжает вместе с проектами).

use crate::git::{self, Account, Check, Finding, Status};
use crate::project::Project;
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
        crate::safe::save_toml(&root.join(LIST_FILE), self, "# Проекты, которые Верстак ведёт на GitHub (правится из окна «GitHub»)\n\n")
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

/// Путь для списка: относительно папки проектов, а если папка не в ней — полный
fn rel(root: &Path, dir: &Path) -> String {
    dir.strip_prefix(root).map(|x| x.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| dir.display().to_string())
}

struct PublishDlg {
    dir: PathBuf,
    name: String,
    description: String,
    created_git: bool,
    created_ignore: bool,
    check: Checking,
    restart_history: bool,
    confirm_secrets: bool,
    /// нажали «Загрузить публично» — показываем предупреждение и ждём подтверждения
    ask_public: bool,
}

struct SaveDlg {
    dir: PathBuf,
    message: String,
    check: Checking,
    confirm_secrets: bool,
    history: Vec<(String, String, String)>,
}

/// Проверка файлов перед отправкой: идёт в фоне, потом готовый ответ
enum Checking {
    Wait(Receiver<Result<Check, String>>),
    Done(Result<Check, String>),
}

impl Checking {
    fn start(f: impl FnOnce() -> Result<Check, String> + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        Checking::Wait(rx)
    }
    /// Ответ, если он уже есть
    fn poll(&mut self) -> Option<&Result<Check, String>> {
        if let Checking::Wait(rx) = self {
            match rx.try_recv() {
                Ok(r) => *self = Checking::Done(r),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => *self = Checking::Done(Err("Проверка файлов прервалась — открой окно ещё раз".into())),
            }
        }
        match self {
            Checking::Done(r) => Some(r),
            Checking::Wait(_) => None,
        }
    }
    /// Строки, похожие на пароли, которые человек видел перед подтверждением
    fn seen(&self) -> Vec<Finding> {
        match self {
            Checking::Done(Ok(c)) => c.findings.clone(),
            _ => Vec::new(),
        }
    }
}

type JobRx = Receiver<Result<String, String>>;
type Job = (String, JobRx, Option<(PathBuf, RepoEntry)>);
type Action = Option<Box<dyn FnOnce(&mut GitHubUi)>>;

#[derive(Default)]
pub struct GitHubUi {
    pub open: bool,
    account: Option<Result<Account, String>>,
    account_rx: Option<Receiver<Result<Account, String>>>,
    /// открыто окно входа GitHub
    signing: bool,
    pub statuses: HashMap<PathBuf, Status>,
    status_rx: Option<Receiver<Vec<(PathBuf, Status)>>>,
    last_refresh: Option<Instant>,
    /// окно только что открыли — спросить у GitHub, нет ли там нового
    want_fetch: bool,
    publish: Option<PublishDlg>,
    save: Option<SaveDlg>,
    job: Option<Job>,
    pub msg: Option<(String, bool)>,
}

fn note(ui: &mut egui::Ui, t: &str, c: egui::Color32) {
    ui.add(egui::Label::new(egui::RichText::new(t).small().color(c)).wrap());
}

/// Карточка во всю ширину окна
fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    theme::card_frame(ui, |ui| {
        egui::Frame::new().inner_margin(8).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            add(ui)
        });
    });
}

/// Крутилка с подписью: что-то идёт в фоне
fn waiting(ui: &mut egui::Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        note(ui, text, theme::text_2());
    });
}

/// Что нашла проверка. Возвращает true, если отправлять нельзя
fn problems(ui: &mut egui::Ui, c: &Check, sending: bool, confirmed: &mut bool) -> bool {
    let mut blocked = false;
    if !c.big.is_empty() && sending {
        blocked = true;
        ui.label(egui::RichText::new("Файлы больше 95 МБ — GitHub их не примет, добавь в .gitignore:").color(theme::red()));
        for (f, s) in c.big.iter().take(8) {
            note(ui, &format!("{f} ({})", crate::backup::human(*s)), theme::red());
        }
    }
    if !c.nested.is_empty() {
        ui.label(egui::RichText::new("Внутри есть папки со своим git — их файлы на GitHub не попадут, только ссылка:").color(theme::orange()));
        for f in c.nested.iter().take(8) {
            note(ui, f, theme::orange());
        }
    }
    if !c.findings.is_empty() {
        ui.label(egui::RichText::new(format!("Похоже на пароли ({}):", c.findings.len())).color(theme::orange()));
        for f in c.findings.iter().take(12) {
            note(ui, &format!("{}:{}   {}", f.file, f.line, f.text), theme::orange());
        }
        if c.findings.len() > 12 {
            note(ui, &format!("…и ещё {}", c.findings.len() - 12), theme::orange());
        }
        if c.findings.iter().any(|f| !f.past()) {
            note(ui, "Лучше держать их в отдельном файле и вписать его в .gitignore: .env у программы, secrets.h у прошивки.", theme::text_2());
        }
        let past = c.findings.iter().any(|f| f.past());
        if past {
            note(ui, "Пароль из прошлой версии уйдёт вместе с историей, хотя в файле его уже нет. Смени его там, где он действует, — тогда отправлять можно.", theme::text_2());
        }
        ui.checkbox(confirmed, if past { "Проверил: это не пароли или они уже не действуют" } else { "Проверил, это не пароли" });
        blocked |= !*confirmed;
    }
    blocked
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
        if !force && !self.want_fetch && self.last_refresh.is_some_and(|t| t.elapsed().as_secs() < 15) {
            return;
        }
        self.last_refresh = Some(Instant::now());
        let news = std::mem::take(&mut self.want_fetch);
        let dirs: Vec<PathBuf> = RepoList::load(root).repos.iter().map(|r| abs(root, &r.path)).collect();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let all = || dirs.iter().filter(|d| d.is_dir()).map(|d| (d.clone(), git::status(d))).collect::<Vec<_>>();
            let now = all();
            let on_gh: Vec<PathBuf> = now.iter().filter(|(_, s)| s.remote.is_some()).map(|(d, _)| d.clone()).collect();
            if tx.send(now).is_err() || !news || on_gh.is_empty() {
                return;
            }
            // сначала показали то, что известно, теперь спрашиваем GitHub: версии с другого компьютера видны только так
            std::thread::scope(|s| {
                for d in &on_gh {
                    s.spawn(move || git::fetch(d));
                }
            });
            let _ = tx.send(all());
        });
        self.status_rx = Some(rx);
    }

    fn poll(&mut self) {
        while let Some(rx) = &self.status_rx {
            match rx.try_recv() {
                Ok(v) => self.statuses = v.into_iter().collect(),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => self.status_rx = None,
            }
        }
        if let Some(rx) = &self.account_rx {
            if let Ok(a) = rx.try_recv() {
                self.account = Some(a);
                self.account_rx = None;
            }
        }
    }

    /// Узнать, кто вошёл; `login` — сначала показать окно входа GitHub
    fn load_account(&mut self, login: bool) {
        if self.account_rx.is_some() {
            return;
        }
        (self.account, self.signing) = (None, login);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let signed = if login { git::login() } else { Ok(()) };
            let _ = tx.send(signed.and_then(|()| git::account()));
        });
        self.account_rx = Some(rx);
    }

    /// Статус для карточки проекта: репозиторий в этой папке, над ней или под ней
    pub fn status_for(&self, project: &Path) -> Option<(&PathBuf, &Status)> {
        self.statuses.iter().find(|(d, _)| d.as_path() == project).or_else(|| self.statuses.iter().find(|(d, _)| d.starts_with(project) || project.starts_with(d)))
    }

    pub fn show(&mut self) {
        self.open = true;
        self.want_fetch = true;
        if self.account.is_none() {
            self.load_account(false);
        }
    }

    /// Закрыть окно крестиком или Esc: подготовленное к отправке снимается, файлы на диске не трогаются.
    /// Если загрузка уже идёт — она продолжится, и окно откроется с тем же экраном.
    pub fn close(&mut self) {
        self.open = false;
        if self.job.is_none() {
            self.cancel_publish();
            self.cancel_save();
        }
    }

    /// Открыть первую загрузку проекта
    pub fn open_add(&mut self, root: &Path, dir: PathBuf) {
        self.show();
        if self.job.is_none() {
            self.add(root, dir);
        }
    }

    /// Папку, которой ещё нет на GitHub, готовим к первой загрузке; уже связанную — берём в список
    fn add(&mut self, root: &Path, dir: PathBuf) {
        if root.starts_with(&dir) {
            self.msg = Some(("Здесь все проекты сразу — выбери папку одного из них".into(), true));
            return;
        }
        let Some(url) = git::status(&dir).remote else {
            let name = git::repo_name(&dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
            self.start_publish(dir, name, String::new());
            return;
        };
        // показываем настоящее имя и говорим, куда уйдут версии
        let repo = git::repo_slug(&url);
        self.msg = Some((format!("Эта папка уже связана с репозиторием {repo} — версии пойдут туда"), false));
        let path = rel(root, &dir);
        let mut l = RepoList::load(root);
        if !l.repos.iter().any(|x| x.path == path) {
            l.repos.push(RepoEntry { path, name: repo.rsplit('/').next().unwrap_or(&repo).to_string(), description: String::new() });
            let _ = l.save(root);
        }
        self.refresh(root, true);
    }

    /// Открыть «Сохранить версию» для папки
    pub fn open_save(&mut self, dir: PathBuf) {
        self.show();
        if self.job.is_none() {
            self.start_save(dir);
        }
    }

    fn start_save(&mut self, dir: PathBuf) {
        let d = dir.clone();
        let history = git::log(&dir, 8);
        self.save = Some(SaveDlg { dir, message: String::new(), check: Checking::start(move || git::check(&d, false)), confirm_secrets: false, history });
    }

    fn start_publish(&mut self, dir: PathBuf, name: String, description: String) {
        let (created_git, created_ignore) = (!dir.join(".git").exists(), !dir.join(".gitignore").exists());
        let d = dir.clone();
        self.publish = Some(PublishDlg { dir, name, description, created_git, created_ignore, check: Checking::start(move || git::prepare(&d)), restart_history: true, confirm_secrets: false, ask_public: false });
    }

    /// После неудачи проверяем файлы заново: причина могла быть в них
    fn check_again(&mut self) {
        if let Some(s) = &mut self.save {
            let d = s.dir.clone();
            s.check = Checking::start(move || git::check(&d, false));
            s.confirm_secrets = false;
        }
        if let Some(p) = &mut self.publish {
            let d = p.dir.clone();
            p.check = Checking::start(move || git::prepare(&d));
            p.confirm_secrets = false;
            p.ask_public = false;
        }
    }

    fn run_job(&mut self, label: &str, f: impl FnOnce() -> Result<String, String> + Send + 'static, add: Option<(PathBuf, RepoEntry)>) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        self.job = Some((label.to_string(), rx, add));
    }

    pub fn ui(&mut self, ctx: &egui::Context, root: &Path, projects: &[Project]) {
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
                    Err(e) => {
                        self.msg = Some((format!("{label}: {e}"), true));
                        self.check_again();
                    }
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
        let title = match (&self.publish, &self.save) {
            (Some(_), _) => "Загрузить на GitHub",
            (_, Some(_)) => "Сохранить версию",
            _ => "GitHub",
        };
        let open = theme::dialog(ctx, title, 560.0, None, |ui| {
            if self.publish.is_some() {
                self.publish_ui(ui, root);
            } else if self.save.is_some() {
                self.save_ui(ui);
            } else {
                self.list_ui(ui, root, projects);
            }
        });
        if !open {
            self.close();
        }
    }

    fn cancel_save(&mut self) {
        if let Some(s) = self.save.take() {
            git::unstage_all(&s.dir);
        }
    }

    fn cancel_publish(&mut self) {
        if let Some(p) = self.publish.take() {
            if p.created_git && !git::status(&p.dir).has_commits {
                // папку .git, которую создали только что и в которой ещё нет версий, убираем — как будто ничего не было
                let _ = std::fs::remove_dir_all(p.dir.join(".git"));
            } else {
                git::unstage_all(&p.dir);
            }
            if p.created_ignore {
                git::drop_ignore(&p.dir);
            }
        }
    }

    fn account_line(&mut self, ui: &mut egui::Ui) {
        let mut ask = None;
        ui.horizontal_wrapped(|ui| match &self.account {
            None => {
                ui.spinner();
                note(ui, if self.signing { "Войди в окне GitHub, которое сейчас откроется…" } else { "Проверяю вход в GitHub…" }, theme::text_2());
            }
            Some(Ok(a)) => note(ui, &format!("Аккаунт {} · новые репозитории — приватные, их видишь только ты", a.login), theme::text_2()),
            Some(Err(e)) => {
                note(ui, e, theme::orange());
                if e.starts_with(git::NO_LOGIN) || e == git::OLD_LOGIN {
                    ask = theme::primary_button(ui, "Войти").clicked().then_some(true);
                } else {
                    if e == git::NO_GIT && theme::primary_button(ui, "Скачать Git").on_hover_text(git::GIT_SITE).clicked() {
                        let _ = open::that_detached(git::GIT_SITE);
                    }
                    ask = theme::ghost_button(ui, "Проверить снова").clicked().then_some(false);
                }
            }
        });
        if let Some(login) = ask {
            self.load_account(login);
        }
    }

    fn list_ui(&mut self, ui: &mut egui::Ui, root: &Path, projects: &[Project]) {
        self.account_line(ui);
        if let Some((label, _, _)) = &self.job {
            waiting(ui, &format!("{label}…"));
        }
        ui.add_space(6.0);
        let list = RepoList::load(root);
        let (on_gh, local): (Vec<_>, Vec<_>) = list.repos.iter().cloned().partition(|r| self.statuses.get(&abs(root, &r.path)).is_some_and(|s| s.remote.is_some()));
        let busy = self.job.is_some();
        let mut action: Action = None;

        theme::section(ui, "На GitHub");
        if on_gh.is_empty() {
            let text = if list.repos.is_empty() {
                "Пока ничего. Выбери проект — Верстак загрузит его в приватный репозиторий, и у каждой версии будет копия вне этого компьютера."
            } else if self.statuses.is_empty() {
                "Смотрю, что уже загружено…"
            } else {
                "Пока ничего. Загрузи проект из списка ниже."
            };
            note(ui, text, theme::text_2());
        }
        for r in &on_gh {
            let dir = abs(root, &r.path);
            let st = self.statuses.get(&dir).cloned().unwrap_or_default();
            let repo = st.remote.as_deref().map(git::repo_slug).unwrap_or_default();
            // папку скопировали вместе с её .git: обе пишут в один репозиторий
            let twin = on_gh.iter().find(|x| x.path != r.path && self.statuses.get(&abs(root, &x.path)).and_then(|s| s.remote.as_deref()).is_some_and(|u| git::repo_slug(u) == repo));
            card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&r.name).font(theme::semi(14.0)));
                    let col = if st.changes.is_empty() && st.ahead == 0 && st.behind == 0 { theme::green() } else { theme::orange() };
                    theme::pill(ui, &st.summary(), col);
                });
                note(ui, &format!("{} → {repo}", r.path), theme::text_2());
                if let Some(x) = twin {
                    note(ui, &format!("В этот же репозиторий отправляется «{}». Если эта папка — копия, отдели её, иначе версии двух проектов смешаются.", x.path), theme::orange());
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        // есть что сохранить — кнопка главная
                        let b = if st.changes.is_empty() && st.ahead == 0 { theme::ghost_button(ui, "Сохранить версию") } else { theme::primary_button(ui, "Сохранить версию") };
                        if b.on_hover_text("Все изменения — одной версией с описанием, и сразу на GitHub").clicked() {
                            let d = dir.clone();
                            action = Some(Box::new(move |s: &mut Self| s.start_save(d)));
                        }
                        if st.behind > 0 && theme::primary_button(ui, "Получить").on_hover_text("На GitHub есть версии новее — забрать их сюда").clicked() {
                            let d = dir.clone();
                            action = Some(Box::new(move |s: &mut Self| s.run_job("Получаю с GitHub", move || git::pull(&d), None)));
                        }
                    });
                    if let Some(url) = &st.remote {
                        if theme::ghost_button(ui, "Открыть на GitHub").clicked() {
                            let _ = open::that_detached(if url.contains("github.com") { format!("https://github.com/{repo}") } else { url.clone() });
                        }
                    }
                    if twin.is_some() && theme::ghost_button(ui, "Отделить").on_hover_text("Только убрать связь с GitHub: файлы и история версий останутся").clicked() {
                        let d = dir.clone();
                        action = Some(Box::new(move |s: &mut Self| s.run_job("Отделяю", move || git::unlink(&d), None)));
                    }
                });
            });
        }

        if !local.is_empty() {
            ui.add_space(8.0);
            theme::section(ui, "Ещё не на GitHub");
        }
        for r in &local {
            let dir = abs(root, &r.path);
            card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&r.name).font(theme::semi(14.0)));
                    if !dir.is_dir() {
                        theme::pill(ui, "папки нет", theme::red());
                    }
                });
                note(ui, &r.path, theme::text_2());
                if !r.description.is_empty() {
                    note(ui, &r.description, theme::text_2());
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled_ui(dir.is_dir() && !busy, |ui| theme::ghost_button(ui, "Загрузить на GitHub…")).inner.clicked() {
                        let (d, n, desc) = (dir.clone(), r.name.clone(), r.description.clone());
                        action = Some(Box::new(move |s: &mut Self| s.start_publish(d, n, desc)));
                    }
                    if theme::text_button(ui, "", "Убрать из списка").on_hover_text("Только из этого списка — папка и файлы остаются").clicked() {
                        let (path, rt) = (r.path.clone(), root.to_path_buf());
                        action = Some(Box::new(move |_s: &mut Self| {
                            let mut l = RepoList::load(&rt);
                            l.repos.retain(|x| x.path != path);
                            let _ = l.save(&rt);
                        }));
                    }
                });
            });
        }

        ui.add_space(8.0);
        theme::section(ui, "Добавить проект");
        // проекты Верстак уже знает: искать папку в Проводнике не нужно
        let taken: Vec<PathBuf> = list.repos.iter().map(|r| abs(root, &r.path)).collect();
        let ours: Vec<&Project> = projects.iter().filter(|p| !p.holds_projects && !taken.iter().any(|d| p.path.starts_with(d) || d.starts_with(&p.path))).collect();
        let mut picked = None;
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                if !ours.is_empty() {
                    let label = "Выбрать из проектов";
                    let r = if list.repos.is_empty() { theme::primary_button(ui, label) } else { theme::ghost_button(ui, label) };
                    egui::Popup::menu(&r).show(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        egui::ScrollArea::vertical().max_height(320.0).min_scrolled_height(320.0).show(ui, |ui| {
                            for p in &ours {
                                if theme::menu_item(ui, theme::ic::FOLDER, &p.title()).on_hover_text(&p.rel).clicked() {
                                    picked = Some(p.path.clone());
                                }
                            }
                        });
                    });
                }
                if theme::ghost_button(ui, "Другая папка…").clicked() {
                    picked = crate::platform::pick_folder("Папка проекта", root);
                }
            });
        });
        if let Some(dir) = picked {
            let rt = root.to_path_buf();
            action = Some(Box::new(move |s: &mut Self| s.add(&rt, dir)));
        }
        note(ui, "Совет: сохраняй версию каждый раз, когда что-то заработало, — с понятным описанием.", theme::text_2());
        if let Some(a) = action {
            a(self);
            self.refresh(root, true);
        }
    }

    fn publish_ui(&mut self, ui: &mut egui::Ui, root: &Path) {
        let Some(p) = &mut self.publish else { return };
        let busy = self.job.is_some();
        note(ui, &p.dir.display().to_string(), theme::text_2());
        ui.add_space(6.0);
        ui.add_enabled_ui(!busy, |ui| {
            theme::hint(ui, "Имя на GitHub");
            ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(f32::INFINITY));
            theme::hint(ui, "Описание");
            ui.add(egui::TextEdit::singleline(&mut p.description).desired_width(f32::INFINITY));
        });
        ui.add_space(6.0);
        let mut ready = false;
        let mut old_history = false;
        match p.check.poll() {
            None => waiting(ui, "Проверяю файлы и ищу пароли…"),
            Some(Err(e)) => note(ui, e, theme::red()),
            Some(Ok(c)) => {
                ui.label(format!("Попадёт файлов: {}", c.files));
                let ignored = if p.created_ignore {
                    "Добавил в проект файл .gitignore: пароли (.env, secrets.h), скачанные библиотеки и сборка на GitHub не попадут. Его можно поправить."
                } else {
                    "Не попадёт то, что перечислено в файле .gitignore проекта."
                };
                note(ui, ignored, theme::text_2());
                let blocked = problems(ui, c, true, &mut p.confirm_secrets);
                old_history = c.old_history;
                if old_history {
                    ui.checkbox(&mut p.restart_history, "Начать историю заново");
                    note(ui, "Старая останется на компьютере в .git_old_local. В старых версиях могут быть пароли, а их Верстак не проверяет.", theme::text_2());
                }
                ready = !blocked && c.files > 0 && !p.name.trim().is_empty();
            }
        }
        ui.add_space(8.0);
        let ready = ready && !busy;
        let (mut public, mut go, mut cancel) = (false, false, false);
        if p.ask_public {
            ui.label(egui::RichText::new("Публичный репозиторий увидят все в интернете: код можно будет читать, скачивать и копировать.").color(theme::orange()));
            note(ui, "Потом его можно снова сделать приватным (Settings на github.com), но копии, которые кто-то успел скачать, останутся у них.", theme::text_2());
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled_ui(ready, |ui| theme::danger_button(ui, "Да, загрузить публично")).inner.clicked() {
                    go = true;
                    public = true;
                }
                if theme::ghost_button(ui, "Назад").clicked() {
                    p.ask_public = false;
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(ready, |ui| {
                    go = theme::primary_button(ui, "Загрузить приватно").on_hover_text("Видишь только ты").clicked();
                    if theme::ghost_button(ui, "Загрузить публично…").on_hover_text("Увидят все — для того, чем хочешь поделиться").clicked() {
                        p.ask_public = true;
                    }
                });
                cancel = ui.add_enabled_ui(!busy, |ui| theme::ghost_button(ui, "Отмена")).inner.clicked();
            });
        }
        if let Some((label, _, _)) = &self.job {
            waiting(ui, &format!("{label}… (большой проект — до пары минут)"));
        }
        if cancel {
            self.cancel_publish();
            return;
        }
        if go {
            let (dir, name, desc, seen) = (p.dir.clone(), p.name.trim().to_string(), p.description.clone(), p.check.seen());
            let restart = p.restart_history && old_history;
            let entry = RepoEntry { path: rel(root, &dir), name: name.clone(), description: desc.clone() };
            let add = Some((dir.clone(), entry));
            self.run_job(
                "Загружаю на GitHub",
                move || {
                    let acc = git::account()?;
                    let old = if restart { Some(git::restart_history(&dir)?) } else { None };
                    let done = git::publish(&dir, "Первая версия", || git::create_repo(&name, &desc, !public), Some(&acc), &seen);
                    if let (Err(_), Some(old)) = (&done, old) {
                        git::undo_restart(&dir, &old);
                    }
                    Ok(format!("Готово: {} ({})", done?, if public { "публичный" } else { "приватный" }))
                },
                add,
            );
        }
    }

    fn save_ui(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &mut self.save else { return };
        let busy = self.job.is_some();
        note(ui, &s.dir.display().to_string(), theme::text_2());
        if let Checking::Done(Ok(Check { status: Status { remote: Some(url), .. }, .. })) = &s.check {
            note(ui, &format!("Уйдёт в {}", git::repo_slug(url)), theme::text_2());
        }
        ui.add_space(6.0);
        let mut ready = false;
        match s.check.poll() {
            None => waiting(ui, "Смотрю, что изменилось, и ищу пароли…"),
            Some(Err(e)) => note(ui, e, theme::red()),
            Some(Ok(c)) => {
                let st = &c.status;
                let changed = !st.changes.is_empty();
                if changed {
                    ui.label(format!("Изменено файлов: {}", st.changes.len()));
                    egui::ScrollArea::vertical().id_salt("changes").max_height(140.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for (code, f) in st.changes.iter().take(200) {
                            let (t, col) = match code.as_str() {
                                "A" | "??" => ("новый", theme::green()),
                                "D" => ("удалён", theme::red()),
                                "R" => ("переименован", theme::text_2()),
                                _ => ("изменён", theme::orange()),
                            };
                            ui.horizontal(|ui| {
                                theme::pill(ui, t, col);
                                ui.add(egui::Label::new(egui::RichText::new(f).small()).truncate());
                            });
                        }
                    });
                    ui.add_space(6.0);
                    ui.label("Что поменял?");
                    let r = ui.add_enabled(!busy, egui::TextEdit::multiline(&mut s.message).hint_text("Например: исправил расчёт цены за литр").desired_rows(2).desired_width(f32::INFINITY));
                    if s.message.is_empty() && !r.has_focus() {
                        r.request_focus();
                    }
                } else {
                    note(ui, if st.ahead > 0 { "Новых изменений нет, но есть неотправленные версии — отправлю их на GitHub" } else { "Изменений нет — всё уже сохранено" }, theme::text_2());
                }
                let blocked = problems(ui, c, st.remote.is_some(), &mut s.confirm_secrets);
                ready = !blocked && if changed { !s.message.trim().is_empty() } else { st.ahead > 0 };
            }
        }
        ui.add_space(6.0);
        let (mut go, mut back) = (false, false);
        ui.horizontal(|ui| {
            go = ui.add_enabled_ui(ready && !busy, |ui| theme::primary_button(ui, "Сохранить и отправить")).inner.clicked();
            back = ui.add_enabled_ui(!busy, |ui| theme::ghost_button(ui, "Назад")).inner.clicked();
        });
        if let Some((label, _, _)) = &self.job {
            waiting(ui, &format!("{label}…"));
        }
        if !s.history.is_empty() {
            ui.add_space(8.0);
            egui::CollapsingHeader::new("Последние версии").default_open(false).show(ui, |ui| {
                for (id, date, msg) in &s.history {
                    note(ui, &format!("{date}  ·  {msg}  ({id})"), theme::text_2());
                }
            });
        }
        if back {
            self.cancel_save();
            return;
        }
        if go {
            let (dir, msg, seen) = (s.dir.clone(), s.message.trim().to_string(), s.check.seen());
            let msg = if msg.is_empty() { "Обновление".to_string() } else { msg };
            self.run_job(
                "Сохраняю версию",
                move || {
                    let acc = git::account().ok();
                    git::save_version(&dir, &msg, acc.as_ref(), &seen)
                },
                None,
            );
        }
    }
}
