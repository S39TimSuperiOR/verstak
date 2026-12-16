//! Подсказки: короткое знакомство при первом запуске и окно «Что умеет Верстак».

use crate::theme;
use eframe::egui;

/// Клавиши внутри Верстака: (сочетание, что делает)
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+F", "поиск: проекты, файлы, текст внутри документов"),
    ("↑ ↓  Enter", "выбрать результат и открыть"),
    ("Ctrl+Enter", "открыть файл в его программе"),
    ("Alt+1 … 4", "у выбранного проекта: папка, редактор, терминал, KiCad"),
    ("← →", "в просмотре: предыдущий / следующий файл"),
    ("Ctrl+S", "сохранить правку (старая версия уходит в копии)"),
    ("Ctrl+N", "новый проект по шаблону"),
    ("F5", "перечитать папку проектов"),
    ("Esc", "назад, очистить поиск, спрятать панель"),
];

struct Page {
    title: &'static str,
    text: &'static str,
    /// кнопка действия на странице (вместо «Дальше» — она и «Позже»)
    action: Option<&'static str>,
}

/// Знакомство: несколько экранов, по одному на главную возможность
const TOUR: &[Page] = &[
    Page {
        title: "Привет! Это Верстак",
        text: "Все твои проекты — в одной панели у правого края экрана.\n\n\
               Показать и спрятать: клик по язычку справа или Ctrl+Alt+Space из любой программы. \
               Кликнул в другое окно — панель уезжает сама.",
        action: None,
    },
    Page {
        title: "Найти что угодно",
        text: "Просто начни печатать: найдутся проекты, файлы и даже текст внутри документов, таблиц и PDF.\n\n\
               Стрелки ↑ ↓ — выбрать, Enter — открыть. Esc — очистить поиск.",
        action: None,
    },
    Page {
        title: "Смотреть файлы без программ",
        text: "Клик по файлу — просмотр прямо в панели: PDF, картинки, 3D-модели (STL, 3MF, OBJ), платы KiCad, Excel, Word, SVG.\n\n\
               Таблицы, документы и текст можно править. Перед сохранением старая версия копируется в «Копии правок».",
        action: None,
    },
    Page {
        title: "Полка и буфер",
        text: "Перетащи файлы на язычок — они лягут на полку. С полки их можно утащить в Telegram, слайсер или Проводник, \
               разложить по папкам проекта или сконвертировать.\n\n\
               Ctrl+Alt+V — история скопированного текста и свои заготовки.",
        action: None,
    },
    Page {
        title: "Проекты, GitHub, флешка",
        text: "«+ Проект» — новая папка по шаблону: ESP32, STM32, плата KiCad, заказ клиента.\n\n\
               «GitHub» — версии проектов в приватных репозиториях: «Сохранить версию» в один клик, пароли не уйдут.\n\n\
               «Флешка» — все проекты в зашифрованный архив перед переустановкой Windows.",
        action: None,
    },
    Page {
        title: "Пароль для флешки",
        text: "Задай пароль Верстака — без него никто не выгрузит твои проекты на флешку через Верстак.\n\n\
               Этим же паролем шифруется архив: на новом компьютере он понадобится, чтобы загрузить проекты обратно. \
               Можно и позже — Настройки → Данные.",
        action: Some("Задать пароль"),
    },
    Page {
        title: "Под себя",
        text: "В «Настройках» — папка проектов, цвет, ширина панели, клавиши и автозапуск.\n\n\
               Забыл, что где? Кнопка «?» вверху панели — все возможности и клавиши.",
        action: None,
    },
];

/// Раздел справки: название, что это, как пользоваться
struct Feature {
    title: &'static str,
    text: &'static str,
}

const FEATURES: &[Feature] = &[
    Feature { title: "Язычок и панель", text: "Клик по язычку справа или Ctrl+Alt+Space. Правый клик по язычку — настройки. Ширина и высота язычка — в Настройках → Панель." },
    Feature { title: "Проекты", text: "Каждая папка в папке проектов — карточка. Статус (в работе, ждёт, архив) — список на карточке, звёздочка — закрепить наверху. Слева — группы папок, сверху — фильтры по типу: код, платы, 3D, PDF, документы." },
    Feature { title: "Кнопки на карточке", text: "Папка, редактор кода, терминал, KiCad (Alt+1…4). У плат — «Для завода»: Gerber, BOM и CPL одним архивом для JLCPCB и PCBWay." },
    Feature { title: "Поиск", text: "Ищет сразу по названиям проектов, файлам и тексту внутри документов, таблиц и PDF. Работает с первых букв." },
    Feature { title: "Просмотр и правка", text: "PDF, картинки, STL/3MF/OBJ, KiCad, Excel, Word, SVG, текст и код. Excel, Word и текст можно править; ← → листают файлы папки. Правый клик по файлу — показать в папке, открыть в программе, конвертировать. Переименовать — кнопкой в просмотре." },
    Feature { title: "Полка", text: "Временное место для файлов: перетащи на язычок или панель. Оттуда — перетаскивание в другие программы, «Разложить в проект», картинки в один PDF, сжатие фото." },
    Feature { title: "Буфер", text: "История скопированного текста (только в памяти) и заготовки — фразы, которые часто вставляешь. Ctrl+Alt+V." },
    Feature { title: "Конвертер", text: "Правый клик по файлу: картинки → PDF или сжатый JPG, Excel → CSV, CSV → Excel, плата KiCad → файлы для завода. Результат кладётся рядом, ничего не перезаписывается." },
    Feature { title: "Новый проект", text: "«+ Проект» или Ctrl+N: шаблон, название, группа. Папки и заготовки создаются сами. Шаблоны — файлы .toml, их можно менять (Настройки → Данные)." },
    Feature { title: "GitHub", text: "Окно «GitHub»: загрузить проект в приватный репозиторий и сохранять версии. Перед отправкой Верстак ищет пароли в коде и не даст их выложить. Вход: git credential-manager github login." },
    Feature { title: "Флешка", text: "«Флешка» — все проекты в один архив AES-256 с паролем и проверкой. На флешку же кладётся Верстак — после переустановки Windows запусти его оттуда и загрузи проекты обратно." },
    Feature { title: "Обновления", text: "Когда выходит новая версия, вверху панели появляется кнопка «Обновить». Проверку можно выключить в Настройки → Данные." },
];

#[derive(Default)]
pub struct Help {
    features_open: bool,
    tour: Option<usize>,
}

/// Что сделать после окна справки
pub enum HelpAct {
    /// знакомство пройдено или пропущено — больше не показывать
    TourDone,
    /// со страницы знакомства — задать пароль для флешки
    SetPassword,
}

impl Help {
    pub fn show_features(&mut self) {
        self.features_open = true;
        self.tour = None;
    }

    pub fn start_tour(&mut self) {
        self.tour = Some(0);
        self.features_open = false;
    }

    pub fn is_open(&self) -> bool {
        self.features_open || self.tour.is_some()
    }

    /// Esc: закрыть то, что открыто. Возвращает true, если было что закрывать.
    pub fn close(&mut self) -> Option<HelpAct> {
        self.features_open = false;
        self.tour.take().map(|_| HelpAct::TourDone)
    }

    pub fn ui(&mut self, ctx: &egui::Context) -> Option<HelpAct> {
        let area = ctx.content_rect();
        let w = (area.width() - 48.0).clamp(280.0, 520.0);
        let mut act = None;
        if let Some(page) = self.tour {
            let p = &TOUR[page.min(TOUR.len() - 1)];
            let last = page + 1 >= TOUR.len();
            egui::Window::new("Знакомство")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .fixed_size([w, 0.0])
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        theme::logo(ui);
                        ui.label(egui::RichText::new(format!("{} из {}", page + 1, TOUR.len())).size(12.0).color(theme::TEXT_2));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !last && ui.add(egui::Button::new(egui::RichText::new("Пропустить").color(theme::TEXT_2)).frame(false)).clicked() {
                                self.tour = None;
                                act = Some(HelpAct::TourDone);
                            }
                        });
                    });
                    ui.add_space(10.0);
                    // одинаковая высота на всех страницах — кнопка «Дальше» не прыгает
                    ui.vertical(|ui| {
                        ui.set_min_height(175.0);
                        ui.label(egui::RichText::new(p.title).size(20.0).family(theme::semibold()).color(theme::TEXT));
                        ui.add_space(8.0);
                        ui.add(egui::Label::new(egui::RichText::new(p.text).size(14.0).color(theme::TEXT)).wrap());
                    });
                    ui.add_space(14.0);
                    // точки страниц
                    let (r, _) = ui.allocate_exact_size(egui::vec2(TOUR.len() as f32 * 14.0, 10.0), egui::Sense::hover());
                    for i in 0..TOUR.len() {
                        let c = egui::pos2(r.left() + 5.0 + i as f32 * 14.0, r.center().y);
                        let col = if i == page { theme::accent().a } else { theme::with_alpha(theme::TEXT_2, 0.35) };
                        ui.painter().circle_filled(c, if i == page { 4.0 } else { 3.0 }, col);
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if let Some(a) = p.action {
                            if theme::primary_button(ui, a).clicked() {
                                self.tour = None;
                                act = Some(HelpAct::SetPassword);
                            }
                        }
                        let next = if last { "Начать" } else if p.action.is_some() { "Позже" } else { "Дальше" };
                        let next_btn = if p.action.is_some() { theme::ghost_button(ui, next) } else { theme::primary_button(ui, next) };
                        if self.tour.is_some() && (next_btn.clicked() || (p.action.is_none() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) {
                            if last {
                                self.tour = None;
                                act = Some(HelpAct::TourDone);
                            } else {
                                self.tour = Some(page + 1);
                            }
                        }
                        if page > 0 && theme::ghost_button(ui, "Назад").clicked() {
                            self.tour = Some(page - 1);
                        }
                    });
                    ui.add_space(4.0);
                });
        }
        if self.features_open {
            let h = (area.height() - 60.0).clamp(300.0, 680.0);
            let mut open = true;
            egui::Window::new("Что умеет Верстак")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .fixed_size([w, h])
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(h - 50.0).show(ui, |ui| {
                        ui.set_width(ui.available_width() - 8.0);
                        for f in FEATURES {
                            ui.label(egui::RichText::new(f.title).size(14.5).family(theme::semibold()).color(theme::TEXT));
                            ui.add(egui::Label::new(egui::RichText::new(f.text).size(13.0).color(theme::TEXT_2)).wrap());
                            ui.add_space(10.0);
                        }
                        ui.label(egui::RichText::new("Клавиши").size(14.5).family(theme::semibold()).color(theme::TEXT));
                        ui.add_space(4.0);
                        egui::Grid::new("help_keys").num_columns(2).spacing([14.0, 5.0]).show(ui, |ui| {
                            for (k, what) in SHORTCUTS {
                                ui.label(egui::RichText::new(*k).monospace().color(theme::TEXT));
                                ui.label(egui::RichText::new(*what).color(theme::TEXT_2));
                                ui.end_row();
                            }
                        });
                        ui.add_space(12.0);
                        if theme::ghost_button(ui, "Показать знакомство ещё раз").clicked() {
                            self.start_tour();
                        }
                    });
                });
            if !open {
                self.features_open = false;
            }
        }
        act
    }
}
