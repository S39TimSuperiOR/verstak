//! Git и GitHub: статус проекта, «Сохранить версию» (commit + push), первая загрузка в приватный репозиторий.
//! Пароли в коде ищутся перед каждым сохранением — с ними версия не уйдёт на GitHub, пока не подтвердишь.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub(crate) fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    cmd
}

/// git.exe: из PATH или оттуда, куда поставили Git for Windows
pub fn git_exe() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "git.exe" } else { "git" };
    if let Some(paths) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&paths) {
            let p = d.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let git = crate::actions::installed().into_iter().filter(|(name, _)| name == "Git" || name.starts_with("Git version"));
    git.map(|(_, d)| d.join("cmd").join(exe)).find(|p| p.is_file())
}

pub const NO_GIT: &str = "Нужна бесплатная программа Git for Windows: git-scm.com";
pub const GIT_SITE: &str = "https://git-scm.com/download/win";

pub struct Out {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Запустить git в папке. Кириллица в именах — как есть, длинные пути разрешены.
pub fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> Result<Out, String> {
    let exe = git_exe().ok_or(NO_GIT)?;
    let mut cmd = Command::new(exe);
    cmd.current_dir(dir)
        .args(["-c", "core.quotepath=false", "-c", "core.longpaths=true", "-c", "i18n.logOutputEncoding=utf-8"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        // `git status` не должен занимать index.lock: рядом может работать git из редактора
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C.UTF-8")
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hidden(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("git: {e}"))?;
    if let (Some(s), Some(mut si)) = (stdin, child.stdin.take()) {
        let _ = si.write_all(s.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| format!("git: {e}"))?;
    Ok(Out { ok: out.status.success(), stdout: String::from_utf8_lossy(&out.stdout).into_owned(), stderr: String::from_utf8_lossy(&out.stderr).into_owned() })
}

fn git_ok(dir: &Path, args: &[&str]) -> Result<String, String> {
    let o = git(dir, args, None)?;
    if o.ok {
        Ok(o.stdout)
    } else {
        let msg = if o.stderr.trim().is_empty() { o.stdout } else { o.stderr };
        Err(format!("git {}: {}", args.first().unwrap_or(&""), msg.trim()))
    }
}

// ------------------------------------------------------------------ статус

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// папка — корень репозитория
    pub repo: bool,
    pub branch: String,
    /// изменённые файлы: (код из git status, путь)
    pub changes: Vec<(String, String)>,
    pub ahead: u32,
    pub behind: u32,
    /// адрес на GitHub (без .git), если есть
    pub remote: Option<String>,
    /// есть ли хоть один коммит
    pub has_commits: bool,
}

impl Status {
    pub fn summary(&self) -> String {
        if !self.repo {
            return "не на GitHub".into();
        }
        if self.remote.is_none() {
            return "только на компьютере".into();
        }
        let mut s = Vec::new();
        if !self.changes.is_empty() {
            s.push(format!("{} изм.", self.changes.len()));
        }
        if self.ahead > 0 {
            s.push(format!("не отправлено: {}", self.ahead));
        }
        if self.behind > 0 {
            s.push(format!("на GitHub новее: {}", self.behind));
        }
        if s.is_empty() {
            "всё сохранено".into()
        } else {
            s.join(" · ")
        }
    }
}

pub fn status(dir: &Path) -> Status {
    if !dir.join(".git").exists() {
        return Status::default();
    }
    let mut st = Status { repo: true, ..Default::default() };
    let mut linked = false;
    if let Ok(out) = git_ok(dir, &["status", "--porcelain=v1", "-b", "-uall"]) {
        for line in out.lines() {
            if let Some(head) = line.strip_prefix("## ") {
                // «main...origin/main [ahead 1, behind 2]» или «No commits yet on main»
                let (name, rest) = head.split_once("...").unwrap_or((head, ""));
                st.branch = name.trim_start_matches("No commits yet on ").to_string();
                st.has_commits = !head.starts_with("No commits yet");
                linked = !rest.is_empty() && !rest.ends_with("[gone]");
                if let Some(i) = rest.find('[') {
                    for part in rest[i + 1..].trim_end_matches(']').split(", ") {
                        if let Some(n) = part.strip_prefix("ahead ") {
                            st.ahead = n.parse().unwrap_or(0);
                        }
                        if let Some(n) = part.strip_prefix("behind ") {
                            st.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
            } else if line.len() > 3 {
                st.changes.push((line[..2].trim().to_string(), line[3..].trim_matches('"').to_string()));
            }
        }
    }
    if let Ok(url) = git_ok(dir, &["remote", "get-url", "origin"]) {
        let u = url.trim().trim_end_matches(".git").to_string();
        if !u.is_empty() {
            st.remote = Some(u);
        }
    }
    if st.remote.is_some() && st.has_commits && !linked {
        // ветка ещё не связана с GitHub: git молчит о неотправленном, считаем сами
        if let Ok(n) = git_ok(dir, &["rev-list", "--count", "HEAD", "--not", "--remotes"]) {
            st.ahead = n.trim().parse().unwrap_or(0);
        }
    }
    st
}

/// Узнать, что нового на GitHub (файлы не меняются). Молча: без окна входа и без долгого ожидания
pub fn fetch(dir: &Path) {
    let _ = git(dir, &["-c", "credential.interactive=never", "-c", "http.lowSpeedLimit=1000", "-c", "http.lowSpeedTime=15", "fetch", "-q", "origin"], None);
}

/// push и pull: если связь пропала на минуту, git сдаётся, а не висит вечно
fn online(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_ok(dir, &[&["-c", "http.lowSpeedLimit=100", "-c", "http.lowSpeedTime=60"], args].concat())
}

/// «владелец/репозиторий» из адреса GitHub; для другого адреса — он сам, без логина и пароля
pub fn repo_slug(url: &str) -> String {
    let url = url.trim_end_matches(".git");
    match url.rsplit_once("github.com") {
        Some((_, path)) => path.trim_start_matches([':', '/']).to_string(),
        None => url.rsplit_once('@').map_or(url, |x| x.1).to_string(),
    }
}

/// Отвязать папку от GitHub: файлы и история остаются, проект можно загрузить как новый
pub fn unlink(dir: &Path) -> Result<String, String> {
    git_ok(dir, &["remote", "remove", "origin"])?;
    Ok("Папка больше не связана с этим репозиторием — теперь её можно загрузить как новый проект".into())
}

/// Объединение или перенос версий, начатый в редакторе и не законченный. Подготовка новой версии
/// стёрла бы его след, а файлы с метками «<<<<<<<» ушли бы на GitHub как готовые
fn unfinished(dir: &Path, st: &Status) -> Option<String> {
    let git_dir = PathBuf::from(git_ok(dir, &["rev-parse", "--absolute-git-dir"]).ok()?.trim());
    if ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply"].iter().any(|f| git_dir.join(f).exists()) {
        return Some("в редакторе начато и не закончено объединение версий (merge, rebase) — закончи его там, потом сохраняй".into());
    }
    let clash = st.changes.iter().find(|(code, _)| code.contains('U') || code == "AA" || code == "DD")?;
    Some(format!("в файле {} не выбрано, какой вариант оставить, — разреши конфликт в редакторе, потом сохраняй", clash.1))
}

// ------------------------------------------------------------------ поиск паролей

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub file: String,
    pub line: usize,
    /// строка с замаскированным значением
    pub text: String,
}

/// Пометка у находок из версий, которые ещё не отправлены: в самом файле этого уже нет
const PAST: &str = " (в прошлой версии)";

impl Finding {
    pub fn past(&self) -> bool {
        self.file.ends_with(PAST)
    }
}

/// Общеизвестные «пароли» мобильных APN и заглушки — не секреты
const NOT_SECRETS: &[&str] = &["beeline", "mts", "gdata", "internet", "ucell", "uzmobile", "perfectum", "humans", "password", "changeme", "change_me", "your_password", "yourpassword", "xxxx", "****", "secret", "null", "none", "test", "admin", "get", "post", "put", "patch", "delete", "head"];
const KEYWORDS: &[&str] = &["password", "passwd", "_pass", "pass_", "pwd", "secret", "token", "api_key", "apikey", "access_key", "private_key", "auth_key", "mqtt_user", "mqtt_pass", "passphrase"];
const TOKEN_PREFIXES: &[&str] = &["ghp_", "gho_", "github_pat_", "sk-", "xoxb-", "xoxp-", "AKIA", "AIza", "-----BEGIN RSA PRIVATE", "-----BEGIN OPENSSH PRIVATE", "-----BEGIN PRIVATE", "-----BEGIN EC PRIVATE"];

fn mask(line: &str) -> String {
    // "abcdef" → "ab…"
    let mut out = String::new();
    let mut inq = false;
    let mut n = 0;
    for c in line.chars() {
        if c == '"' {
            if inq {
                if n > 2 {
                    out.push('…');
                }
                n = 0;
            }
            inq = !inq;
            out.push(c);
            continue;
        }
        if inq {
            n += 1;
            if n <= 2 {
                out.push(c);
            }
        } else {
            out.push(c);
        }
    }
    out.chars().take(140).collect()
}

/// Строки, похожие на пароль/токен.
/// Ищем пары «имя → значение», где имя содержит password/token/secret…, а значение — непустая строка:
/// `#define WIFI_PASS "…"`, `password = "…"`, `"password": "…"`, `strcpy(apn_pass, "…")`, `PASSWORD=…` (.env),
/// а также известные форматы токенов (ghp_…, sk-…, закрытые ключи).
/// Похоже на настоящий токен: известное начало и за ним длинный хвост (не «ghp_…» из описания)
fn has_token(line: &str) -> bool {
    TOKEN_PREFIXES.iter().any(|p| {
        line.match_indices(p).any(|(i, _)| {
            if p.starts_with("-----") {
                // настоящий ключ PEM начинается с этой строки (возможно, в кавычках)
                return line[..i].trim().trim_matches(['"', '\'']).is_empty();
            }
            let tail = &line[i + p.len()..];
            tail.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').count() >= 16
        })
    })
}

/// Логин и пароль прямо в адресе: `mqtt://имя:пароль@сервер`
fn has_login(line: &str) -> bool {
    line.match_indices("://").any(|(i, _)| {
        let host = line[i + 3..].split(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '`' | '<' | '>')).next().unwrap_or("");
        host.rsplit_once('@').and_then(|(login, _)| login.split_once(':')).is_some_and(|(_, pass)| is_value(pass))
    })
}

pub fn scan_text(file: &str, text: &str) -> Vec<Finding> {
    let mut v = Vec::new();
    let yaml = file.ends_with(".yaml") || file.ends_with(".yml");
    for (i, line) in text.lines().enumerate() {
        // тесты Rust (модуль #[cfg(test)] в конце файла) — там выдуманные примеры паролей
        if file.ends_with(".rs") && line.trim() == "#[cfg(test)]" {
            break;
        }
        if line.len() > 2000 {
            continue;
        }
        if has_token(line) || has_login(line) || line_has_secret(line, yaml) {
            v.push(Finding { file: file.to_string(), line: i + 1, text: mask(line.trim()) });
        }
    }
    v
}

fn is_key(name: &str) -> bool {
    let n = name.to_lowercase();
    // «psk» — ключ Wi-Fi, но WIFI_AUTH_WPA2_PSK — всего лишь вид защиты
    KEYWORDS.iter().any(|k| n.contains(k)) || n.ends_with("pass") || (n.ends_with("psk") && !n.contains("auth"))
}

fn is_value(val: &str) -> bool {
    let l = val.to_lowercase();
    val.chars().count() >= 4
        && !val.contains([' ', '{', '\\'])
        // подстановки: "%s", "$PASS", "${PASS}"
        && !val.starts_with('$')
        && !["%s", "%d", "%u", "%x", "%(", "%.", "%-", "${", "$("].iter().any(|t| val.contains(t))
        && !NOT_SECRETS.contains(&l.as_str())
        && !l.contains("change")
        && !l.contains("your")
        && !l.starts_with('<')
        && !l.chars().all(|c| c == '*' || c == 'x' || c == '.')
        // русские слова — подписи в интерфейсе («показать»), а не пароли
        && !val.chars().any(|c| ('\u{400}'..='\u{4FF}').contains(&c))
}

/// Имена, к которым может относиться значение: `pass =`, `char pass[] =`, `cfg["pass"] =`, `let pass: &str =`
fn names_before(s: &str) -> Vec<String> {
    let word = |s: &str| -> String {
        let t = s.trim_end().trim_end_matches(['"', '\'']);
        let n = t.chars().rev().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')).map(char::len_utf8).sum::<usize>();
        t[t.len() - n..].to_string()
    };
    let mut t = s.trim_end();
    let mut out = Vec::new();
    while let Some(i) = t.strip_suffix(']').and_then(|x| x.rfind('[')) {
        let inside = t[i + 1..t.len() - 1].trim();
        if inside.starts_with(['"', '\'']) {
            out.push(word(inside));
        }
        t = t[..i].trim_end();
    }
    out.push(word(t));
    if let Some((name, _type)) = t.rsplit_once(':') {
        out.push(word(name));
    }
    out
}

/// Строковые значения в строке кода: (позиция кавычки, текст)
fn literals(line: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut it = line.char_indices();
    while let Some((start, q)) = it.next() {
        if q != '"' && q != '\'' {
            continue;
        }
        let mut esc = false;
        for (i, c) in it.by_ref() {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == q {
                out.push((start, &line[start + 1..i]));
                break;
            }
        }
    }
    out
}

/// Вызовы, где пароль — просто строка по счёту: WiFi.begin("сеть", "пароль"), connect("имя", "логин", "пароль")
const WIFI_CALLS: &[(&str, usize)] = &[("wifi.begin(", 1), ("softap(", 1), (".addap(", 1), (".connect(", 2)];

fn line_has_secret(line: &str, yaml: bool) -> bool {
    let lits = literals(line);
    for (start, lit) in &lits {
        let b = line[..*start].trim_end();
        // что связывает имя и значение
        let keys = if let Some(x) = b.strip_suffix(['=', ':', ',']) {
            names_before(x)
        } else if b.trim_start().trim_start_matches('/').trim_start().starts_with("#define") {
            names_before(b)
        } else {
            Vec::new()
        };
        if keys.iter().any(|k| is_key(k)) && is_value(lit) && !(b.ends_with(',') && !b.contains('(')) {
            return true;
        }
    }
    let low = line.to_lowercase();
    if low.len() == line.len() {
        // имя вызова внутри кавычек — это просто текст, а не вызов
        let quoted = |at: usize| lits.iter().any(|(i, v)| (i + 1..=i + v.len()).contains(&at));
        for (call, n) in WIFI_CALLS {
            for (at, _) in low.match_indices(call).filter(|(at, _)| !quoted(*at)) {
                if lits.iter().filter(|(i, _)| *i >= at).nth(*n).is_some_and(|(_, v)| is_value(v)) {
                    return true;
                }
            }
        }
    }
    // .env / ini: PASSWORD=значение, yaml: password: значение
    if !line.contains(['"', '\'']) {
        let l = line.trim_start().trim_start_matches(['#', ';']).trim_start();
        let l = if yaml { l.trim_start_matches("- ") } else { l };
        if let Some((k, val)) = l.split_once('=').or(l.split_once(": ").filter(|_| yaml)) {
            let (k, val) = (k.trim(), val.trim());
            if !k.contains(' ') && is_key(k) && is_value(val) && !val.contains(['(', ';', ')']) {
                return true;
            }
        }
    }
    false
}

/// Что уйдёт на GitHub после `git add -A`: при первой загрузке — все файлы проекта, потом — всё, чем папка отличается от GitHub
/// (так проверятся и версии, сделанные мимо Верстака и ещё не отправленные)
fn outgoing(dir: &Path, all: bool, online: bool) -> Result<Vec<String>, String> {
    let changed = ["diff", "--cached", "--name-only", "--diff-filter=ACMR", "-z"];
    let every = || git_ok(dir, &["ls-files", "-z"]);
    let out = if all {
        every()?
    } else {
        // ветка ещё не связана с GitHub — с чем сравнивать, неизвестно, поэтому смотрим все файлы
        git_ok(dir, &[&changed[..], &["@{upstream}"]].concat()).or_else(|_| if online { every() } else { git_ok(dir, &changed) })?
    };
    Ok(out.split('\0').filter(|s| !s.is_empty()).map(String::from).collect())
}

/// Строки, похожие на пароли, в этих файлах
fn scan_files(dir: &Path, names: &[String]) -> Vec<Finding> {
    let mut out = Vec::new();
    for name in names {
        let p = dir.join(name);
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        if meta.len() > 5_000_000 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else { continue };
        if bytes.iter().take(4096).any(|b| *b == 0) {
            continue; // двоичный файл
        }
        out.extend(scan_text(name, &String::from_utf8_lossy(&bytes)));
    }
    out
}

/// Пароли из версий, которые ещё не отправлены: из файлов их уже убрали, но вместе с историей они тоже уйдут
fn scan_unsent(dir: &Path) -> Vec<Finding> {
    let log = git_ok(dir, &["log", "-p", "-U0", "--no-color", "--no-ext-diff", "--no-textconv", "--format=", "HEAD", "--not", "--remotes"]).unwrap_or_default();
    let (mut out, mut file, mut line) = (Vec::new(), String::new(), 0);
    for l in log.lines() {
        if let Some(name) = l.strip_prefix("+++ ") {
            file = name.trim_matches('"').trim_start_matches("b/").to_string();
        } else if let Some(at) = l.strip_prefix("@@ ") {
            // «@@ -3 +7,2 @@» — дальше идут строки с седьмой
            line = at.split('+').nth(1).and_then(|s| s.split([',', ' ']).next()).and_then(|s| s.parse().ok()).unwrap_or(1);
        } else if let Some(text) = l.strip_prefix('+') {
            out.extend(scan_text(&file, text).into_iter().map(|f| Finding { file: format!("{file}{PAST}"), line, ..f }));
            line += 1;
        }
    }
    out
}

/// Файлы больше 95 МБ GitHub не примет
fn big_files(dir: &Path, names: &[String]) -> Vec<(String, u64)> {
    names.iter().filter_map(|n| std::fs::metadata(dir.join(n)).ok().map(|m| (n.clone(), m.len()))).filter(|(_, s)| *s > 95_000_000).collect()
}

/// Папки внутри проекта, где свой git: на GitHub вместо их файлов попадёт только ссылка
fn nested(dir: &Path) -> Vec<String> {
    let known = std::fs::read_to_string(dir.join(".gitmodules")).unwrap_or_default();
    let known: Vec<&str> = known.lines().filter_map(|l| l.trim().strip_prefix("path")).map(|l| l.trim_start_matches([' ', '=']).trim()).collect();
    let list = git_ok(dir, &["ls-files", "-s", "-z"]).unwrap_or_default();
    list.split('\0').filter(|l| l.starts_with("160000 ")).filter_map(|l| l.split_once('\t')).map(|(_, p)| p.to_string()).filter(|p| !known.contains(&p.as_str())).collect()
}

// ------------------------------------------------------------------ GitHub API

/// Входа нет или он больше не действует — помогает `login`
pub const NO_LOGIN: &str = "Нет входа в GitHub";
pub const OLD_LOGIN: &str = "GitHub не принял прежний вход — войди заново";

/// Войти в GitHub: окно входа открывает Git for Windows, он же и запоминает вход
pub fn login() -> Result<(), String> {
    if git(&std::env::temp_dir(), &["credential-manager", "github", "login"], None)?.ok {
        return Ok(());
    }
    Err(format!("{NO_LOGIN}: окно входа закрыто или не открылось. Можно и в терминале: git credential-manager github login"))
}

/// Токен, который сохранил Git Credential Manager при входе в GitHub (нигде не храним)
pub fn github_token() -> Result<String, String> {
    let o = git(&std::env::temp_dir(), &["credential", "fill"], Some("protocol=https\nhost=github.com\n\n"))?;
    o.stdout
        .lines()
        .find_map(|l| l.strip_prefix("password="))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| NO_LOGIN.into())
}

pub(crate) fn curl() -> &'static str {
    if cfg!(windows) {
        "curl.exe"
    } else {
        "curl"
    }
}

/// Запрос к api.github.com. Токен передаётся curl через stdin, а не в командной строке.
pub fn api(token: &str, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    let mut cmd = Command::new(curl());
    cmd.args(["-sS", "--connect-timeout", "15", "--max-time", "60", "-X", method, "-H", "@-", "-H", "Accept: application/vnd.github+json", "-H", "X-GitHub-Api-Version: 2022-11-28", "-H", "User-Agent: Verstak", "-w", "\n%{http_code}"]);
    let tmp = body.map(|b| {
        let p = std::env::temp_dir().join(format!("verstak-gh-{}.json", std::process::id()));
        let _ = std::fs::write(&p, b);
        p
    });
    if let Some(p) = &tmp {
        cmd.args(["-H", "Content-Type: application/json", "--data-binary"]).arg(format!("@{}", p.display()));
    }
    cmd.arg(format!("https://api.github.com{path}")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hidden(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("curl: {e}"))?;
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(format!("Authorization: Bearer {token}\n").as_bytes());
    }
    let mut out = String::new();
    if let Some(mut so) = child.stdout.take() {
        let _ = so.read_to_string(&mut out);
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if let Some(p) = tmp {
        let _ = std::fs::remove_file(p); // наш временный файл с описанием репозитория
    }
    if !status.success() && out.is_empty() {
        return Err("Нет связи с GitHub (curl). Проверь интернет".into());
    }
    let (body, code) = out.rsplit_once('\n').unwrap_or(("", out.as_str()));
    Ok((code.trim().parse().unwrap_or(0), body.to_string()))
}

pub(crate) fn json_str(body: &str, key: &str) -> Option<String> {
    // простой разбор "key": "value" (ответы GitHub — плоский JSON на верхнем уровне)
    let pat = format!("\"{key}\":");
    let i = body.find(&pat)? + pat.len();
    let rest = body[i..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut s = String::new();
    let mut esc = false;
    for c in rest.chars() {
        if esc {
            s.push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == '"' {
            break;
        } else {
            s.push(c);
        }
    }
    Some(s)
}

fn json_esc(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '"' => "\\\"".to_string(),
            '\\' => "\\\\".to_string(),
            '\n' => "\\n".to_string(),
            c if (c as u32) < 0x20 => String::new(),
            c => c.to_string(),
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct Account {
    pub login: String,
    pub name: String,
    pub id: String,
}

pub fn account() -> Result<Account, String> {
    let token = github_token()?;
    let (code, body) = api(&token, "GET", "/user", None)?;
    match code {
        200 => {}
        401 => return Err(OLD_LOGIN.into()),
        c => return Err(format!("GitHub ответил ошибкой {c} — попробуй позже")),
    }
    let id = body.split("\"id\":").nth(1).map(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect()).unwrap_or_default();
    Ok(Account { login: json_str(&body, "login").unwrap_or_default(), name: json_str(&body, "name").unwrap_or_default(), id })
}

/// Создать репозиторий (приватный или публичный); вернуть https-адрес для push
pub fn create_repo(name: &str, description: &str, private: bool) -> Result<String, String> {
    let token = github_token()?;
    let body = format!(
        "{{\"name\":\"{}\",\"description\":\"{}\",\"private\":{private},\"has_wiki\":false,\"auto_init\":false}}",
        json_esc(name),
        json_esc(description)
    );
    let (code, resp) = api(&token, "POST", "/user/repos", Some(&body))?;
    match code {
        201 => json_str(&resp, "clone_url").ok_or_else(|| "GitHub не вернул адрес репозитория".into()),
        422 => Err(format!("На GitHub уже есть репозиторий «{name}» — выбери другое имя")),
        401 | 403 => Err("GitHub не разрешил создать репозиторий — войди заново: git credential-manager github login".into()),
        c => Err(format!("GitHub ответил {c}: {}", json_str(&resp, "message").unwrap_or_default())),
    }
}

// ------------------------------------------------------------------ действия

/// Имя репозитория из названия папки: латиница, цифры, - _ .
pub fn repo_name(folder: &str) -> String {
    const MAP: &[(&str, &str)] = &[
        ("а", "a"), ("б", "b"), ("в", "v"), ("г", "g"), ("д", "d"), ("е", "e"), ("ё", "e"), ("ж", "zh"), ("з", "z"), ("и", "i"), ("й", "y"), ("к", "k"), ("л", "l"), ("м", "m"), ("н", "n"), ("о", "o"), ("п", "p"), ("р", "r"), ("с", "s"), ("т", "t"), ("у", "u"), ("ф", "f"), ("х", "h"), ("ц", "ts"), ("ч", "ch"), ("ш", "sh"), ("щ", "sch"), ("ъ", ""), ("ы", "y"), ("ь", ""), ("э", "e"), ("ю", "yu"), ("я", "ya"),
    ];
    let mut s = String::new();
    for c in folder.to_lowercase().chars() {
        let cs = c.to_string();
        if let Some((_, l)) = MAP.iter().find(|(r, _)| *r == cs) {
            s.push_str(l);
        } else if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
            s.push(c);
        } else {
            s.push('-');
        }
    }
    let mut out = String::new();
    for c in s.chars() {
        if c == '-' && out.ends_with('-') {
            continue;
        }
        out.push(c);
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "project".into()
    } else {
        out
    }
}

/// Снять всё с «подготовки к версии» (файлы на диске не трогаются).
/// Нужно перед каждым `git add -A`: если файл добавили в .gitignore после прошлой проверки, он не должен уйти на GitHub.
pub fn unstage_all(dir: &Path) {
    let _ = unstage(dir);
}

fn unstage(dir: &Path) -> Result<(), String> {
    let st = status(dir);
    if let Some(why) = unfinished(dir, &st) {
        return Err(why);
    }
    if st.has_commits {
        let _ = git(dir, &["reset", "-q"], None);
    } else {
        let _ = git(dir, &["rm", "-r", "-q", "--cached", "--ignore-unmatch", "."], None);
    }
    Ok(())
}

/// Пометить к сохранению всё, что не в .gitignore
pub fn stage_all(dir: &Path) -> Result<(), String> {
    unstage(dir)?;
    git_ok(dir, &["add", "-A"]).map(|_| ())
}

/// Что уйдёт на GitHub и что с этим не так
#[derive(Clone, Default)]
pub struct Check {
    pub status: Status,
    pub files: usize,
    pub findings: Vec<Finding>,
    pub big: Vec<(String, u64)>,
    /// папки со своим git внутри: их файлы на GitHub не попадут
    pub nested: Vec<String>,
    /// в папке уже был git без GitHub (старая история)
    pub old_history: bool,
}

/// `git add -A` и проверки. Ничего не отправляет. `all` — первая загрузка: проверяем все файлы, а не только изменённые
pub fn check(dir: &Path, all: bool) -> Result<Check, String> {
    stage_all(dir)?;
    let st = status(dir);
    let names = outgoing(dir, all, st.remote.is_some())?;
    let mut findings = scan_files(dir, &names);
    if !all && st.remote.is_some() && st.ahead > 0 {
        let new: Vec<Finding> = scan_unsent(dir).into_iter().filter(|f| !findings.iter().any(|x| x.text == f.text && f.file.starts_with(&x.file))).collect();
        findings.extend(new);
    }
    Ok(Check { status: st, files: names.len(), findings, big: big_files(dir, &names), nested: nested(dir), old_history: false })
}

/// С чего начинается .gitignore, если его в проекте нет: без него на GitHub ушло бы всё подряд, вместе с паролями
const IGNORE: &str = "\
# Пароли и ключи: на GitHub им не место
.env
.env.*
!.env.example
secrets.h
secrets.json
secrets.yaml
credentials.json
*.pem

# Чужие библиотеки и сборка: их скачают или соберут заново
node_modules/
venv/
.venv/
__pycache__/
*.pyc
.gradle/
.pio/

# Редакторы и система
.vs/
.idea/
Thumbs.db
desktop.ini
.DS_Store
";

fn ignore_text(dir: &Path) -> String {
    let made: Vec<String> = crate::project::made_dirs(dir).into_iter().filter(|d| !IGNORE.lines().any(|l| l == d)).collect();
    if made.is_empty() { IGNORE.into() } else { format!("{IGNORE}\n# Создаёт сборка этого проекта\n{}\n", made.join("\n")) }
}

/// Загрузку отменили — убираем .gitignore, который сами и добавили
pub fn drop_ignore(dir: &Path) {
    let gi = dir.join(".gitignore");
    if std::fs::read_to_string(&gi).is_ok_and(|t| t == ignore_text(dir)) {
        let _ = std::fs::remove_file(gi);
    }
}

/// Подготовить папку к первой загрузке: git init и .gitignore (если их нет) и проверки
pub fn prepare(dir: &Path) -> Result<Check, String> {
    // уже связана с GitHub — значит, прошлая загрузка оборвалась на отправке: её продолжаем, а не начинаем заново
    let st = status(dir);
    let old_history = st.has_commits && st.remote.is_none();
    if !dir.join(".git").exists() {
        git_ok(dir, &["init", "-b", "main"])?;
    }
    let gi = dir.join(".gitignore");
    if !gi.exists() {
        std::fs::write(&gi, ignore_text(dir)).map_err(|e| format!("Не удалось создать .gitignore: {e}"))?;
    }
    Ok(Check { old_history, ..check(dir, true)? })
}

/// Перед самым сохранением проверяем ещё раз: пока окно было открыто, файлы могли поменяться.
/// `seen` — строки, которые человек уже видел и подтвердил.
fn recheck(dir: &Path, all: bool, seen: &[Finding]) -> Result<(), String> {
    let c = check(dir, all)?;
    if let (Some((f, _)), true) = (c.big.first(), all || c.status.remote.is_some()) {
        return Err(format!("файл {f} больше 95 МБ, GitHub его не примет — добавь его в .gitignore"));
    }
    match c.findings.iter().filter(|f| !seen.contains(f)).count() {
        0 => Ok(()),
        n => Err(format!("файлы успели поменяться, и в них появились строки, похожие на пароли ({n}) — проверь их и повтори")),
    }
}

fn ensure_identity(dir: &Path, acc: Option<&Account>) -> Result<(), String> {
    let name = git(dir, &["config", "user.name"], None)?.stdout.trim().to_string();
    let email = git(dir, &["config", "user.email"], None)?.stdout.trim().to_string();
    if name.is_empty() || email.is_empty() {
        let acc = acc.ok_or("Не знаю имя для версий: нет входа в GitHub")?;
        let n = if acc.name.is_empty() { acc.login.clone() } else { acc.name.clone() };
        // почта GitHub «noreply» — настоящий адрес не светится в истории
        let e = format!("{}+{}@users.noreply.github.com", acc.id, acc.login);
        git_ok(dir, &["config", "user.name", &n])?;
        git_ok(dir, &["config", "user.email", &e])?;
    }
    Ok(())
}

/// Старую локальную историю (в ней могут быть пароли) — в сторону, начинаем заново. Ничего не удаляется.
pub fn restart_history(dir: &Path) -> Result<PathBuf, String> {
    let dst = crate::shelf::free_path(dir, ".git_old_local");
    std::fs::rename(dir.join(".git"), &dst).map_err(|e| format!("Не удалось отложить старую историю: {e}"))?;
    let fresh = || {
        // отложенная история не должна попасть на GitHub
        let gi = dir.join(".gitignore");
        let cur = std::fs::read(&gi).unwrap_or_default();
        if !String::from_utf8_lossy(&cur).lines().any(|l| l.trim() == "/.git_old_local*/") {
            // дописываем в конец: сам файл может быть в любой кодировке
            let sep = if cur.is_empty() || cur.ends_with(b"\n") { "" } else { "\n" };
            let mut f = std::fs::OpenOptions::new().append(true).create(true).open(&gi).map_err(|e| e.to_string())?;
            f.write_all(format!("{sep}\n# старая локальная история (до GitHub)\n/.git_old_local*/\n").as_bytes()).map_err(|e| e.to_string())?;
        }
        git_ok(dir, &["init", "-b", "main"])?;
        stage_all(dir)
    };
    match fresh() {
        Ok(()) => Ok(dst),
        Err(e) => {
            undo_restart(dir, &dst);
            Err(e)
        }
    }
}

/// Загрузка не удалась, на GitHub ничего не создано — возвращаем прежнюю историю на место
pub fn undo_restart(dir: &Path, old: &Path) {
    let git = dir.join(".git");
    if status(dir).remote.is_some() {
        return; // репозиторий уже создан: новую историю осталось только дослать
    }
    let junk = crate::shelf::free_path(dir, ".git_old_local");
    if (!git.exists() || std::fs::rename(&git, &junk).is_ok()) && std::fs::rename(old, &git).is_ok() {
        let _ = std::fs::remove_dir_all(junk); // только что созданная история: в ней лишь то, что и так лежит в папке
    }
}

/// Первая загрузка: коммит, приватный репозиторий на GitHub, push.
/// `create_remote` — создать репозиторий и вернуть адрес (в тестах — локальная папка).
pub fn publish(dir: &Path, message: &str, create_remote: impl FnOnce() -> Result<String, String>, acc: Option<&Account>, seen: &[Finding]) -> Result<String, String> {
    ensure_identity(dir, acc)?;
    recheck(dir, true, seen)?;
    let staged = git(dir, &["diff", "--cached", "--quiet"], None)?;
    if !staged.ok {
        git_ok(dir, &["commit", "-q", "-m", message])?;
    }
    let st = status(dir);
    if !st.has_commits {
        return Err("Нечего загружать — в папке нет файлов (или все в .gitignore)".into());
    }
    let url = match st.remote {
        Some(_) => git_ok(dir, &["remote", "get-url", "origin"])?.trim().to_string(),
        None => {
            let u = create_remote()?;
            git_ok(dir, &["remote", "add", "origin", &u])?;
            u
        }
    };
    let branch = if st.branch.is_empty() { "main".to_string() } else { st.branch };
    online(dir, &["push", "-u", "origin", &branch]).map_err(push_hint)?;
    Ok(url.trim_end_matches(".git").to_string())
}

/// «Сохранить версию»: всё изменённое → коммит → push (если есть GitHub)
pub fn save_version(dir: &Path, message: &str, acc: Option<&Account>, seen: &[Finding]) -> Result<String, String> {
    ensure_identity(dir, acc)?;
    recheck(dir, false, seen)?;
    let staged = git(dir, &["diff", "--cached", "--quiet"], None)?;
    let mut done = Vec::new();
    if !staged.ok {
        git_ok(dir, &["commit", "-q", "-m", message])?;
        done.push("версия сохранена");
    }
    if status(dir).remote.is_some() {
        online(dir, &["push", "-u", "origin", "HEAD"]).map_err(push_hint)?;
        done.push("отправлена на GitHub");
    }
    if done.is_empty() {
        Ok("Изменений нет — всё уже сохранено".into())
    } else {
        let s = done.join(" и ");
        let mut c = s.chars();
        Ok(c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or(s))
    }
}

/// Забрать с GitHub изменения, сделанные на другом компьютере (только если нет конфликтов)
pub fn pull(dir: &Path) -> Result<String, String> {
    online(dir, &["pull", "--ff-only"]).map_err(|e| {
        if e.contains("Not possible to fast-forward") || e.contains("diverging") {
            "И здесь, и на GitHub есть новые версии — сначала сохрани свои, потом объединим вручную".into()
        } else {
            e
        }
    })?;
    Ok("Получено с GitHub".into())
}

fn push_hint(e: String) -> String {
    // про размер — первым: такой отказ GitHub тоже помечает словом «rejected»
    if e.contains("too large") || e.contains("GH001") {
        "GitHub не принимает файлы больше 100 МБ — добавь такие файлы в .gitignore".into()
    } else if e.contains("rejected") || e.contains("fetch first") {
        "GitHub отклонил: там есть версии, которых нет здесь. Нажми «Получить» и сохрани снова".into()
    } else if e.contains("Authentication") || e.contains("could not read Username") || e.contains("403") {
        "Нет доступа к GitHub. В терминале: git credential-manager github login".into()
    } else {
        e
    }
}

/// История версий: (короткий id, дата, описание)
pub fn log(dir: &Path, n: usize) -> Vec<(String, String, String)> {
    let Ok(out) = git_ok(dir, &["log", &format!("-{n}"), "--date=format:%d.%m.%Y %H:%M", "--pretty=format:%h\x1f%ad\x1f%s"]) else { return Vec::new() };
    out.lines()
        .filter_map(|l| {
            let mut p = l.split('\x1f');
            Some((p.next()?.to_string(), p.next()?.to_string(), p.next()?.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_passwords_not_placeholders() {
        let src = r#"
#define CONFIG_WIFI_SSID            "MyHomeWiFi"
#define CONFIG_WIFI_PASSWORD        "q7Lm2xPz9w"
#define CONFIG_MQTT_PASSWORD        ""
#define WIFI_PASS                   "CHANGE_ME"
strcpy(apn_pass, "beeline");
const char *t = "ghp_abcdefghijklmnop1234";
printf("password: %s", pwd);
nvs_set_str(handle, "wifi_pass", g_config.wifi_password);
MQTT_PASS=supersecret
API_KEY = os.getenv("KEY")
"#;
        let f = scan_text("cfg.h", src);
        let lines: Vec<usize> = f.iter().map(|x| x.line).collect();
        assert_eq!(lines, vec![3, 7, 10], "{f:#?}");
        // те же пароли, записанные по-другому
        for bad in [
            "char pass[] = \"q7Lm2xPz9w\";",
            "const char wifi_password[32] = \"q7Lm2xPz9w\";",
            "WiFi.begin(\"MyHomeWiFi\", \"q7Lm2xPz9w\");",
            "client.connect(\"esp32\", \"user1\", \"q7Lm2xPz9w\")",
            "// #define WIFI_PASS \"q7Lm2xPz9w\"",
            "// password = \"q7Lm2xPz9w\"",
            "cfg[\"password\"] = \"q7Lm2xPz9w\"",
            "let password: &str = \"q7Lm2xPz9w\";",
            "PASSWORD = \"q7%Lm$2x\"",
        ] {
            assert_eq!(scan_text("a.c", bad).len(), 1, "{bad}");
        }
        for bad in ["client.setServer(\"mqtt://user1:q7Lm2xPz9w@broker.local:1883\")", "DATABASE=postgres://app:q7Lm2xPz9w@db/main", "passphrase = \"q7Lm2xPz9w\"", "wifi_psk = \"q7Lm2xPz9w\""] {
            assert_eq!(scan_text("a.c", bad).len(), 1, "{bad}");
        }
        assert_eq!(scan_text("secrets.yaml", "wifi_password: q7Lm2xPz9w\nssid: MyHome\napi_key: !secret key\n- token: q7Lm2xPz9w\n").iter().map(|f| f.line).collect::<Vec<_>>(), [1, 4]);
        for good in ["mqtt://user:password@host", "http://localhost:8080/@x", "url = \"ssh://git@github.com:22/a\"", "[WIFI_AUTH_WPA2_PSK] = \"WPA2-PSK\",", "password: str", "https://user:${PASS}@host"] {
            assert!(scan_text("a.c", good).is_empty(), "{good}");
        }
        for good in ["WiFi.begin(ssid, pass);", "WiFi.begin(\"MyHomeWiFi\", pass);", "printf(\"token=%s\", \"x\");", "mysql -p \"$DB_PASSWORD\"", "db.connect(\"host\", port)", "[(\"wifi.begin(\", 1), (\"softap(\", 1), (\".addap(\", 1)]"] {
            assert!(scan_text("a.c", good).is_empty(), "{good}");
        }
        assert!(f[0].text.contains("\"q7…\""), "{}", f[0].text);
        assert!(!f[0].text.contains("Lm2xPz9w"));
    }

    #[test]
    fn no_false_alarms_in_ordinary_code() {
        let src = "/// форматы токенов (ghp_…, sk-…)\nlet (code, resp) = api(&token, \"POST\", \"/user/repos\", Some(&body))?;\nui.checkbox(&mut self.show_pass, \"показать\");\nlet t = \"ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ012345\";\n#[cfg(test)]\nconst P: &str = \"WIFI_PASS=abcd1234\";\n";
        let f = scan_text("x.rs", src);
        let lines: Vec<usize> = f.iter().map(|x| x.line).collect();
        assert_eq!(lines, vec![4], "{f:?}");
        // не .rs — тесты не отрезаются
        assert_eq!(scan_text("x.c", "#[cfg(test)]\n#define WIFI_PASS \"abcd1234\"\n").len(), 1);
    }

    #[test]
    fn repo_addresses() {
        for u in ["https://github.com/tim/box.git", "git@github.com:tim/box.git", "https://tim:token@github.com/tim/box", "ssh://git@github.com/tim/box"] {
            assert_eq!(repo_slug(u), "tim/box", "{u}");
        }
        assert_eq!(repo_slug("https://tim:token@git.example.org/box.git"), "git.example.org/box");
    }

    #[test]
    fn names() {
        assert_eq!(repo_name("Music Box"), "music-box");
        assert_eq!(repo_name("ESP32_RS-27 (из V64g)"), "esp32_rs-27-iz-v64g");
        assert_eq!(repo_name("Верстак"), "verstak");
    }

    /// Проект без .gitignore: ни чужие библиотеки, ни сборка, ни .env на GitHub уйти не должны
    #[test]
    fn first_upload_brings_its_own_gitignore() {
        if git_exe().is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("verstak_ignore_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (file, text) in [
            ("package.json", "{}"),
            ("index.js", "x"),
            (".env", "TOKEN=q7Lm2xPz9w"),
            ("node_modules/a/index.js", "x"),
            ("dist/app.js", "x"),
            ("tools/bin/run.js", "x"),
            ("myenv/pyvenv.cfg", "x"),
        ] {
            let p = dir.join(file);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let names = || git_ok(&dir, &["ls-files"]).unwrap().lines().map(String::from).collect::<Vec<_>>();
        let c = prepare(&dir).unwrap();
        assert_eq!((names(), c.files, c.findings.len()), ([".gitignore", "index.js", "package.json", "tools/bin/run.js"].map(String::from).to_vec(), 4, 0));
        // передумали — файла как не было, а поправленный человеком остаётся
        let gi = dir.join(".gitignore");
        drop_ignore(&dir);
        assert!(!gi.exists());
        prepare(&dir).unwrap();
        std::fs::write(&gi, std::fs::read_to_string(&gi).unwrap() + "*.bak\n").unwrap();
        drop_ignore(&dir);
        assert!(gi.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn status_parse_and_publish_to_local_remote() {
        if git_exe().is_none() {
            return;
        }
        let root = std::env::temp_dir().join(format!("verstak_git_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let proj = root.join("Проект");
        let bare = root.join("remote.git");
        std::fs::create_dir_all(proj.join("main")).unwrap();
        std::fs::write(proj.join("main/main.c"), "int main(){}\n").unwrap();
        std::fs::write(proj.join("main/secrets.h"), "#define WIFI_PASS \"realpass1\"\n").unwrap();
        std::fs::write(proj.join(".gitignore"), "secrets.h\nbuild/\n").unwrap();
        std::fs::create_dir_all(proj.join("build")).unwrap();
        std::fs::write(proj.join("build/x.bin"), [0u8; 10]).unwrap();
        assert!(!status(&proj).repo);
        let p = prepare(&proj).unwrap();
        assert_eq!(p.files, 2, "main.c и .gitignore; secrets.h и build/ не попадают");
        assert!(p.findings.is_empty(), "{:?}", p.findings);
        git_ok(&root, &["init", "-q", "--bare", "remote.git"]).unwrap();
        let acc = Account { login: "tester".into(), name: "Тест".into(), id: "1".into() };
        let url = publish(&proj, "Первая версия", || Ok(bare.display().to_string()), Some(&acc), &[]).unwrap();
        assert!(url.ends_with("remote"), "{url}");
        let st = status(&proj);
        assert!(st.has_commits && st.changes.is_empty() && st.ahead == 0, "{st:?}");
        assert_eq!(st.summary(), "всё сохранено");
        // правка → видно изменение → сохранить версию
        std::fs::write(proj.join("main/main.c"), "int main(){return 0;}\n").unwrap();
        std::fs::write(proj.join("Заметки.md"), "# идея\n").unwrap();
        let st = status(&proj);
        assert_eq!(st.changes.len(), 2, "{st:?}");
        assert!(st.changes.iter().any(|(_, f)| f == "Заметки.md"), "кириллица без кавычек и кодов: {st:?}");
        assert_eq!(save_version(&proj, "Правка", Some(&acc), &[]).unwrap(), "Версия сохранена и отправлена на GitHub");
        assert_eq!(save_version(&proj, "Пусто", Some(&acc), &[]).unwrap(), "Отправлена на GitHub");
        let lg = log(&proj, 5);
        assert_eq!(lg[0].2, "Правка");
        assert_eq!(lg.len(), 2);
        // файл добавили в .gitignore уже после проверки — в версию он не попадает
        std::fs::write(proj.join("tmp.log"), "x").unwrap();
        git_ok(&proj, &["add", "-A"]).unwrap();
        std::fs::write(proj.join(".gitignore"), "secrets.h\nbuild/\n*.log\n").unwrap();
        save_version(&proj, "Игнор", Some(&acc), &[]).unwrap();
        assert!(!git_ok(&proj, &["ls-files"]).unwrap().contains("tmp.log"));
        // старая история откладывается и не попадает в новую
        let p2 = root.join("старый");
        std::fs::create_dir_all(&p2).unwrap();
        std::fs::write(p2.join("a.c"), "x").unwrap();
        git_ok(&p2, &["init", "-q", "-b", "master"]).unwrap();
        git_ok(&p2, &["-c", "user.name=a", "-c", "user.email=a@b", "add", "-A"]).unwrap();
        git_ok(&p2, &["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-qm", "old"]).unwrap();
        // первая загрузка папки со своей историей: проверяются все файлы, а не только новые
        std::fs::write(p2.join("old.h"), "#define WIFI_PASS \"q7Lm2xPz9w\"\n").unwrap();
        git_ok(&p2, &["-c", "user.name=a", "-c", "user.email=a@b", "add", "-A"]).unwrap();
        git_ok(&p2, &["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-qm", "old2"]).unwrap();
        let c = prepare(&p2).unwrap();
        assert!(c.old_history && c.files == 3 && c.findings.len() == 1, "{} файлов, {:?}", c.files, c.findings);
        // загрузка сорвалась — прежняя история снова на месте; .gitignore не в UTF-8 остаётся как был
        let cp1251 = b"build/\n\xF1\xE1\xEE\xF0\xEA\xE0/".to_vec();
        std::fs::write(p2.join(".gitignore"), &cp1251).unwrap();
        let old = restart_history(&p2).unwrap();
        assert!(std::fs::read(p2.join(".gitignore")).unwrap().starts_with(&cp1251));
        assert!(log(&p2, 5).is_empty());
        undo_restart(&p2, &old);
        assert_eq!(log(&p2, 5).len(), 2);
        assert!(!old.exists() && !p2.join(".git_old_local (2)").exists());
        let old = restart_history(&p2).unwrap();
        assert!(old.join("HEAD").exists());
        let staged = git_ok(&p2, &["diff", "--cached", "--name-only"]).unwrap();
        assert!(staged.contains("a.c") && staged.contains(".gitignore") && !staged.contains("git_old"), "{staged}");
        // пароль в новом файле — находится до коммита, и без подтверждения версия не сохранится
        std::fs::write(proj.join("main/cfg.h"), "#define MQTT_PASSWORD \"1e2f3a4b\"\n").unwrap();
        let c = check(&proj, false).unwrap();
        assert_eq!(c.findings.len(), 1);
        assert!(save_version(&proj, "Пароль", Some(&acc), &[]).unwrap_err().contains("пароли"));
        assert!(save_version(&proj, "Не пароль", Some(&acc), &c.findings).is_ok());
        // версия, сделанная мимо Верстака и ещё не отправленная, тоже проверяется
        std::fs::write(proj.join("main/cfg2.h"), "#define MQTT_PASSWORD \"9z8y7x6w\"\n").unwrap();
        git_ok(&proj, &["add", "-A"]).unwrap();
        git_ok(&proj, &["commit", "-qm", "мимо"]).unwrap();
        assert_eq!(check(&proj, false).unwrap().findings.len(), 1);
        // пароль из файла убрали, но он остался в неотправленной версии
        std::fs::write(proj.join("main/cfg2.h"), "#define MQTT_PASSWORD PASS\n").unwrap();
        let c = check(&proj, false).unwrap();
        assert_eq!(c.findings.iter().map(|f| (f.file.as_str(), f.line)).collect::<Vec<_>>(), [("main/cfg2.h (в прошлой версии)", 1)]);
        std::fs::write(proj.join("main/cfg2.h"), "#define MQTT_PASSWORD \"9z8y7x6w\"\n").unwrap();
        // новая ветка без связи с GitHub: неотправленное видно
        git_ok(&proj, &["switch", "-qc", "new"]).unwrap();
        assert_eq!(status(&proj).ahead, 1);
        assert!(!check(&proj, false).unwrap().findings.is_empty(), "у новой ветки проверяются все файлы");
        // незаконченное объединение версий не трогаем
        unstage_all(&proj);
        std::fs::write(proj.join(".git/MERGE_HEAD"), git_ok(&proj, &["rev-parse", "HEAD"]).unwrap()).unwrap();
        assert!(check(&proj, false).is_err_and(|e| e.contains("объединение")));
        unstage_all(&proj);
        assert!(proj.join(".git/MERGE_HEAD").exists());
        std::fs::remove_file(proj.join(".git/MERGE_HEAD")).unwrap();
        // папка со своим git внутри: предупреждаем, что её файлы не попадут
        let inner = proj.join("lib");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("x.c"), "x").unwrap();
        git_ok(&inner, &["init", "-q", "-b", "main"]).unwrap();
        git_ok(&inner, &["-c", "user.name=a", "-c", "user.email=a@b", "add", "-A"]).unwrap();
        git_ok(&inner, &["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-qm", "x"]).unwrap();
        assert_eq!(check(&proj, false).unwrap().nested, vec!["lib".to_string()]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod scan_real {
    /// VERSTAK_SCAN_DIR=папка — проверить все текстовые файлы в ней
    #[test]
    #[ignore]
    fn scan_dir() {
        let root = std::path::PathBuf::from(std::env::var("VERSTAK_SCAN_DIR").unwrap());
        let mut stack = vec![root.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Ok(b) = std::fs::read(&p) {
                    if !b.iter().take(4096).any(|x| *x == 0) {
                        for f in super::scan_text(&p.strip_prefix(&root).unwrap().display().to_string(), &String::from_utf8_lossy(&b)) {
                            println!("{}:{}  {}", f.file, f.line, f.text);
                        }
                    }
                }
            }
        }
    }
}
