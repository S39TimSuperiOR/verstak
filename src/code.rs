//! Код: какие файлы — исходники, на чём написан проект и какие папки в нём создала сборка.

use std::collections::HashMap;

/// Исходники по языкам. Папка, где есть только они (скрипт без файла проекта), — тоже проект
const LANGS: &[(&str, &[&str])] = &[
    ("Python", &["py", "pyw", "ipynb"]),
    ("TypeScript", &["ts", "tsx", "mts", "cts"]),
    ("JavaScript", &["js", "jsx", "mjs", "cjs"]),
    ("Vue", &["vue"]),
    ("Svelte", &["svelte"]),
    (SITE, &["html", "htm", "css", "scss", "sass", "less"]),
    ("C / C++", &["c", "cpp", "cc", "cxx", "h", "hpp", "hh"]),
    ("C#", &["cs", "xaml", "razor"]),
    ("Java", &["java"]),
    ("Kotlin", &["kt", "kts"]),
    ("Go", &["go"]),
    ("Rust", &["rs"]),
    ("PHP", &["php"]),
    ("Ruby", &["rb"]),
    ("Swift", &["swift"]),
    ("Dart", &["dart"]),
    ("Godot", &["gd"]),
    ("1С", &["bsl", "os"]),
    ("Pascal", &["pas", "dpr", "lpr"]),
    ("Basic", &["vb", "bas"]),
    ("Lua", &["lua"]),
    ("R", &["r", "rmd"]),
    ("Julia", &["jl"]),
    ("MATLAB", &["m"]),
    ("Scala", &["scala"]),
    ("Haskell", &["hs"]),
    ("Elixir", &["ex", "exs"]),
    ("Perl", &["pl", "pm"]),
    ("SQL", &["sql"]),
    ("Ассемблер", &["asm", "s"]),
    ("ПЛИС", &["v", "sv", "vhd", "vhdl"]),
    ("LaTeX", &["tex"]),
    (SCRIPTS, &["ps1", "sh", "bat", "cmd", "ahk", "vbs"]),
];

const SITE: &str = "Сайт";
const SCRIPTS: &str = "Скрипты";

/// Движки и среды, которые узнаём по файлу проекта: это точнее, чем просто язык
const TOOLS: &[&str] = &["ESP-IDF", "PlatformIO", "Arduino", "STM32Cube", "Make", "Flutter", "Unity", "Unreal", "Godot"];

/// Просто «Код» — когда точнее не скажешь
pub const CODE: &str = "Код";

/// Метка проекта означает код
pub fn is(kind: &str) -> bool {
    kind == CODE || is_tool(kind) || LANGS.iter().any(|(l, _)| *l == kind)
}

/// Метка — среда или движок, то есть папка с ней точно самостоятельный проект
pub fn is_tool(kind: &str) -> bool {
    TOOLS.contains(&kind) || kind == "Rust"
}

/// Язык исходника; None — это не исходник. `low` — имя строчными буквами
pub fn language(low: &str) -> Option<&'static str> {
    if low == "cmakelists.txt" {
        return Some("C / C++");
    }
    let (stem, ext) = low.rsplit_once('.')?;
    if stem.ends_with(".min") {
        return None; // сжатая чужая библиотека
    }
    LANGS.iter().find(|(_, e)| e.contains(&ext)).map(|(l, _)| *l)
}

/// На чём написан проект: чего больше. Разметка, стили и скрипты сборки — только когда ничего другого нет.
/// `other` — в проекте и без кода есть чем заняться (модели, плата): страница рядом с ними ещё не сайт
pub fn main_language(count: &HashMap<&'static str, usize>, other: bool) -> Option<&'static str> {
    let side = |l: &str| l == SITE || l == SCRIPTS || l == "SQL";
    let order = |l: &str| LANGS.iter().position(|(x, _)| *x == l).unwrap_or(LANGS.len());
    let best = count.iter().filter(|(l, _)| !(other && side(l))).max_by_key(|(l, n)| (!side(l), **n, std::cmp::Reverse(order(l))));
    // страниц и стилей не меньше, чем скриптов при них, — это сайт
    let pages = count.get(SITE).filter(|_| !other).copied().unwrap_or(0);
    best.map(|(l, n)| if *l == "JavaScript" && pages >= *n { SITE } else { *l })
}

/// Папка внутри программы: сама по себе она не проект
pub fn part(name: &str) -> bool {
    const PARTS: &[&str] = &[
        "src", "source", "sources", "app", "lib", "libs", "include", "inc", "core", "common", "test", "tests", "scripts", "utils", "helpers", "tools", "static",
        "templates", "assets", "css", "styles", "js", "images", "img", "fonts", "data", "config", "public", "res", "resources", "pages", "components", "modules",
        "models", "views", "examples", "notebooks", "исходники", "код", "данные",
    ];
    PARTS.contains(&name.to_lowercase().as_str())
}

/// Такая папка с исходниками бывает только у программы: то, что лежит рядом, — тоже её
pub fn heart(name: &str) -> bool {
    ["src", "source", "sources", "include", "tests", "исходники"].contains(&name.to_lowercase().as_str())
}

/// Папки, которые создаёт сборка. Обычное имя («bin», «dist») означает это, только если рядом лежит файл проекта
const OUTPUT: &[(&[&str], &[&str])] = &[
    (&["dist", "out", "coverage"], &["package.json", "pyproject.toml", "setup.py"]),
    (&["bin", "obj"], &["*.csproj", "*.vbproj", "*.fsproj", "*.sln", "*.slnx", "build.gradle", "pom.xml"]),
    (&["debug", "release", "x64", "x86"], &["*.vcxproj", "*.sln"]),
    (&["vendor"], &["go.mod", "composer.json", "gemfile"]),
    (&["library", "temp", "logs", "usersettings"], &["projectsettings"]),
    (&["intermediate", "saved", "binaries", "deriveddatacache"], &["*.uproject"]),
    (&["pods"], &["podfile"]),
];

/// Бывает ли у папки, созданной сборкой, такое имя (дальше надо смотреть, что рядом)
pub fn maybe_output(name: &str) -> bool {
    let low = name.to_lowercase();
    low.ends_with("_files") || OUTPUT.iter().any(|(names, _)| names.contains(&low.as_str()))
}

/// Папку создала сборка или браузер. `near` — есть ли рядом файл или папка с таким именем («*.расширение» — с таким расширением)
pub fn output(name: &str, near: impl Fn(&str) -> bool) -> bool {
    let low = name.to_lowercase();
    // «Страница.html» и «Страница_files» — страница, сохранённая из браузера
    if let Some(page) = low.strip_suffix("_files") {
        return near(&format!("{page}.html")) || near(&format!("{page}.htm"));
    }
    OUTPUT.iter().any(|(names, marks)| names.contains(&low.as_str()) && marks.iter().any(|m| near(m)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_know_their_language() {
        for (name, lang) in [("bot.py", "Python"), ("app.tsx", "TypeScript"), ("index.html", "Сайт"), ("main.cpp", "C / C++"), ("модуль.bsl", "1С"), ("backup.ps1", "Скрипты")] {
            assert_eq!(language(name), Some(lang), "{name}");
            assert!(is(lang));
        }
        for name in ["jquery.min.js", "readme.md", "part.stl", "package.json", "makefile"] {
            assert_eq!(language(name), None, "{name}");
        }
        assert!(is("Код") && is("ESP-IDF") && !is("3D") && !is("git") && !is("Прошивка"));
    }

    #[test]
    fn project_language_is_the_main_one() {
        let of = |v: &[(&'static str, usize)], other| main_language(&v.iter().copied().collect(), other);
        assert_eq!(of(&[("Сайт", 20), ("TypeScript", 3)], false), Some("TypeScript"), "страницы и стили — при коде");
        assert_eq!(of(&[("Python", 5), ("JavaScript", 2), ("Скрипты", 9)], false), Some("Python"));
        assert_eq!(of(&[("Сайт", 2)], false), Some("Сайт"));
        assert_eq!(of(&[("Сайт", 2), ("JavaScript", 1)], false), Some("Сайт"), "страница, стили и скрипт при них");
        assert_eq!(of(&[("Сайт", 4), ("JavaScript", 9)], false), Some("JavaScript"));
        assert_eq!(of(&[("Сайт", 2)], true), None, "страница рядом с платой — это не сайт");
        assert_eq!(of(&[("Python", 1), ("Сайт", 1)], true), Some("Python"));
        assert_eq!(of(&[], false), None);
    }

    #[test]
    fn build_output_is_told_by_its_neighbours() {
        let near = |files: &'static [&'static str]| {
            move |m: &str| match m.strip_prefix('*') {
                Some(ext) => files.iter().any(|f| f.ends_with(ext)),
                None => files.contains(&m),
            }
        };
        assert!(output("dist", near(&["package.json"])) && output("bin", near(&["app.csproj"])) && output("Library", near(&["projectsettings"])));
        assert!(!output("dist", near(&["readme.md"])), "свои «dist», «bin» и «Library» у людей тоже бывают");
        assert!(!output("bin", near(&["package.json"])));
        assert!(output("Статья_files", near(&["статья.html"])) && !output("Мои_files", near(&["статья.html"])));
        assert!(maybe_output("Bin") && maybe_output("Статья_files") && !maybe_output("src"));
    }
}
