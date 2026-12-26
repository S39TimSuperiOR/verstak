//! Шаблоны проектов. Каждый шаблон — отдельный .toml в %APPDATA%\Verstak\templates.
//! При первом запуске туда кладутся встроенные шаблоны; их можно править и добавлять свои.

use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct TemplateFile {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Template {
    /// Имя файла без .toml — служебный идентификатор
    #[serde(skip)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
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
    /// Есть ли в шаблоне подстановка {{…}}: чего в нём нет, о том и не спрашиваем
    pub fn uses(&self, key: &str) -> bool {
        let mark = format!("{{{{{key}}}}}");
        [&self.readme, &self.gitignore].into_iter().chain(self.files.iter().map(|f| &f.content)).any(|t| t.contains(&mark))
    }
}

const BUILTIN: &[(&str, &str)] = &[
    ("esp32-device", include_str!("../templates/esp32-device.toml")),
    ("3d-part", include_str!("../templates/3d-part.toml")),
    ("kicad-board", include_str!("../templates/kicad-board.toml")),
    ("stm32-baremetal", include_str!("../templates/stm32-baremetal.toml")),
    ("client-order", include_str!("../templates/client-order.toml")),
    ("empty", include_str!("../templates/empty.toml")),
];

/// Кладёт встроенные шаблоны в папку, не перезаписывая уже существующие (их могли отредактировать).
pub fn install_builtin(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (id, text) in BUILTIN {
        let p = dir.join(format!("{id}.toml"));
        if !p.exists() {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builtin_templates_parse() {
        for (id, text) in BUILTIN {
            toml::from_str::<Template>(text).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
        let all = builtin_only();
        assert_eq!(all.len(), BUILTIN.len());
        let mcu: Vec<&str> = all.iter().filter(|t| t.uses("mcu")).map(|t| t.id.as_str()).collect();
        assert_eq!(mcu, ["esp32-device", "kicad-board", "stm32-baremetal"], "о контроллере спрашиваем только там, где он есть");
    }
}
