//! Подсказки: короткое знакомство при первом запуске и окно «Что умеет Верстак».

use crate::theme;
use eframe::egui;
use std::path::Path;

/// Клавиши внутри Верстака: (сочетание, что делает)
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+F", "поиск: детали, папки, проекты и текст внутри файлов"),
    ("↑ ↓  Enter", "выбрать строку и открыть: файл — здесь, папку — в Проводнике"),
    ("Alt+→", "развернуть или свернуть папку, проект"),
    ("Shift+Enter", "отправить модель в слайсер"),
    ("Ctrl+Enter", "открыть файл в его программе"),
    ("Alt+1 … 4", "у выбранного проекта: папка, редактор, терминал, KiCad"),
    ("← →", "в просмотре: предыдущий и следующий файл"),
    ("Ctrl+S", "сохранить правку (прежняя версия уходит в копии)"),
    ("Ctrl+N", "новый проект по шаблону"),
    ("F5", "перечитать папку проектов"),
    ("Esc", "назад, очистить поиск, спрятать панель"),
];

struct Page {
    title: &'static str,
    text: &'static str,
    action: Option<Step>,
}

/// Что можно сделать прямо на странице знакомства
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Folder,
    Password,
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
        title: "Где лежат твои проекты?",
        text: "Верстак показывает всё из одной папки. Файлы он не переносит и не меняет, а выбрать другую папку можно в любой момент в Настройках.",
        action: Some(Step::Folder),
    },
    Page {
        title: "Новое — сразу сверху",
        text: "Панель открывается на «Свежем»: первыми стоят папки, где только что что-то появилось. Сохранил модель или скачал документ — файл уже здесь, искать папку не нужно.\n\n\
               Печатаешь на 3D-принтере? У деталей есть кнопка «В слайсер»: одно нажатие — и деталь открыта для печати.",
        action: None,
    },
    Page {
        title: "Найти что угодно",
        text: "Просто начни печатать: найдутся детали, папки, проекты и текст внутри документов, таблиц и PDF. \
               «Рамка» найдёт и ramka.stl, и даже «hfvrf», если забыл переключить раскладку.\n\n\
               Стрелки ↑ ↓ — выбрать, Enter — открыть, Esc — очистить поиск.",
        action: None,
    },
    Page {
        title: "Смотреть файлы без программ",
        text: "Клик по файлу — просмотр прямо в панели: PDF, картинки, 3D-модели (STL, 3MF, OBJ), платы KiCad, Excel, Word, SVG.\n\n\
               Таблицы, документы и текст можно править. Перед сохранением прежняя версия копируется в «Копии правок».",
        action: None,
    },
    Page {
        title: "Полка и буфер",
        text: "Любой файл из списка можно утащить мышкой в слайсер, Telegram или Проводник. А если перетащить файлы на язычок, они лягут на полку: \
               оттуда их удобно разложить по проекту или отправить дальше.\n\n\
               Ctrl+Alt+V — история скопированного текста и свои заготовки.",
        action: None,
    },
    Page {
        title: "Проекты, GitHub, флешка",
        text: "«Новый проект» — готовая папка по шаблону: 3D-деталь, плата KiCad, ESP32, STM32, заказ клиента.\n\n\
               В меню «•••» — GitHub (версии проектов в приватных репозиториях, пароли не уйдут) и флешка: \
               все проекты в зашифрованный архив перед переустановкой Windows.",
        action: None,
    },
    Page {
        title: "Пароль для флешки",
        text: "Задай пароль Верстака — без него никто не выгрузит твои проекты на флешку через Верстак.\n\n\
               Этим же паролем шифруется архив: на новом компьютере он понадобится, чтобы загрузить проекты обратно. \
               Можно и позже — Настройки → Данные.",
        action: Some(Step::Password),
    },
    Page {
        title: "Под себя",
        text: "В «Настройках» — темы, тёмные и светлая, слайсер, редактор кода, ширина панели, клавиши и автозапуск.\n\n\
               Забыл, что где? Меню «•••» → «Что умеет Верстак» — все возможности и клавиши.",
        action: None,
    },
];

/// Раздел справки: название, что это, как пользоваться
struct Feature {
    title: &'static str,
    text: &'static str,
}

const FEATURES: &[Feature] = &[
    Feature { title: "Язычок и панель", text: "Клик по язычку справа или Ctrl+Alt+Space. Точка на язычке — появились новые файлы или остались несохранённые правки. Правый клик по язычку — настройки; ширина панели и место язычка — в Настройках → Панель." },
    Feature { title: "Свежее", text: "Папки, где что-то появилось или изменилось, — новые сверху. Список обновляется сам. Клик по папке показывает её файлы; одна деталь в нескольких форматах — одна строка. Новое из «Загрузок» и с рабочего стола тоже здесь (выключается в Настройках → Основное)." },
    Feature { title: "В слайсер", text: "Кнопка у каждой модели или Shift+Enter. Открывает слайсер, который в Windows открывает STL; другой можно выбрать в Настройках → Основное, остальные найденные — в меню файла. В меню папки — «Всё в слайсер». Пометка «устарел» — модель (КОМПАС, Fusion, SolidWorks, FreeCAD и другие) поправили после выгрузки: Верстак спросит, что открыть, чтобы не напечатать прежнюю деталь." },
    Feature { title: "КОМПАС-3D", text: "Если он установлен: модель .m3d или .a3d перед печатью Верстак сам сохраняет в STL — в папку export проекта, это несколько секунд. Твой открытый КОМПАС и сама модель не затрагиваются. Поправил модель — STL сделается заново, прежний уйдёт в копии. STEP — в меню файла." },
    Feature { title: "Поиск", text: "Сразу по деталям, папкам, проектам и тексту внутри документов, таблиц и PDF. Понимает транслит (рамка — ramka) и забытую раскладку. Можно несколько слов: «робот крышка stl», а по имени папки найдутся все её файлы. Файлы, которые лежат только в облаке OneDrive, находятся по имени и ради поиска не скачиваются." },
    Feature { title: "Фильтры", text: "Кнопки под поиском оставляют один тип: 3D, чертежи, платы, код, PDF, документы, фото, макеты. Цифра рядом — сколько там проектов. Воронка — папка, статус и порядок проектов. Фильтр действует и на «Свежее», и на поиск." },
    Feature { title: "Проекты", text: "Каждая папка в папке проектов — карточка, названия и вложенность — любые. На ней статус и кнопки, «Файлы» раскрывает всё по папкам, звёздочка закрепляет наверху. Проектов много — переключись на компактный список кнопкой слева от «Сначала новые». У плат есть «Для завода»: Gerber, BOM и CPL одним архивом для JLCPCB и PCBWay." },
    Feature { title: "Просмотр и правка", text: "PDF, картинки, STL/3MF/OBJ, KiCad, Excel, Word, SVG, текст и код. Ctrl+колесо — крупнее, тяни мышью — двигать, ← → — соседние файлы. Excel, Word и текст можно править: Ctrl+S сохраняет, прежняя версия остаётся в копиях." },
    Feature { title: "Меню файла", text: "Правый клик или «•••»: открыть в программе, показать в папке, копировать файл (потом Ctrl+V в Telegram или письмо), положить на полку, конвертировать. Файл можно и просто утащить мышкой в другую программу." },
    Feature { title: "Полка", text: "Временное место для файлов: перетащи их на язычок или панель. Оттуда — в слайсер, в другие программы, «Переместить в проект» (PDF сами лягут в datasheets или «Документы», фото — в photos или «Фото», модели — в cad или «Модели»), картинки в один PDF, сжатие фото." },
    Feature { title: "Буфер", text: "История скопированного текста (только в памяти; пароли из менеджеров паролей не запоминаются) и заготовки — фразы, которые часто вставляешь. Ctrl+Alt+V." },
    Feature { title: "Конвертер", text: "В меню файла: картинки → PDF или сжатый JPG, Excel ↔ CSV, STL ↔ 3MF, плата KiCad → файлы для завода. Результат кладётся рядом и на полку, ничего не перезаписывается." },
    Feature { title: "Новый проект", text: "Кнопка вверху или Ctrl+N: шаблон, название, папка. Всё внутри создаётся само, а прошлый шаблон предлагается первым. Шаблоны — файлы .toml, их можно менять (Настройки → Данные)." },
    Feature { title: "GitHub", text: "Правый клик по проекту → «Загрузить на GitHub…»: он уйдёт в приватный репозиторий, а дальше версии сохраняются одной кнопкой. Все проекты и вход — в меню «•••» → «GitHub» (нужен Git for Windows). Перед отправкой Верстак ищет пароли в коде — и в прошлых версиях, которые ещё не ушли, — и не даст их выложить." },
    Feature { title: "Флешка", text: "Меню «•••» → «Флешка»: все проекты в один архив AES-256 с паролем и проверкой. На флешку же кладётся Верстак — после переустановки Windows запусти его оттуда и загрузи проекты обратно." },
    Feature { title: "Темы", text: "Настройки → Вид: Изумруд, Кобальт, Гранат, Неон и светлая — Опал. Там же живой фон и плотность. Если в Windows выключены «Эффекты анимации», Верстак тоже не двигается." },
    Feature { title: "Обновления", text: "Когда выходит новая версия, вверху панели появляется кнопка «Обновить». Проверку можно выключить в Настройках → Данные." },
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
    /// со страницы знакомства — выбрать папку проектов; знакомство остаётся на той же странице
    PickFolder,
}

/// Таблица клавиш: в справке и в настройках
pub fn shortcuts(ui: &mut egui::Ui) {
    egui::Grid::new("shortcuts").num_columns(2).spacing([14.0, 4.0]).show(ui, |ui| {
        for (k, what) in SHORTCUTS {
            ui.label(egui::RichText::new(*k).font(theme::semi(12.0)));
            ui.add(egui::Label::new(egui::RichText::new(*what).small().color(theme::text_2())).wrap());
            ui.end_row();
        }
    });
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

    /// `root` — папка проектов, `found` — сколько в ней нашлось (None — ещё ищем)
    pub fn ui(&mut self, ctx: &egui::Context, root: &Path, found: Option<usize>) -> Option<HelpAct> {
        let area = theme::panel(ctx);
        let w = (area.width() - 48.0).clamp(280.0, 520.0);
        let mut act = None;
        if let Some(page) = self.tour {
            let p = &TOUR[page.min(TOUR.len() - 1)];
            let last = page + 1 >= TOUR.len();
            theme::dialog_window(ctx, "Знакомство", w, None).show(ctx, |ui| {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        theme::logo(ui, false, false);
                        ui.label(egui::RichText::new(format!("{} из {}", page + 1, TOUR.len())).size(12.0).color(theme::text_2()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !last && theme::text_button(ui, "", "Пропустить").clicked() {
                                self.tour = None;
                                act = Some(HelpAct::TourDone);
                            }
                        });
                    });
                    ui.add_space(10.0);
                    // одинаковая высота на всех страницах — кнопка «Дальше» не прыгает
                    ui.vertical(|ui| {
                        ui.set_min_height(175.0);
                        ui.label(egui::RichText::new(p.title).size(20.0).family(theme::semibold()).color(theme::text()));
                        ui.add_space(8.0);
                        ui.add(egui::Label::new(egui::RichText::new(p.text).size(14.0).color(theme::text())).wrap());
                        if p.action == Some(Step::Folder) {
                            ui.add_space(12.0);
                            ui.add(egui::Label::new(egui::RichText::new(root.display().to_string()).font(theme::semi(14.0)).color(theme::text())).wrap());
                            let state = match found {
                                None => "Смотрю, что внутри…".to_string(),
                                Some(0) if !root.exists() && *root == crate::config::first_root() => "Такой папки ещё нет — Верстак её создаст.".to_string(),
                                Some(0) if !root.exists() => "Сейчас этой папки нет — выбери другую.".to_string(),
                                Some(0) => "Проектов здесь пока нет.".to_string(),
                                Some(n) => format!("Внутри {}.", theme::plural(n, "проект", "проекта", "проектов")),
                            };
                            ui.label(egui::RichText::new(state).size(13.0).color(theme::text_2()));
                        }
                    });
                    ui.add_space(14.0);
                    // точки страниц
                    let (r, _) = ui.allocate_exact_size(egui::vec2(TOUR.len() as f32 * 14.0, 10.0), egui::Sense::hover());
                    for i in 0..TOUR.len() {
                        let c = egui::pos2(r.left() + 5.0 + i as f32 * 14.0, r.center().y);
                        let col = if i == page { theme::accent() } else { theme::with_alpha(theme::text_2(), 0.35) };
                        ui.painter().circle_filled(c, if i == page { 4.0 } else { 3.0 }, col);
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        // папка уже подходит — главная кнопка «Дальше»; иначе главное — выбрать или задать
                        let calm = p.action.is_none() || (p.action == Some(Step::Folder) && found != Some(0));
                        let button = |ui: &mut egui::Ui, main: bool, text: &str| if main { theme::primary_button(ui, text) } else { theme::ghost_button(ui, text) }.clicked();
                        let mut next = false;
                        for forward in [calm, !calm] {
                            if forward {
                                let text = if last { "Начать" } else if p.action == Some(Step::Password) { "Позже" } else { "Дальше" };
                                next = button(ui, calm, text) || (calm && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                            } else if let Some(step) = p.action {
                                let text = if step == Step::Folder { "Выбрать папку…" } else { "Задать пароль" };
                                if button(ui, !calm, text) {
                                    if step == Step::Password {
                                        self.tour = None;
                                    }
                                    act = Some(if step == Step::Folder { HelpAct::PickFolder } else { HelpAct::SetPassword });
                                }
                            }
                        }
                        if next && self.tour.is_some() {
                            self.tour = (!last).then_some(page + 1);
                            if last {
                                act = Some(HelpAct::TourDone);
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
            let open = theme::dialog(ctx, "Что умеет Верстак", w, Some(h), |ui| {
                theme::scroll(ui, "features", ui.available_height(), false, |ui| {
                    for f in FEATURES {
                        ui.label(egui::RichText::new(f.title).font(theme::semi(14.0)));
                        ui.add(egui::Label::new(egui::RichText::new(f.text).color(theme::text_2())).wrap());
                        ui.add_space(8.0);
                    }
                    ui.label(egui::RichText::new("Клавиши").font(theme::semi(14.0)));
                    ui.add_space(2.0);
                    shortcuts(ui);
                    ui.add_space(10.0);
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
