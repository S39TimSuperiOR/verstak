//! Подсказки: короткое знакомство при первом запуске и окно «Что умеет Верстак».
//! О чём рассказывать, зависит от того, чем человек занимается (см. work.rs).

use crate::theme;
use crate::work::{Work, Works};
use eframe::egui;
use std::path::{Path, PathBuf};

/// Клавиши внутри Верстака: (сочетание, что делает)
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+F", "поиск: файлы, папки, проекты и текст внутри файлов"),
    ("↑ ↓  Enter", "выбрать строку и открыть: файл — здесь, папку — в Проводнике"),
    ("Alt+→", "развернуть или свернуть папку, проект"),
    ("Shift+Enter", "главная кнопка строки: исходник — в редактор, модель — в слайсер"),
    ("Ctrl+Enter", "открыть файл в его программе"),
    ("Alt+1 … 4", "у выбранного проекта: папка, редактор, терминал, плата"),
    ("← →", "в просмотре: предыдущий и следующий файл"),
    ("Ctrl+S", "сохранить правку (прежняя версия уходит в копии)"),
    ("Ctrl+N", "новый проект по шаблону"),
    ("F5", "перечитать папку проектов"),
    ("Esc", "назад, очистить поиск, спрятать панель"),
];

/// Абзац: для какого занятия (`None` — для всех) и сам текст
type Part = (Option<Work>, &'static str);

struct Page {
    title: &'static str,
    text: &'static [Part],
    action: Option<Step>,
}

/// Что можно сделать прямо на странице знакомства
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Work,
    Folder,
    Password,
}

/// Знакомство: несколько экранов, по одному на главную возможность
const TOUR: &[Page] = &[
    Page {
        title: "Привет! Это Верстак",
        text: &[
            (None, "Все твои проекты — в одной панели у правого края экрана."),
            (None, "Показать и спрятать: клик по язычку справа или Ctrl+Alt+Space из любой программы. Кликнул в другое окно — панель уезжает сама."),
        ],
        action: None,
    },
    Page {
        title: "Чем ты занимаешься?",
        text: &[(None, "Отметь всё своё — Верстак подстроит шаблоны, фильтры и подсказки. Запретов нет: любой файл виден и открывается.")],
        action: Some(Step::Work),
    },
    Page {
        title: "Где лежат твои проекты?",
        text: &[(None, "Верстак показывает всё из одной папки. Файлы он не переносит и не меняет, а выбрать другую папку можно в любой момент в Настройках.")],
        action: Some(Step::Folder),
    },
    Page {
        title: "Новое — сразу сверху",
        text: &[
            (None, "Панель открывается на «Свежем»: первыми стоят папки, где только что что-то появилось. Сохранил или скачал файл — он уже здесь, искать папку не нужно."),
            (Some(Work::Code), "Пишешь код? Файлы, которые ты правил последними, — тоже здесь: одно нажатие, и редактор откроет их вместе с проектом."),
            (Some(Work::Models), "Печатаешь на 3D-принтере? У моделей есть кнопка «В слайсер»: одно нажатие — и деталь открыта для печати."),
        ],
        action: None,
    },
    Page {
        title: "Найти что угодно",
        text: &[
            (None, "Просто начни печатать: найдутся файлы, папки, проекты и текст внутри них — в документах, таблицах, PDF и коде. «Проект» найдёт и proekt.pdf, и даже «ghjtrn», если забыл переключить раскладку."),
            (None, "Стрелки ↑ ↓ — выбрать, Enter — открыть, Esc — очистить поиск."),
        ],
        action: None,
    },
    Page {
        title: "Смотреть файлы без программ",
        text: &[
            (None, "Клик по файлу — просмотр прямо в панели: PDF, картинки, Excel, Word, SVG, текст и код, 3D-модели (STL, 3MF, OBJ), платы KiCad."),
            (None, "Таблицы, документы и текст можно править. Перед сохранением прежняя версия копируется в «Копии правок»."),
        ],
        action: None,
    },
    Page {
        title: "Полка и буфер",
        text: &[
            (None, "Любой файл из списка можно утащить мышкой в Telegram, письмо, Проводник или другую программу. А если перетащить файлы на язычок, они лягут на полку: оттуда их удобно разложить по проекту или отправить дальше."),
            (None, "Ctrl+Alt+V — история скопированного текста и свои заготовки."),
        ],
        action: None,
    },
    Page {
        title: "Проекты, GitHub, флешка",
        text: &[
            (None, "«Новый проект» — готовая папка по шаблону: {шаблоны}. Можно добавить и свои."),
            (None, "В меню «•••» — GitHub (версии проектов в приватных репозиториях, пароли не уйдут) и флешка: все проекты в зашифрованный архив перед переустановкой Windows."),
        ],
        action: None,
    },
    Page {
        title: "Пароль для флешки",
        text: &[
            (None, "Задай пароль Верстака — без него никто не выгрузит твои проекты на флешку через Верстак."),
            (None, "Этим же паролем шифруется архив: на новом компьютере он понадобится, чтобы загрузить проекты обратно. Можно и позже — Настройки → Данные."),
        ],
        action: Some(Step::Password),
    },
    Page {
        title: "Под себя",
        text: &[
            (None, "В «Настройках» — темы, тёмные и светлая, твои занятия, ширина панели, клавиши и автозапуск."),
            (None, "Забыл, что где? Меню «•••» → «Что умеет Верстак» — все возможности и клавиши."),
        ],
        action: None,
    },
];

/// Раздел справки: название, что это и как пользоваться, кому это нужно (пусто — всем)
struct Feature {
    title: &'static str,
    text: &'static str,
    work: &'static [Work],
}

const fn all(title: &'static str, text: &'static str) -> Feature {
    Feature { title, text, work: &[] }
}

const KOMPAS: &str = "КОМПАС-3D";

const FEATURES: &[Feature] = &[
    all("Язычок и панель", "Клик по язычку справа или Ctrl+Alt+Space. Точка на язычке — появились новые файлы или остались несохранённые правки. Правый клик по язычку — настройки; ширина панели и место язычка — в Настройках → Панель."),
    all("Чем занимаешься", "Отметь это в Настройках → Основное, можно несколько — и Верстак подстроится: предложит подходящие шаблоны, поставит твои фильтры первыми, уберёт лишние настройки и подсказки. Запретов нет: любой файл виден и открывается."),
    all("Свежее", "Папки, где что-то появилось или изменилось, — новые сверху. Список обновляется сам. Клик по папке показывает её файлы; один файл в нескольких форматах — одна строка. Новое из «Загрузок» и с рабочего стола тоже здесь (выключается в Настройках → Основное)."),
    Feature {
        title: "Код",
        text: "Исходники, которые ты правил последними, — в «Свежем». Кнопка редактора или Shift+Enter открывает файл вместе с проектом, а клик по строке, найденной поиском, — прямо на ней. На чём написан проект, Верстак понимает сам. Сборку и чужие библиотеки (node_modules, venv, bin…) он не показывает. Редактор выбирается в Настройках → Основное.",
        work: &[Work::Code, Work::Boards],
    },
    Feature {
        title: "В слайсер",
        text: "Кнопка у каждой модели или Shift+Enter. Открывает слайсер, который в Windows открывает STL; другой можно выбрать в Настройках → Основное, остальные найденные — в меню файла. В меню папки — «Всё в слайсер». Пометка «устарел» — модель (КОМПАС, Fusion, SolidWorks, FreeCAD и другие) поправили после выгрузки: Верстак спросит, что открыть, чтобы не напечатать прежнюю деталь.",
        work: &[Work::Models],
    },
    Feature {
        title: KOMPAS,
        text: "Модель .m3d или .a3d перед печатью Верстак сам сохраняет в STL — в папку export проекта, это несколько секунд. Твой открытый КОМПАС и сама модель не затрагиваются. Поправил модель — STL сделается заново, прежний уйдёт в копии. STEP — в меню файла.",
        work: &[Work::Models],
    },
    Feature {
        title: "Платы",
        text: "Плату и схему KiCad можно посмотреть прямо в панели. У проекта есть «Для завода»: Gerber, BOM и CPL одним архивом для JLCPCB и PCBWay.",
        work: &[Work::Boards],
    },
    all("Поиск", "Сразу по файлам, папкам, проектам и тексту внутри документов, таблиц, PDF и кода. Понимает транслит (отчёт — otchet) и забытую раскладку. Можно несколько слов: «договор май pdf», а по имени папки найдутся все её файлы. Файлы, которые лежат только в облаке OneDrive, находятся по имени и ради поиска не скачиваются."),
    all("Фильтры", "Кнопки под поиском оставляют один тип: код, документы, PDF, фото, 3D, платы… Видны только те, что у тебя есть, твои — первыми. Цифра рядом — сколько там проектов. Воронка — папка, статус и порядок проектов. Фильтр действует и на «Свежее», и на поиск."),
    all("Проекты", "Каждая папка в папке проектов — карточка, названия и вложенность — любые. На ней статус и кнопки, «Файлы» раскрывает всё по папкам, звёздочка закрепляет наверху. Проектов много — переключись на компактный список кнопкой слева от «Сначала новые»."),
    all("Просмотр и правка", "PDF, картинки, Excel, Word, SVG, текст и код, STL/3MF/OBJ, KiCad. Ctrl+колесо — крупнее, тяни мышью — двигать, ← → — соседние файлы. Excel, Word и текст можно править: Ctrl+S сохраняет, прежняя версия остаётся в копиях."),
    all("Меню файла", "Правый клик или «•••»: открыть в программе, показать в папке, копировать файл (потом Ctrl+V в Telegram или письмо), положить на полку, конвертировать. Файл можно и просто утащить мышкой в другую программу."),
    all("Полка", "Временное место для файлов: перетащи их на язычок или панель. Оттуда — в другие программы, «Переместить в проект» (файлы сами лягут в подходящие папки: PDF — в «Документы», фото — в «Фото», модели — в «Модели»), картинки в один PDF, сжатие фото."),
    all("Буфер", "История скопированного текста (только в памяти; пароли из менеджеров паролей не запоминаются) и заготовки — фразы, которые часто вставляешь. Ctrl+Alt+V."),
    all("Конвертер", "В меню файла: картинки → PDF или сжатый JPG, Excel ↔ CSV, STL ↔ 3MF, плата KiCad → файлы для завода. Результат кладётся рядом и на полку, ничего не перезаписывается."),
    all("Новый проект", "Кнопка вверху или Ctrl+N: шаблон, название, папка. Всё внутри создаётся само, а прошлый шаблон предлагается первым. В списке — шаблоны для твоих занятий, остальные — по кнопке «Все шаблоны». Шаблон — файл .toml: его можно поменять или добавить свой (Настройки → Данные)."),
    all("GitHub", "Правый клик по проекту → «Загрузить на GitHub…»: он уйдёт в приватный репозиторий, а дальше версии сохраняются одной кнопкой. Все проекты и вход — в меню «•••» → «GitHub» (нужен Git for Windows). Перед отправкой Верстак ищет пароли в коде — и в прошлых версиях, которые ещё не ушли, — и не даст их выложить. Скачанные библиотеки, сборка и файл .env на GitHub не уходят: если в проекте нет .gitignore, Верстак добавит свой."),
    all("Флешка", "Меню «•••» → «Флешка»: все проекты в один архив AES-256 с паролем и проверкой. На флешку же кладётся Верстак — после переустановки Windows запусти его оттуда и загрузи проекты обратно."),
    all("Темы", "Настройки → Вид: Изумруд, Кобальт, Гранат, Неон и светлая — Опал. Там же живой фон и плотность. Если в Windows выключены «Эффекты анимации», Верстак тоже не двигается."),
    all("Обновления", "Когда выходит новая версия, вверху панели появляется кнопка «Обновить». Проверку можно выключить в Настройках → Данные."),
];

#[derive(Default)]
pub struct Help {
    features_open: bool,
    /// КОМПАС-3D есть на компьютере — тогда о нём и рассказываем
    kompas: bool,
    tour: Option<usize>,
    /// только вопрос «Чем ты занимаешься?», без остального знакомства
    only_work: bool,
    /// где ещё могут лежать проекты — смотрим один раз
    places: Option<Vec<PathBuf>>,
}

/// Что Верстак знает о человеке — для страниц знакомства
pub struct Facts<'a> {
    /// папка проектов и сколько в ней нашлось (None — ещё ищем)
    pub root: &'a Path,
    pub found: Option<usize>,
    /// чем занимается: выбрал сам или похоже на то
    pub works: Works,
    pub chosen: bool,
}

/// Что сделать после окна справки
pub enum HelpAct {
    /// знакомство пройдено или пропущено — больше не показывать
    TourDone,
    /// человек отметил, чем занимается
    Work(Works),
    /// со страницы знакомства — задать пароль для флешки
    SetPassword,
    /// со страницы знакомства — выбрать папку проектов; знакомство остаётся на той же странице
    PickFolder,
    /// взять одну из найденных папок
    Folder(PathBuf),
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

/// Текст страницы: общее и то, что нужно для занятий человека
fn page_text(p: &Page, works: Works) -> String {
    let samples: Vec<&str> = Work::ALL.into_iter().filter(|w| works.on(*w)).map(Work::sample).collect();
    let parts: Vec<String> = p.text.iter().filter(|(w, _)| w.is_none_or(|w| works.on(w))).map(|(_, t)| t.replace("{шаблоны}", &samples.join(", "))).collect();
    parts.join("\n\n")
}

/// Плитки занятий: в две колонки, а в узкой панели — в одну. Возвращает новый выбор
pub fn work_tiles(ui: &mut egui::Ui, works: Works) -> Option<Works> {
    const GAP: f32 = 8.0;
    let cols = if ui.available_width() >= 380.0 { 2 } else { 1 };
    let width = ((ui.available_width() - GAP * (cols - 1) as f32) / cols as f32).floor();
    let mut out = None;
    ui.spacing_mut().item_spacing = egui::vec2(GAP, GAP);
    for line in Work::ALL.chunks(cols) {
        ui.horizontal(|ui| {
            for w in line {
                if theme::choice(ui, w.icon(), w.name(), w.about(), works.has(*w), width).clicked() {
                    out = Some(works.toggled(*w));
                }
            }
        });
    }
    out
}

impl Help {
    pub fn show_features(&mut self) {
        self.features_open = true;
        self.kompas = crate::kompas::available();
        self.tour = None;
    }

    pub fn start_tour(&mut self) {
        (self.tour, self.only_work, self.places) = (Some(0), false, None);
        self.features_open = false;
    }

    /// Один вопрос для тех, кто пользовался Верстаком ещё до выбора занятий
    pub fn ask_work(&mut self) {
        self.tour = TOUR.iter().position(|p| p.action == Some(Step::Work));
        self.only_work = true;
    }

    pub fn is_open(&self) -> bool {
        self.features_open || self.tour.is_some()
    }

    /// Esc: закрыть то, что открыто. Возвращает true, если было что закрывать.
    pub fn close(&mut self) -> Option<HelpAct> {
        self.features_open = false;
        self.tour.take().map(|_| HelpAct::TourDone)
    }

    pub fn ui(&mut self, ctx: &egui::Context, facts: &Facts) -> Vec<HelpAct> {
        let area = theme::panel(ctx);
        let w = (area.width() - 48.0).clamp(280.0, 520.0);
        let mut acts = Vec::new();
        if let Some(page) = self.tour {
            self.page(ctx, w, page.min(TOUR.len() - 1), facts, &mut acts);
        }
        if self.features_open {
            let h = (area.height() - 60.0).clamp(300.0, 680.0);
            let open = theme::dialog(ctx, "Что умеет Верстак", w, Some(h), |ui| {
                theme::scroll(ui, "features", ui.available_height(), false, |ui| {
                    let useful = |f: &&Feature| (f.work.is_empty() || f.work.iter().any(|w| facts.works.on(*w))) && (f.title != KOMPAS || self.kompas);
                    for f in FEATURES.iter().filter(useful) {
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
        acts
    }

    /// Одна страница знакомства
    fn page(&mut self, ctx: &egui::Context, width: f32, page: usize, facts: &Facts, acts: &mut Vec<HelpAct>) {
        let p = &TOUR[page];
        let last = page + 1 >= TOUR.len();
        theme::dialog_window(ctx, "Знакомство", width, None).show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                theme::logo(ui, false, false);
                if self.only_work {
                    ui.label(egui::RichText::new("Верстак подстроится под тебя").size(12.0).color(theme::text_2()));
                    return;
                }
                ui.label(egui::RichText::new(format!("{} из {}", page + 1, TOUR.len())).size(12.0).color(theme::text_2()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !last && theme::text_button(ui, "", "Пропустить").clicked() {
                        self.tour = None;
                        acts.push(HelpAct::TourDone);
                    }
                });
            });
            ui.add_space(10.0);
            // одинаковая высота на всех страницах — кнопка «Дальше» не прыгает; на низком экране листается только текст
            let room = theme::panel(ctx).height() - 200.0;
            theme::scroll(ui, ("tour", page), room, true, |ui| {
                ui.set_min_height(if self.only_work { 0.0 } else { room.min(256.0) });
                ui.label(egui::RichText::new(p.title).size(20.0).family(theme::semibold()).color(theme::text()));
                ui.add_space(8.0);
                ui.add(egui::Label::new(egui::RichText::new(page_text(p, facts.works)).size(14.0).color(theme::text())).wrap());
                match p.action {
                    Some(Step::Work) => {
                        ui.add_space(8.0);
                        acts.extend(ui.scope(|ui| work_tiles(ui, facts.works)).inner.map(HelpAct::Work));
                    }
                    Some(Step::Folder) => self.folder(ui, facts, acts),
                    _ => {}
                }
            });
            ui.add_space(14.0);
            if self.only_work {
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Готово").clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        self.tour = None;
                        acts.extend(agreed(facts));
                        acts.push(HelpAct::TourDone);
                    }
                    theme::hint(ui, "Поменять можно в Настройках → Основное");
                });
                ui.add_space(4.0);
                return;
            }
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
                let ask = p.action.filter(|a| *a != Step::Work);
                let calm = ask.is_none() || (ask == Some(Step::Folder) && facts.found != Some(0));
                let button = |ui: &mut egui::Ui, main: bool, text: &str| if main { theme::primary_button(ui, text) } else { theme::ghost_button(ui, text) }.clicked();
                let mut next = false;
                for forward in [calm, !calm] {
                    if forward {
                        let text = if last { "Начать" } else if ask == Some(Step::Password) { "Позже" } else { "Дальше" };
                        next = button(ui, calm, text) || (calm && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                    } else if let Some(step) = ask {
                        let text = if step == Step::Folder { "Выбрать папку…" } else { "Задать пароль" };
                        if button(ui, !calm, text) {
                            if step == Step::Password {
                                self.tour = None;
                            }
                            acts.push(if step == Step::Folder { HelpAct::PickFolder } else { HelpAct::SetPassword });
                        }
                    }
                }
                if next && self.tour.is_some() {
                    if p.action == Some(Step::Work) {
                        acts.extend(agreed(facts));
                    }
                    self.tour = (!last).then_some(page + 1);
                    if last {
                        acts.push(HelpAct::TourDone);
                    }
                }
                if page > 0 && theme::ghost_button(ui, "Назад").clicked() {
                    self.tour = Some(page - 1);
                }
            });
            ui.add_space(4.0);
        });
    }

    /// Папка проектов: какая сейчас, что в ней и какие ещё нашлись на компьютере
    fn folder(&mut self, ui: &mut egui::Ui, facts: &Facts, acts: &mut Vec<HelpAct>) {
        let root = facts.root;
        ui.add_space(12.0);
        ui.add(egui::Label::new(egui::RichText::new(root.display().to_string()).font(theme::semi(14.0)).color(theme::text())).wrap());
        let state = match facts.found {
            None => "Смотрю, что внутри…".to_string(),
            Some(0) if !root.exists() && *root == crate::config::first_root() => "Такой папки ещё нет — Верстак её создаст.".to_string(),
            Some(0) if !root.exists() => "Сейчас этой папки нет — выбери другую.".to_string(),
            Some(0) => "Проектов здесь пока нет.".to_string(),
            Some(n) => format!("Внутри {}.", theme::plural(n, "проект", "проекта", "проектов")),
        };
        ui.label(egui::RichText::new(state).size(13.0).color(theme::text_2()));
        let places = self.places.get_or_insert_with(crate::config::known_roots);
        if places.iter().all(|p| p == root) {
            return;
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            ui.label(egui::RichText::new("Ещё нашлись:").size(13.0).color(theme::text_2()));
            for p in places.iter().filter(|p| *p != root).take(5) {
                if theme::chip(ui, &crate::config::short(p), false).on_hover_text(p.display().to_string()).clicked() {
                    acts.push(HelpAct::Folder(p.clone()));
                }
            }
        });
    }
}

/// Отмеченное за человека он видел и согласился — запоминаем как его выбор
fn agreed(facts: &Facts) -> Option<HelpAct> {
    (!facts.chosen && !facts.works.is_empty()).then_some(HelpAct::Work(facts.works))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_fit_the_person() {
        let coder = Works::default().with(Work::Code);
        let all: Vec<String> = TOUR.iter().map(|p| page_text(p, coder)).collect();
        let text = all.join("\n");
        for foreign in ["слайсер", "принтер", "деталь", "ESP32", "{"] {
            assert!(!text.contains(foreign), "тому, кто пишет код, ни к чему «{foreign}»");
        }
        assert!(text.contains("правил последними") && text.contains("программа, сайт."));
        let maker = page_text(&TOUR[3], Works::default().with(Work::Models));
        assert!(maker.contains("В слайсер") && !maker.contains("код"));
        let any = page_text(&TOUR[3], Works::default());
        assert!(any.contains("В слайсер") && any.contains("код"), "неизвестно, кто это, — рассказываем обо всём");
        let help = |works: Works| FEATURES.iter().filter(|f| f.work.is_empty() || f.work.iter().any(|w| works.on(*w))).map(|f| f.title).collect::<Vec<_>>();
        assert!(help(coder).contains(&"Код") && !help(coder).contains(&"В слайсер") && !help(coder).contains(&"Платы"));
        assert_eq!(help(Works::default()).len(), FEATURES.len());
    }
}
