//! Шаблоны проектов. Каждый шаблон — отдельный .toml в %APPDATA%\Verstak\templates.
//! При первом запуске туда кладутся встроенные шаблоны; их можно править и добавлять свои.
//! Шаблон говорит, для каких он занятий: тому, кто только пишет код, платы и детали не предлагаем.

use crate::work::{Work, Works};
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct TemplateFile {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Template {
    /// Имя файла без .toml — служебный идентификатор
    #[serde(skip)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Для каких занятий шаблон (см. work.rs); пусто — для всех
    #[serde(default)]
    pub work: Vec<String>,
    /// Пример названия — серым в пустом поле
    #[serde(default)]
    pub example: String,
    /// О чём спросить при создании: client, mcu, deadline. Не указано — обо всём, что есть в шаблоне
    #[serde(default)]
    pub ask: Option<Vec<String>>,
    /// Папки, которые нужно создать (вложенные через /)
    #[serde(default)]
    pub dirs: Vec<String>,
    /// Текст README.md, поддерживает подстановки {{name}} и т.д.
    #[serde(default)]
    pub readme: String,
    #[serde(default)]
    pub gitignore: String,
    #[serde(default)]
    pub files: Vec<TemplateFile>,
}

impl Template {
    /// Спрашивать ли об этом при создании проекта
    pub fn asks(&self, key: &str) -> bool {
        self.ask.as_ref().map_or_else(|| self.uses(key), |a| a.iter().any(|x| x == key))
    }
    /// Есть ли в шаблоне подстановка {{…}}
    fn uses(&self, key: &str) -> bool {
        let mark = format!("{{{{{key}}}}}");
        [&self.readme, &self.gitignore].into_iter().chain(self.files.iter().map(|f| &f.content)).any(|t| t.contains(&mark))
    }
}

/// Порядок — как в списке при создании проекта
const BUILTIN: &[(&str, &str)] = &[
    ("empty", include_str!("../templates/empty.toml")),
    ("program", include_str!("../templates/program.toml")),
    ("python", include_str!("../templates/python.toml")),
    ("website", include_str!("../templates/website.toml")),
    ("3d-part", include_str!("../templates/3d-part.toml")),
    ("device", include_str!("../templates/device.toml")),
    ("kicad-board", include_str!("../templates/kicad-board.toml")),
    ("arduino", include_str!("../templates/arduino.toml")),
    ("esp32-device", include_str!("../templates/esp32-device.toml")),
    ("stm32-baremetal", include_str!("../templates/stm32-baremetal.toml")),
    ("study", include_str!("../templates/study.toml")),
    ("documents", include_str!("../templates/documents.toml")),
    ("design", include_str!("../templates/design.toml")),
    ("video", include_str!("../templates/video.toml")),
    ("client-order", include_str!("../templates/client-order.toml")),
];

/// Отпечатки встроенных шаблонов из прошлых версий: такой файл человек не правил, его можно обновить
const PAST: &[u64] = &[
    0x9d5a_5781_4f6e_1e47, // esp32-device
    0xb05a_0734_5584_fb79, // 3d-part
    0xd0af_e933_bfc3_f265, // kicad-board
    0xbe7f_a926_12a9_d2bc, // stm32-baremetal
    0x6f9b_1dba_8bfb_ea26, // client-order
    0x9e2e_c5e5_57f3_4c1f, // empty
];

/// FNV-1a; переводы строк Windows и Linux — одно и то же
fn print(text: &str) -> u64 {
    text.bytes().filter(|b| *b != b'\r').fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// Кладёт встроенные шаблоны в папку. Отредактированные не трогает, а прежние, которых не правили, обновляет.
pub fn install_builtin(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (id, text) in BUILTIN {
        let p = dir.join(format!("{id}.toml"));
        let stale = || std::fs::read_to_string(&p).is_ok_and(|t| PAST.contains(&print(&t)));
        if !p.exists() || stale() {
            std::fs::write(p, text)?;
        }
    }
    Ok(())
}

/// Загружает все шаблоны из папки. Ошибочные файлы возвращаются отдельным списком.
pub fn load_all(dir: &Path) -> (Vec<Template>, Vec<String>) {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (builtin_only(), vec![format!("Нет папки шаблонов: {}", dir.display())]);
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("toml") {
            continue;
        }
        let id = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
        match std::fs::read_to_string(&p)
            .map_err(|e| e.to_string())
            .and_then(|s| toml::from_str::<Template>(&s).map_err(|e| e.to_string()))
        {
            Ok(mut t) => {
                t.id = id;
                if t.work.is_empty() {
                    // встроенный шаблон, который правили ещё до выбора занятий
                    t.work = builtin_only().into_iter().find(|b| b.id == t.id).map(|b| b.work).unwrap_or_default();
                }
                out.push(t);
            }
            Err(err) => errors.push(format!("{}: {err}", p.display())),
        }
    }
    if out.is_empty() {
        out = builtin_only();
    }
    // встроенные — первыми, в заданном порядке; свои — по алфавиту после них
    out.sort_by_key(|t| {
        let pos = BUILTIN.iter().position(|(id, _)| *id == t.id).unwrap_or(usize::MAX);
        (pos, t.name.clone())
    });
    (out, errors)
}

fn builtin_only() -> Vec<Template> {
    BUILTIN
        .iter()
        .filter_map(|(id, text)| {
            let mut t: Template = toml::from_str(text).ok()?;
            t.id = id.to_string();
            Some(t)
        })
        .collect()
}

/// Шаблоны для списка: (заголовок, номера). Сначала общий, потом — по занятиям человека, в конце свои.
/// `all` — вместе с теми, что для других занятий
pub fn grouped(list: &[Template], works: Works, all: bool) -> Vec<(&'static str, Vec<usize>)> {
    let builtin = |t: &Template| BUILTIN.iter().any(|(id, _)| *id == t.id);
    let pick = |f: &dyn Fn(&Template) -> bool| (0..list.len()).filter(|&i| f(&list[i])).collect::<Vec<_>>();
    let mut out = vec![("", pick(&|t| t.work.is_empty() && builtin(t)))];
    // шаблон для нескольких занятий стоит один раз — у первого из своих
    let home = |t: &Template| {
        let of = Works::from_ids(&t.work);
        of.list().find(|w| works.has(*w)).or_else(|| of.list().next())
    };
    let mine = Work::ALL.into_iter().filter(|w| works.on(*w));
    let other = Work::ALL.into_iter().filter(|w| all && !works.on(*w));
    for w in mine.chain(other) {
        out.push((w.name(), pick(&|t| home(t) == Some(w))));
    }
    // незнакомое занятие в своём шаблоне — не повод его спрятать
    out.push(("Свои", pick(&|t| home(t).is_none() && !(t.work.is_empty() && builtin(t)))));
    out.retain(|g| !g.1.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[Template], v: &[usize]) -> Vec<String> {
        v.iter().map(|&i| list[i].id.clone()).collect()
    }

    #[test]
    fn everyone_sees_his_own_templates() {
        let mut all = builtin_only();
        all.push(Template { id: "мой".into(), work: Vec::new(), ..all[0].clone() });
        let names = |w: &[Work], every: bool| {
            let works = w.iter().fold(Works::default(), |s, w| s.with(*w));
            grouped(&all, works, every).into_iter().map(|(h, v)| (h, ids(&all, &v).join(" "))).collect::<Vec<_>>()
        };
        let coder = names(&[Work::Code], false);
        assert_eq!(coder, [("", "empty".to_string()), ("Код", "program python website".into()), ("Свои", "мой".into())], "только код — ни плат, ни моделей");
        let maker = names(&[Work::Models, Work::Boards], false);
        assert_eq!(maker[2], ("Электроника", "device kicad-board arduino esp32-device stm32-baremetal".to_string()), "общий — первым");
        let every = names(&[Work::Code], true);
        assert_eq!(every.len(), Work::ALL.len() + 2, "по кнопке — все");
        assert_eq!(every[1].0, "Код", "свои занятия всё равно первыми");
        assert_eq!(names(&[], false).len(), every.len(), "ничего не выбрано — тоже все");
        let n: usize = every.iter().map(|g| g.1.split(' ').count()).sum();
        assert_eq!(n, all.len(), "каждый — ровно один раз");
    }

    #[test]
    fn old_builtin_templates_are_renewed_but_edited_are_kept() {
        let dir = std::env::temp_dir().join(format!("verstak_tpl_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // так «Пустой проект» выглядел в прошлых версиях
        let past = "name = \"Пустой проект\"\r\ndescription = \"Только папка и README\"\r\n\r\nreadme = '''\r\n# {{name}}\r\n\r\nСоздан: {{date}}\r\n\r\n{{description}}\r\n'''\r\n";
        assert!(PAST.contains(&print(past)));
        std::fs::write(dir.join("empty.toml"), past).unwrap();
        std::fs::write(dir.join("esp32-device.toml"), "name = \"Мой ESP\"").unwrap();
        install_builtin(&dir).unwrap();
        let (all, errors) = load_all(&dir);
        assert!(errors.is_empty());
        let get = |id: &str| all.iter().find(|t| t.id == id).unwrap();
        assert!(!get("empty").example.is_empty(), "прежний, которого не правили, обновился");
        assert_eq!((get("esp32-device").name.as_str(), get("esp32-device").work.join(" ").as_str()), ("Мой ESP", "boards"), "отредактированный — на месте");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn builtin_templates_parse() {
        for (id, text) in BUILTIN {
            toml::from_str::<Template>(text).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert!(!PAST.contains(&print(text)), "{id}");
        }
        let all = builtin_only();
        assert_eq!(all.len(), BUILTIN.len());
        let asks = |key: &str| all.iter().filter(|t| t.asks(key)).map(|t| t.id.as_str()).collect::<Vec<_>>();
        assert_eq!(asks("mcu"), ["device", "kicad-board", "arduino", "esp32-device", "stm32-baremetal"], "о контроллере спрашиваем только там, где он есть");
        assert_eq!(asks("client"), ["client-order"]);
        assert_eq!(asks("deadline"), ["study", "client-order"]);
        assert!(all.iter().all(|t| !t.example.is_empty() && !t.description.is_empty()));
        assert!(all.iter().flat_map(|t| &t.work).all(|w| Work::ALL.iter().any(|x| x.id() == w)));
    }
}
