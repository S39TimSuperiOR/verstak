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

/// git.exe: из PATH или стандартной папки Git for Windows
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
    for base in ["C:\\Program Files\\Git\\cmd", "C:\\Program Files (x86)\\Git\\cmd"] {
        let p = PathBuf::from(base).join(exe);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub struct Out {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Запустить git в папке. Кириллица в именах — как есть, длинные пути разрешены.
pub fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> Result<Out, String> {
    let exe = git_exe().ok_or("Git не установлен. Поставь Git for Windows: https://git-scm.com")?;
    let mut cmd = Command::new(exe);
    cmd.current_dir(dir)
        .args(["-c", "core.quotepath=false", "-c", "core.longpaths=true", "-c", "i18n.logOutputEncoding=utf-8"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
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
    if let Ok(out) = git_ok(dir, &["status", "--porcelain=v1", "-b", "-uall"]) {
        for line in out.lines() {
            if let Some(head) = line.strip_prefix("## ") {
                // «main...origin/main [ahead 1, behind 2]» или «No commits yet on main»
                let (name, rest) = head.split_once("...").unwrap_or((head, ""));
                st.branch = name.trim_start_matches("No commits yet on ").to_string();
                st.has_commits = !head.starts_with("No commits yet");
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
    st
}

// ------------------------------------------------------------------ поиск паролей

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub file: String,
    pub line: usize,
    /// строка с замаскированным значением
    pub text: String,
}

/// Общеизвестные «пароли» мобильных APN и заглушки — не секреты
const NOT_SECRETS: &[&str] = &["beeline", "mts", "gdata", "internet", "ucell", "uzmobile", "perfectum", "humans", "password", "changeme", "change_me", "your_password", "yourpassword", "xxxx", "****", "secret", "null", "none", "test", "admin", "get", "post", "put", "patch", "delete", "head"];
const KEYWORDS: &[&str] = &["password", "passwd", "_pass", "pass_", "pwd", "secret", "token", "api_key", "apikey", "access_key", "private_key", "auth_key", "mqtt_user", "mqtt_pass"];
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

pub fn scan_text(file: &str, text: &str) -> Vec<Finding> {
    let mut v = Vec::new();
    for (i, line) in text.lines().enumerate() {
        // тесты Rust (модуль #[cfg(test)] в конце файла) — там выдуманные примеры паролей
        if file.ends_with(".rs") && line.trim() == "#[cfg(test)]" {
            break;
        }
        if line.len() > 2000 {
            continue;
        }
        let token = has_token(line);
        if token || line_has_secret(line) {
            v.push(Finding { file: file.to_string(), line: i + 1, text: mask(line.trim()) });
        }
    }
    v
}

fn is_key(name: &str) -> bool {
    let n = name.to_lowercase();
    KEYWORDS.iter().any(|k| n.contains(k)) || n.ends_with("pass") || n == "pass"
}

fn is_value(val: &str) -> bool {
    let l = val.to_lowercase();
    val.chars().count() >= 4
        && !val.contains([' ', '%', '{', '\\', '$'])
        && !NOT_SECRETS.contains(&l.as_str())
        && !l.contains("change")
        && !l.contains("your")
        && !l.starts_with('<')
        && !l.chars().all(|c| c == '*' || c == 'x' || c == '.')
        // русские слова — подписи в интерфейсе («показать»), а не пароли
        && !val.chars().any(|c| ('\u{400}'..='\u{4FF}').contains(&c))
}

/// Последнее «слово» перед позицией (имя переменной/ключа), без кавычек
fn ident_before(s: &str) -> String {
    let t = s.trim_end().trim_end_matches(['"', '\'']);
    t.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-' || *c == '.').collect::<Vec<_>>().into_iter().rev().collect()
}

fn line_has_secret(line: &str) -> bool {
    let trimmed = line.trim_start();
    // строки-комментарии с примерами не считаем
    let code = trimmed.trim_start_matches(['/', '*', '#', ' ']);
    if trimmed.starts_with("//") || trimmed.starts_with("* ") {
        return false;
    }
    let _ = code;
    // найти все строковые литералы "…" и '…'
    let bytes: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        let q = bytes[i];
        if q == '"' || q == '\'' {
            let start = i;
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != q {
                if bytes[j] == '\\' {
                    j += 1;
                }
                j += 1;
            }
            if j >= bytes.len() {
                break;
            }
            let lit: String = bytes[start + 1..j].iter().collect();
            let before: String = bytes[..start].iter().collect();
            let b = before.trim_end();
            // что связывает имя и значение
            let key = if let Some(x) = b.strip_suffix('=').or_else(|| b.strip_suffix(':')).or_else(|| b.strip_suffix(',')) {
                ident_before(x)
            } else if b.trim_start().starts_with("#define") {
                ident_before(b)
            } else {
                String::new()
            };
            if !key.is_empty() && is_key(&key) && is_value(&lit) && !(b.ends_with(',') && !b.contains('(')) {
                return true;
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    // .env / ini: PASSWORD=значение
    if !line.contains('"') && !line.contains('\'') {
        if let Some((k, val)) = trimmed.split_once('=') {
            let k = k.trim();
            let val = val.trim();
            if !k.contains(' ') && is_key(k) && is_value(val) && !val.contains(['(', ';', ')']) {
                return true;
            }
        }
    }
    false
}

/// Проверить файлы, которые попадут в версию (после `git add -A`)
pub fn scan_staged(dir: &Path) -> Result<Vec<Finding>, String> {
    let names = git_ok(dir, &["diff", "--cached", "--name-only", "--diff-filter=ACMR", "-z"])?;
    let mut out = Vec::new();
    for name in names.split('\0').filter(|s| !s.is_empty()) {
        let p = dir.join(name);
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        if meta.len() > 1_000_000 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else { continue };
        if bytes.iter().take(4096).any(|b| *b == 0) {
            continue; // двоичный файл
        }
        out.extend(scan_text(name, &String::from_utf8_lossy(&bytes)));
    }
    Ok(out)
}

/// Файлы больше 95 МБ GitHub не примет
pub fn big_staged(dir: &Path) -> Result<Vec<(String, u64)>, String> {
    let names = git_ok(dir, &["diff", "--cached", "--name-only", "--diff-filter=ACMR", "-z"])?;
    Ok(names
        .split('\0')
        .filter(|s| !s.is_empty())
        .filter_map(|n| std::fs::metadata(dir.join(n)).ok().map(|m| (n.to_string(), m.len())))
        .filter(|(_, s)| *s > 95_000_000)
        .collect())
}

// ------------------------------------------------------------------ GitHub API

/// Токен, который сохранил Git Credential Manager при входе в GitHub (нигде не храним)
pub fn github_token() -> Result<String, String> {
    let o = git(&std::env::temp_dir(), &["credential", "fill"], Some("protocol=https\nhost=github.com\n\n"))?;
    o.stdout
        .lines()
        .find_map(|l| l.strip_prefix("password="))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Нет входа в GitHub. В терминале выполни: git credential-manager github login".into())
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
    cmd.args(["-sS", "-X", method, "-H", "@-", "-H", "Accept: application/vnd.github+json", "-H", "X-GitHub-Api-Version: 2022-11-28", "-H", "User-Agent: Verstak", "-w", "\n%{http_code}"]);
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
    if code != 200 {
        return Err(format!("GitHub не принял вход (код {code}). Войди заново: git credential-manager github login"));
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
    if status(dir).has_commits {
        let _ = git(dir, &["reset", "-q"], None);
    } else {
        let _ = git(dir, &["rm", "-r", "-q", "--cached", "--ignore-unmatch", "."], None);
    }
}

/// Пометить к сохранению всё, что не в .gitignore
pub fn stage_all(dir: &Path) -> Result<(), String> {
    unstage_all(dir);
    git_ok(dir, &["add", "-A"]).map(|_| ())
}

/// Что будет при первой загрузке
pub struct Prepared {
    pub files: usize,
    pub findings: Vec<Finding>,
    pub big: Vec<(String, u64)>,
    /// в папке уже был git без GitHub (старая история)
    pub old_history: bool,
}

/// Подготовить папку: git init (если нужно), `git add -A`, проверки. Ничего не отправляет.
pub fn prepare(dir: &Path) -> Result<Prepared, String> {
    let old_history = dir.join(".git").exists() && status(dir).has_commits;
    if !dir.join(".git").exists() {
        git_ok(dir, &["init", "-b", "main"])?;
    }
    stage_all(dir)?;
    let files = git_ok(dir, &["diff", "--cached", "--name-only", "-z"])?.split('\0').filter(|s| !s.is_empty()).count();
    Ok(Prepared { files, findings: scan_staged(dir)?, big: big_staged(dir)?, old_history })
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
    // отложенная история не должна попасть на GitHub
    let gi = dir.join(".gitignore");
    let cur = std::fs::read_to_string(&gi).unwrap_or_default();
    if !cur.lines().any(|l| l.trim() == "/.git_old_local*/") {
        let sep = if cur.is_empty() || cur.ends_with('\n') { "" } else { "\n" };
        std::fs::write(&gi, format!("{cur}{sep}\n# старая локальная история (до GitHub)\n/.git_old_local*/\n")).map_err(|e| e.to_string())?;
    }
    git_ok(dir, &["init", "-b", "main"])?;
    stage_all(dir)?;
    Ok(dst)
}

/// Первая загрузка: коммит, приватный репозиторий на GitHub, push.
/// `create_remote` — создать репозиторий и вернуть адрес (в тестах — локальная папка).
pub fn publish(dir: &Path, message: &str, create_remote: impl FnOnce() -> Result<String, String>, acc: Option<&Account>) -> Result<String, String> {
    ensure_identity(dir, acc)?;
    stage_all(dir)?;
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
    git_ok(dir, &["push", "-u", "origin", &branch]).map_err(push_hint)?;
    Ok(url.trim_end_matches(".git").to_string())
}

/// «Сохранить версию»: всё изменённое → коммит → push (если есть GitHub)
pub fn save_version(dir: &Path, message: &str, acc: Option<&Account>) -> Result<String, String> {
    ensure_identity(dir, acc)?;
    stage_all(dir)?;
    let staged = git(dir, &["diff", "--cached", "--quiet"], None)?;
    let mut done = Vec::new();
    if !staged.ok {
        git_ok(dir, &["commit", "-q", "-m", message])?;
        done.push("версия сохранена");
    }
    if status(dir).remote.is_some() {
        git_ok(dir, &["push", "-u", "origin", "HEAD"]).map_err(push_hint)?;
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
    git_ok(dir, &["pull", "--ff-only"]).map_err(|e| {
        if e.contains("Not possible to fast-forward") || e.contains("diverging") {
            "И здесь, и на GitHub есть новые версии — сначала сохрани свои, потом объединим вручную".into()
        } else {
            e
        }
    })?;
    Ok("Получено с GitHub".into())
}

fn push_hint(e: String) -> String {
    if e.contains("rejected") || e.contains("fetch first") {
        "GitHub отклонил: там есть версии, которых нет здесь. Нажми «Получить» и сохрани снова".into()
    } else if e.contains("Authentication") || e.contains("could not read Username") || e.contains("403") {
        "Нет доступа к GitHub. В терминале: git credential-manager github login".into()
    } else if e.contains("too large") || e.contains("GH001") {
        "GitHub не принимает файлы больше 100 МБ — добавь такие файлы в .gitignore".into()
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
    fn names() {
        assert_eq!(repo_name("Music Box"), "music-box");
        assert_eq!(repo_name("ESP32_RS-27 (из V64g)"), "esp32_rs-27-iz-v64g");
        assert_eq!(repo_name("Верстак"), "verstak");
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
        let url = publish(&proj, "Первая версия", || Ok(bare.display().to_string()), Some(&acc)).unwrap();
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
        assert_eq!(save_version(&proj, "Правка", Some(&acc)).unwrap(), "Версия сохранена и отправлена на GitHub");
        assert_eq!(save_version(&proj, "Пусто", Some(&acc)).unwrap(), "Отправлена на GitHub");
        let lg = log(&proj, 5);
        assert_eq!(lg[0].2, "Правка");
        assert_eq!(lg.len(), 2);
        // файл добавили в .gitignore уже после проверки — в версию он не попадает
        std::fs::write(proj.join("tmp.log"), "x").unwrap();
        git_ok(&proj, &["add", "-A"]).unwrap();
        std::fs::write(proj.join(".gitignore"), "secrets.h\nbuild/\n*.log\n").unwrap();
        save_version(&proj, "Игнор", Some(&acc)).unwrap();
        assert!(!git_ok(&proj, &["ls-files"]).unwrap().contains("tmp.log"));
        // старая история откладывается и не попадает в новую
        let p2 = root.join("старый");
        std::fs::create_dir_all(&p2).unwrap();
        std::fs::write(p2.join("a.c"), "x").unwrap();
        git_ok(&p2, &["init", "-q", "-b", "master"]).unwrap();
        git_ok(&p2, &["-c", "user.name=a", "-c", "user.email=a@b", "add", "-A"]).unwrap();
        git_ok(&p2, &["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-qm", "old"]).unwrap();
        assert!(prepare(&p2).unwrap().old_history);
        let old = restart_history(&p2).unwrap();
        assert!(old.join("HEAD").exists());
        let staged = git_ok(&p2, &["diff", "--cached", "--name-only"]).unwrap();
        assert!(staged.contains("a.c") && staged.contains(".gitignore") && !staged.contains("git_old"), "{staged}");
                // пароль в новом файле — находится до коммита
        std::fs::write(proj.join("main/cfg.h"), "#define MQTT_PASSWORD \"1e2f3a4b\"\n").unwrap();
        git_ok(&proj, &["add", "-A"]).unwrap();
        assert_eq!(scan_staged(&proj).unwrap().len(), 1);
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
