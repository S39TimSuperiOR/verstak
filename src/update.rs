//! Проверка новых версий на GitHub Releases и установка обновления по кнопке.
//! Репозиторий берётся из поля `repository` в Cargo.toml. Ничего не скачивается без нажатия.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// Как часто спрашивать GitHub, пока Верстак работает
const EVERY: Duration = Duration::from_secs(12 * 3600);

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub page: String,
    pub setup_url: Option<String>,
}

/// owner/repo из Cargo.toml
pub fn repo() -> Option<String> {
    let r = env!("CARGO_PKG_REPOSITORY").trim().trim_end_matches('/').trim_end_matches(".git");
    let rest = r.strip_prefix("https://github.com/")?;
    (rest.split('/').count() == 2).then(|| rest.to_string())
}

/// «v1.2.10» → (1, 2, 10)
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let mut it = s.split(['.', '-', '+']).map(|p| p.parse::<u32>());
    let a = it.next()?.ok()?;
    let b = it.next().and_then(|r| r.ok()).unwrap_or(0);
    let c = it.next().and_then(|r| r.ok()).unwrap_or(0);
    Some((a, b, c))
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    match (parse_version(remote), parse_version(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

/// Разбор ответа /releases/latest
pub fn parse_release(body: &str, repo: &str) -> Option<Release> {
    let tag = crate::git::json_str(body, "tag_name")?;
    parse_version(&tag)?;
    let mut setup_url = None;
    let mut rest = body;
    let key = "\"browser_download_url\":";
    while let Some(i) = rest.find(key) {
        rest = &rest[i + key.len()..];
        if let Some(u) = crate::git::json_str(&format!("{key}{rest}"), "browser_download_url") {
            if u.to_lowercase().ends_with(".exe") {
                setup_url = Some(u);
                break;
            }
        }
    }
    Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        page: format!("https://github.com/{repo}/releases/tag/{tag}"),
        setup_url,
    })
}

fn fetch_latest() -> Result<Option<Release>, String> {
    let Some(repo) = repo() else { return Ok(None) };
    let mut cmd = Command::new(crate::git::curl());
    cmd.args(["-sS", "-L", "--max-time", "20", "-H", "Accept: application/vnd.github+json", "-H", "User-Agent: Verstak", "-w", "\n%{http_code}"])
        .arg(format!("https://api.github.com/repos/{repo}/releases/latest"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::git::hidden(&mut cmd);
    let out = cmd.output().map_err(|e| format!("curl: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let (body, code) = text.rsplit_once('\n').unwrap_or(("", text.as_str()));
    match code.trim() {
        "200" => Ok(parse_release(body, &repo).filter(|r| is_newer(&r.version, env!("CARGO_PKG_VERSION")))),
        // релизов ещё нет или репозиторий приватный — обновлений просто нет
        "404" => Ok(None),
        "000" | "" => Err("нет связи с GitHub".into()),
        c => Err(format!("GitHub ответил {c}")),
    }
}

/// Скачать установщик во временную папку и проверить, что это действительно exe
fn download(url: &str, version: &str) -> Result<PathBuf, String> {
    let dst = std::env::temp_dir().join(format!("Verstak-Setup-{version}.exe"));
    let mut cmd = Command::new(crate::git::curl());
    cmd.args(["-sS", "-L", "--fail", "--max-time", "600", "-H", "User-Agent: Verstak", "-o"])
        .arg(&dst)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    crate::git::hidden(&mut cmd);
    let out = cmd.output().map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("Не удалось скачать обновление: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let head = std::fs::read(&dst).map_err(|e| e.to_string())?;
    if head.len() < 512 * 1024 || !head.starts_with(b"MZ") {
        return Err("Скачанный файл не похож на установщик — открой страницу релиза и скачай вручную".into());
    }
    Ok(dst)
}

#[derive(Default)]
pub struct Updater {
    rx: Option<Receiver<Result<Option<Release>, String>>>,
    dl_rx: Option<Receiver<Result<PathBuf, String>>>,
    /// скачанный и проверенный установщик
    setup: Option<PathBuf>,
    last: Option<Instant>,
    manual: bool,
    pub available: Option<Release>,
    status: Option<String>,
}

impl Updater {
    fn start(&mut self) {
        if self.rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(fetch_latest());
        });
        self.rx = Some(rx);
        self.last = Some(Instant::now());
    }

    pub fn check_now(&mut self) {
        self.manual = true;
        self.status = Some("Проверяю…".into());
        self.start();
    }

    pub fn status_text(&self) -> Option<String> {
        self.status.clone()
    }

    pub fn downloading(&self) -> bool {
        self.dl_rx.is_some()
    }

    /// Скачано, осталось поставить
    pub fn ready(&self) -> bool {
        self.setup.is_some()
    }

    /// Поставить скачанное. Установщик сразу, без вопросов закрывает Верстак и запускает новый,
    /// поэтому звать, только когда нет несохранённых правок и начатой работы
    pub fn run(&mut self) -> Option<(String, bool)> {
        let exe = self.setup.take()?;
        Some(match Command::new(&exe).args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]).spawn() {
            Ok(_) => ("Ставлю обновление — Верстак перезапустится".into(), false),
            Err(e) => (format!("Не удалось запустить установщик: {e}"), true),
        })
    }

    /// Каждый кадр: автопроверка и результаты. Возвращает сообщение для всплывашки.
    pub fn tick(&mut self, enabled: bool) -> Option<(String, bool)> {
        if enabled && self.last.is_none_or(|t| t.elapsed() > EVERY) {
            self.start();
        }
        let mut msg = None;
        if let Some(rx) = &self.rx {
            if let Ok(r) = rx.try_recv() {
                self.rx = None;
                match r {
                    Ok(Some(rel)) => {
                        self.status = Some(format!("Есть новая версия {} — кнопка «Обновить» вверху панели.", rel.version));
                        if self.manual {
                            msg = Some((format!("Вышел Верстак {}", rel.version), false));
                        }
                        self.available = Some(rel);
                    }
                    Ok(None) => {
                        self.status = Some(if repo().is_some() {
                            format!("У тебя последняя версия ({}).", env!("CARGO_PKG_VERSION"))
                        } else {
                            "Адрес репозитория не задан — проверять негде.".into()
                        });
                    }
                    Err(e) => {
                        self.status = Some(format!("Не удалось проверить: {e}."));
                        if self.manual {
                            msg = Some((format!("Обновления: {e}"), true));
                        }
                    }
                }
                self.manual = false;
            }
        }
        if let Some(rx) = &self.dl_rx {
            if let Ok(r) = rx.try_recv() {
                self.dl_rx = None;
                match r {
                    Ok(exe) => self.setup = Some(exe),
                    Err(e) => msg = Some((e, true)),
                }
            }
        }
        msg
    }

    /// Нажали «Обновить»: скачать (или открыть страницу, если установщика в релизе нет)
    pub fn download(&mut self) -> Option<(String, bool)> {
        let rel = self.available.clone()?;
        let Some(url) = rel.setup_url.clone() else {
            let _ = crate::actions::open_path(std::path::Path::new(&rel.page));
            return None;
        };
        if self.dl_rx.is_some() {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(download(&url, &rel.version));
        });
        self.dl_rx = Some(rx);
        Some(("Скачиваю обновление…".into(), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("v1.1.0", "1.0.0"));
        assert!(is_newer("1.0.10", "1.0.9"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("v0.9", "1.0.0"));
        assert!(!is_newer("nightly", "1.0.0"));
        assert_eq!(parse_version("v2.3"), Some((2, 3, 0)));
    }

    #[test]
    fn release_json() {
        let body = r#"{"url":"x","html_url":"https://github.com/a/b/releases/tag/v1.2.0","id":1,
            "author":{"login":"a","html_url":"https://github.com/a"},"tag_name":"v1.2.0","name":"Верстак 1.2.0",
            "assets":[{"name":"notes.txt","browser_download_url":"https://github.com/a/b/releases/download/v1.2.0/notes.txt"},
                      {"name":"Verstak-Setup-1.2.0.exe","browser_download_url":"https://github.com/a/b/releases/download/v1.2.0/Verstak-Setup-1.2.0.exe"}]}"#;
        let r = parse_release(body, "a/b").unwrap();
        assert_eq!(r.version, "1.2.0");
        assert_eq!(r.page, "https://github.com/a/b/releases/tag/v1.2.0");
        assert_eq!(r.setup_url.as_deref(), Some("https://github.com/a/b/releases/download/v1.2.0/Verstak-Setup-1.2.0.exe"));
    }

    #[test]
    fn repo_from_cargo() {
        assert_eq!(repo().as_deref(), Some("S39TimSuperiOR/verstak"));
    }
}
