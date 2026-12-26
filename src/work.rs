//! Чем человек занимается. От этого зависит, что Верстак предлагает: шаблоны, порядок фильтров, подсказки, лишние настройки.
//! Запретов нет: файл любого типа виден и открывается у всех.

use crate::project::Project;
use crate::theme::ic;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Code,
    Models,
    Boards,
    Docs,
    Design,
    Orders,
}

impl Work {
    pub const ALL: [Work; 6] = [Work::Code, Work::Models, Work::Boards, Work::Docs, Work::Design, Work::Orders];

    /// Так занятие записано в настройках и шаблонах
    pub fn id(self) -> &'static str {
        match self {
            Work::Code => "code",
            Work::Models => "models",
            Work::Boards => "boards",
            Work::Docs => "docs",
            Work::Design => "design",
            Work::Orders => "orders",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Work::Code => "Код",
            Work::Models => "3D и чертежи",
            Work::Boards => "Электроника",
            Work::Docs => "Учёба и документы",
            Work::Design => "Творчество",
            Work::Orders => "Заказы",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Work::Code => "Программы и сайты",
            Work::Models => "Модели, печать, САПР",
            Work::Boards => "Платы и прошивки",
            Work::Docs => "Отчёты, таблицы, PDF",
            Work::Design => "Дизайн, фото, видео",
            Work::Orders => "Клиенты и сроки",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Work::Code => ic::CODE,
            Work::Models => ic::CUBE,
            Work::Boards => ic::CHIP,
            Work::Docs => ic::DOC,
            Work::Design => ic::PALETTE,
            Work::Orders => ic::CASE,
        }
    }

    /// Какие проекты предложим — для знакомства
    pub fn sample(self) -> &'static str {
        match self {
            Work::Code => "программа, сайт",
            Work::Models => "3D-деталь",
            Work::Boards => "устройство, плата",
            Work::Docs => "учебная работа, документы",
            Work::Design => "макет, видео",
            Work::Orders => "заказ клиента",
        }
    }

    /// Занятие, которому свойственны файлы и проекты такого типа
    fn does(self, kind: &str) -> bool {
        match self {
            Work::Code => crate::code::is(kind),
            Work::Models => matches!(kind, "3D" | "G-code" | "DWG"),
            Work::Boards => matches!(kind, "KiCad" | "Плата" | "Sprint Layout" | "Gerber" | "Proteus" | "ESP-IDF" | "PlatformIO" | "Arduino" | "STM32Cube"),
            Work::Docs => matches!(kind, "PDF" | "Docs"),
            Work::Design => matches!(kind, "Макет" | "Монтаж" | "Музыка") || crate::project::is_media(kind),
            Work::Orders => false,
        }
    }
}

/// Занятий может быть несколько. Пусто — неизвестно, и тогда предлагаем всё
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Works(u8);

impl Works {
    pub fn from_ids(ids: &[String]) -> Self {
        Work::ALL.into_iter().filter(|w| ids.iter().any(|i| i == w.id())).fold(Self::default(), Self::with)
    }
    pub fn ids(self) -> Vec<String> {
        self.list().map(|w| w.id().to_string()).collect()
    }
    pub fn list(self) -> impl Iterator<Item = Work> {
        Work::ALL.into_iter().filter(move |w| self.has(*w))
    }
    pub fn with(self, w: Work) -> Self {
        Self(self.0 | 1 << w as u8)
    }
    pub fn toggled(self, w: Work) -> Self {
        Self(self.0 ^ 1 << w as u8)
    }
    pub fn has(self, w: Work) -> bool {
        self.0 & (1 << w as u8) != 0
    }
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
    /// Предлагать ли то, что нужно для этого занятия
    pub fn on(self, w: Work) -> bool {
        self.is_empty() || self.has(w)
    }
    /// Своё ли это: такие фильтры и типы стоят первыми
    pub fn does(self, kind: &str) -> bool {
        self.list().any(|w| w.does(kind))
    }

    /// Чем он занят больше всего: шаблон для этого предложим первым. Прошивки — дело электроники, если она отмечена
    pub fn main(self, projects: &[Project]) -> Option<Work> {
        let of = |k: &str| self.list().filter(|w| w.does(k)).max_by_key(|w| *w == Work::Boards);
        let mains: Vec<Work> = projects.iter().filter_map(|p| of(p.kinds.first()?)).collect();
        self.list().max_by_key(|w| (mains.iter().filter(|m| *m == w).count(), std::cmp::Reverse(*w as u8)))
    }

    /// Человек не выбирал — судим по его проектам: главный тип, который встречается не раз случайно
    pub fn guess(projects: &[Project]) -> Self {
        let main: Vec<&str> = projects.iter().filter_map(|p| p.kinds.iter().copied().find(|k| !matches!(*k, "git" | "Архив" | "Прошивка"))).collect();
        // одна папка с документами среди десятка программ — ещё не занятие
        let often = |n: usize| n * 10 >= main.len().max(1) && (n > 1 || main.len() < 5);
        let mut out = Self::default();
        for w in Work::ALL {
            let n = if w == Work::Orders { projects.iter().filter(|p| !p.meta.client.is_empty()).count() } else { main.iter().filter(|k| w.does(k)).count() };
            if often(n) {
                out = out.with(w);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_at_once_and_unknown_means_everything() {
        let w = Works::from_ids(&["code".into(), "orders".into(), "чужое".into()]);
        assert_eq!(w.list().collect::<Vec<_>>(), [Work::Code, Work::Orders]);
        assert_eq!(Works::from_ids(&w.ids()), w);
        assert!(w.on(Work::Code) && !w.on(Work::Boards));
        assert_eq!(w.toggled(Work::Code).toggled(Work::Orders), Works::default());
        assert!(Work::ALL.iter().all(|x| Works::default().on(*x)), "ничего не выбрано — предлагаем всё");
        assert!(w.does("Python") && w.does("Код") && !w.does("3D") && !Works::default().does("3D"));
    }

    #[test]
    fn guessed_from_projects() {
        let root = std::env::temp_dir().join(format!("verstak_work_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let put = |rel: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        };
        let guess = || Works::guess(&crate::project::scan(&root, 4)).list().collect::<Vec<_>>();
        std::fs::create_dir_all(&root).unwrap();
        assert!(guess().is_empty());
        put("shop/requirements.txt");
        put("shop/app/main.py");
        put("site/index.html");
        assert_eq!(guess(), [Work::Code], "только код — и ничего про платы и модели");
        put("tz/план.docx");
        put("blinker/platformio.ini");
        assert_eq!(guess(), [Work::Code, Work::Boards, Work::Docs]);
        for name in ["a", "b", "c", "d"] {
            put(&format!("{name}/main.py"));
        }
        put("tz2/план.docx");
        assert_eq!(guess(), [Work::Code, Work::Docs], "одна папка из девяти — случайность");
        let main = |w: &[Work]| w.iter().fold(Works::default(), |s, w| s.with(*w)).main(&crate::project::scan(&root, 4));
        assert_eq!(main(&[Work::Models, Work::Docs, Work::Code]), Some(Work::Code));
        assert_eq!(main(&[Work::Boards, Work::Docs]), Some(Work::Docs));
        assert_eq!((main(&[Work::Models, Work::Design]), main(&[])), (Some(Work::Models), None), "таких проектов ещё нет — первое из отмеченного");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
