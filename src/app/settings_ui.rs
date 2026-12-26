//! Окно «Настройки»: разделы-вкладки, подписи слева, пояснения под каждым пунктом.

use super::*;

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum SetTab {
    #[default]
    Main,
    Look,
    Panel,
    Keys,
    Data,
}

impl SetTab {
    const ALL: [(SetTab, &'static str); 5] = [
        (SetTab::Main, "Основное"),
        (SetTab::Look, "Вид"),
        (SetTab::Panel, "Панель"),
        (SetTab::Keys, "Клавиши"),
        (SetTab::Data, "Данные"),
    ];
}

/// Форма «пароль Верстака»: задать, сменить или убрать
pub(super) struct LockForm {
    has: bool,
    remove: bool,
    old: String,
    new1: String,
    new2: String,
    err: Option<String>,
}

impl LockForm {
    pub(super) fn new(has: bool) -> Self {
        Self { has, remove: false, old: String::new(), new1: String::new(), new2: String::new(), err: None }
    }
}

/// Ширина колонки с подписями (в широком окне)
const LABEL_W: f32 = 140.0;

/// Список найденных на компьютере программ и «выбрать свою». `value` — как хранится в настройках, `empty` — что значит пустое
fn program_combo(ui: &mut egui::Ui, id: &str, value: &mut String, empty: &str, found: &[(String, String)], title: &str) {
    let own = || PathBuf::from(value.trim().trim_matches('"')).file_stem().unwrap_or_default().to_string_lossy().to_string();
    let current = if value.trim().is_empty() { empty.to_string() } else { found.iter().find(|(_, v)| v == value).map(|(n, _)| n.clone()).unwrap_or_else(own) };
    let mut pick = false;
    theme::combo(id, ui.available_width().min(260.0), current).show_ui(ui, |ui| {
        ui.selectable_value(value, String::new(), empty);
        for (name, v) in found {
            ui.selectable_value(value, v.clone(), name);
        }
        if cfg!(windows) {
            ui.separator();
            pick = ui.selectable_label(false, "Выбрать программу…").clicked();
        }
    });
    if pick {
        if let Some(p) = crate::platform::pick_program(title) {
            *value = p.display().to_string();
        }
    }
}

/// Строка настроек: подпись слева (в узком окне — сверху), справа элементы и пояснение под ними.
fn row(ui: &mut egui::Ui, label: &str, help: &str, add: impl FnOnce(&mut egui::Ui)) {
    let narrow = ui.available_width() < 420.0;
    if narrow {
        theme::section(ui, label);
        ui.horizontal_wrapped(|ui| add(ui));
        theme::hint(ui, help);
    } else {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(LABEL_W, 28.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_size(egui::vec2(LABEL_W, 28.0));
                ui.label(egui::RichText::new(label).color(theme::text_2()));
            });
            ui.vertical(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 28.0),
                    egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                    |ui| {
                        ui.set_min_height(28.0);
                        add(ui)
                    },
                );
                theme::hint(ui, help);
            });
        });
    }
    ui.add_space(12.0);
}

/// Сочетание клавиш из нажатия: «Ctrl+Alt+Space». Только то, что понимает global-hotkey.
fn combo_text(key: egui::Key, m: egui::Modifiers) -> Option<String> {
    use egui::Key;
    let name = match key {
        Key::Space => "Space".to_string(),
        Key::Enter => "Enter".to_string(),
        Key::Tab => "Tab".to_string(),
        Key::Backspace => "Backspace".to_string(),
        Key::Delete => "Delete".to_string(),
        Key::Insert => "Insert".to_string(),
        Key::Home => "Home".to_string(),
        Key::End => "End".to_string(),
        Key::PageUp => "PageUp".to_string(),
        Key::PageDown => "PageDown".to_string(),
        Key::ArrowUp => "ArrowUp".to_string(),
        Key::ArrowDown => "ArrowDown".to_string(),
        Key::ArrowLeft => "ArrowLeft".to_string(),
        Key::ArrowRight => "ArrowRight".to_string(),
        k => {
            let n = k.name();
            let letter = n.len() == 1 && n.chars().all(|c| c.is_ascii_alphanumeric());
            let fkey = n.starts_with('F') && n.len() <= 3 && n[1..].chars().all(|c| c.is_ascii_digit());
            if !(letter || fkey) {
                return None;
            }
            n.to_uppercase()
        }
    };
    let fkey = name.starts_with('F') && name.len() >= 2 && name[1..].chars().all(|c| c.is_ascii_digit());
    let mut parts = Vec::new();
    if m.ctrl || m.command {
        parts.push("Ctrl");
    }
    if m.alt {
        parts.push("Alt");
    }
    if m.shift {
        parts.push("Shift");
    }
    // без Ctrl/Alt сочетание перехватит обычный набор текста; F-клавиши можно и одни
    if !fkey && !(m.ctrl || m.command || m.alt) {
        return None;
    }
    parts.push(&name);
    Some(parts.join("+"))
}

/// Какое поле сейчас ждёт нажатия (временная память egui)
#[allow(deprecated)]
fn rec_id() -> egui::Id {
    egui::Id::new("hk_rec")
}

/// Поле «нажми сочетание»: клик — ждём клавиши, Esc — отмена, × — очистить.
fn hotkey_field(ui: &mut egui::Ui, id: &str, value: &mut String) {
    let rec_id = rec_id();
    let recording = ui.ctx().data(|d| d.get_temp::<String>(rec_id)).as_deref() == Some(id);
    if recording {
        let mut done = false;
        let got = ui.ctx().input_mut(|i| {
            let mut got = None;
            i.events.retain(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => {
                    if *key == egui::Key::Escape {
                        done = true;
                    } else if let Some(t) = combo_text(*key, *modifiers) {
                        got = Some(t);
                    }
                    false
                }
                egui::Event::Text(_) => false,
                _ => true,
            });
            got
        });
        if let Some(t) = got {
            *value = t;
            done = true;
        }
        let r = theme::chip(ui, "Нажми сочетание…  (Esc — отмена)", true);
        if done || r.clicked() || r.clicked_elsewhere() {
            ui.ctx().data_mut(|d| d.remove::<String>(rec_id));
        }
        ui.ctx().request_repaint();
    } else {
        let label = if value.trim().is_empty() { "не задано".to_string() } else { value.clone() };
        if theme::ghost_button(ui, &label).on_hover_text("Нажми и затем нужное сочетание клавиш").clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(rec_id, id.to_string()));
        }
        if !value.is_empty() && theme::ghost_button(ui, "×").on_hover_text("Без клавиши").clicked() {
            value.clear();
        }
    }
}

/// Идёт запись сочетания — Esc в этот момент не должен закрывать окно
pub(super) fn recording_hotkey(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<String>(rec_id())).is_some()
}

impl VerstakApp {
    /// Открыть настройки (на нужном разделе). Глобальные клавиши на это время отпускаем,
    /// чтобы их можно было переназначить.
    pub(super) fn open_settings(&mut self, tab: Option<SetTab>) {
        self.settings_draft = self.cfg.clone();
        // автозапуск мог включить установщик — показываем, как есть на самом деле
        if let Some(on) = actions::autostart_enabled() {
            self.settings_draft.autostart = on;
        }
        self.settings_autostart_was = self.settings_draft.autostart;
        self.settings_root_text = self.cfg.projects_root.display().to_string();
        self.editors = actions::editors();
        self.has_git = crate::git::git_exe().is_some();
        if let Some(e) = &self.editor {
            self.settings_draft.editor_cmd = e.cmd.clone(); // выбранного может не быть на этом компьютере — показываем тот, что работает
            if !self.editors.iter().any(|x| x.cmd == e.cmd) {
                self.editors.push(e.clone()); // свой — рядом с найденными
            }
        }
        if let Some(t) = tab {
            self.settings_tab = t;
        }
        self.settings_open = true;
        self.unregister_hotkeys();
    }

    /// Поля формы пароля. Возвращает сообщение, когда пароль сохранён или убран.
    fn lock_form_ui(&mut self, ui: &mut egui::Ui) -> Option<String> {
        let f = self.lock_form.as_mut()?;
        let mut done = None;
        let mut close = false;
        theme::card_frame(ui, |ui| {
            ui.add_space(6.0);
            let field = |ui: &mut egui::Ui, hint: &str, v: &mut String| {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.add(egui::TextEdit::singleline(v).password(true).hint_text(hint.to_string()).desired_width((ui.available_width() - 12.0).min(280.0)));
                });
            };
            if f.has {
                field(ui, "Текущий пароль", &mut f.old);
            }
            if !f.remove {
                field(ui, "Новый пароль, от 8 символов", &mut f.new1);
                field(ui, "Новый пароль ещё раз", &mut f.new2);
            }
            if let Some(e) = &f.err {
                ui.label(egui::RichText::new(e).color(theme::red()).size(12.0));
            }
            ui.horizontal(|ui| {
                let label = if f.remove { "Убрать пароль" } else { "Сохранить пароль" };
                if theme::primary_button(ui, label).clicked() {
                    f.err = None;
                    if f.has && !crate::lock::check(&self.cfg.usb_lock, &f.old) {
                        f.err = Some("Текущий пароль не подходит".into());
                        f.old.clear();
                    } else if f.remove {
                        self.cfg.usb_lock.clear();
                        done = Some("Пароль Верстака убран".to_string());
                    } else if let Some(e) = crate::backup::password_problem(&f.new1) {
                        f.err = Some(e);
                    } else if f.new1 != f.new2 {
                        f.err = Some("Пароли не совпадают".into());
                    } else {
                        match crate::lock::make(&f.new1) {
                            Ok(h) => {
                                self.cfg.usb_lock = h;
                                done = Some("Пароль Верстака сохранён".to_string());
                            }
                            Err(e) => f.err = Some(e),
                        }
                    }
                }
                if theme::ghost_button(ui, "Отмена").clicked() {
                    close = true;
                }
            });
            if !f.remove {
                theme::hint(ui, "Запомни его: на новом компьютере без этого пароля проекты с флешки не загрузить.");
            }
        });
        ui.add_space(12.0);
        if done.is_some() {
            // сохраняем сразу, не дожидаясь «Сохранить» внизу
            self.settings_draft.usb_lock = self.cfg.usb_lock.clone();
            if let Err(e) = self.cfg.save() {
                done = None;
                self.notify(format!("Пароль не сохранился: {e}"), true);
            }
            close = true;
        }
        if close {
            self.lock_form = None;
        }
        done
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, open_usb: &mut Option<bool>) {
        let d = &mut self.settings_draft;
        match self.settings_tab {
            SetTab::Main => {
                let works = d.work.as_ref().map_or(self.works, |w| Works::from_ids(w));
                let how = if d.work.is_none() && !works.is_empty() { " Отмечено то, что видно по твоим проектам." } else { "" };
                let help = format!("Можно несколько. Под это подстраиваются шаблоны, порядок фильтров, «Свежее» и подсказки, а файлы видны и открываются любые.{how}");
                row(ui, "Чем занимаешься", &help, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for w in Work::ALL {
                        if theme::chip_icon(ui, w.icon(), w.name(), works.has(w)).on_hover_text(w.about()).clicked() {
                            d.work = Some(works.toggled(w).ids());
                        }
                    }
                });
                row(ui, "Папка проектов", "Здесь Верстак ищет проекты: каждая папка внутри — проект или группа проектов. Папки, чьё имя начинается с «_» или с точки, он пропускает.", |ui| {
                    let button = if cfg!(windows) { theme::button_width(ui, "Выбрать…") + ui.spacing().item_spacing.x } else { 0.0 };
                    ui.add(egui::TextEdit::singleline(&mut self.settings_root_text).desired_width((ui.available_width() - button).max(120.0)));
                    if cfg!(windows) && theme::ghost_button(ui, "Выбрать…").clicked() {
                        if let Some(p) = crate::platform::pick_folder("Папка проектов", &PathBuf::from(self.settings_root_text.trim())) {
                            self.settings_root_text = p.display().to_string();
                        }
                    }
                });
                if works.on(Work::Code) || works.on(Work::Boards) {
                    row(ui, "Редактор кода", "Кнопка редактора — у проектов с кодом и у исходников.", |ui| {
                        let found: Vec<(String, String)> = self.editors.iter().map(|e| (e.name.clone(), e.cmd.clone())).collect();
                        program_combo(ui, "editor", &mut d.editor_cmd, "Не нужен", &found, "Редактор кода");
                    });
                }
                if works.on(Work::Models) {
                    row(ui, "Слайсер", "Сюда уходят модели по кнопке «В слайсер». Остальные найденные — в меню файла.", |ui| {
                        let found: Vec<(String, String)> = self.slicers.iter().map(|s| (s.name.clone(), s.setting())).collect();
                        program_combo(ui, "slicer", &mut d.slicer, "Как в Windows (открывает STL)", &found, "Программа-слайсер");
                    });
                }
                row(ui, "Свежее", "Скачал файл — он появится в «Свежем» и в поиске рядом с проектами.", |ui| {
                    ui.checkbox(&mut d.fresh_places, "Показывать «Загрузки» и рабочий стол");
                });
                if self.has_git || works.on(Work::Code) || works.on(Work::Boards) {
                    row(ui, "Новые проекты", "Чтобы сразу вести версии (нужен установленный Git).", |ui| {
                        ui.checkbox(&mut d.git_init, "Создавать git-репозиторий");
                    });
                }
                row(ui, "Запуск", "Язычок появится сам после включения компьютера.", |ui| {
                    ui.checkbox(&mut d.autostart, "Вместе с Windows");
                });
            }
            SetTab::Look => {
                // темы — картинками: что получится, видно до щелчка
                let mut pick = None;
                let w = ui.available_width();
                let cols = if w >= 440.0 { theme::THEMES.len() } else { 3 };
                let each = ((w - 10.0 * (cols - 1) as f32 - 4.0) / cols as f32).floor();
                ui.add_space(3.0);
                for line in theme::THEMES.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.add_space(2.0);
                        for t in line {
                            if theme::theme_card(ui, t, d.accent == t.id, each).clicked() {
                                pick = Some(t.id);
                            }
                        }
                    });
                }
                ui.add_space(8.0);
                if let Some(id) = pick {
                    d.accent = id.into();
                    theme::set(id); // предпросмотр сразу
                    theme::apply_visuals(ui.ctx());
                }
                row(ui, "Живой фон", "Свет медленно плывёт, а по главной кнопке изредка пробегает блик. Панель закрыта или неактивна — всё стоит и не тратит батарею.", |ui| {
                    ui.checkbox(&mut d.live_background, "Включить");
                });
                row(ui, "Плотность фона", "Меньше — сквозь Верстак виден рабочий стол.", |ui| {
                    theme::slider(ui, &mut d.opacity_pct, 50..=100, " %");
                });
                // у панели Windows размывала бы и прозрачные поля вокруг неё — углы стали бы квадратными
                if !d.dock_right {
                    row(ui, "Стекло Windows", "Размытие того, что под окном. Видно, когда плотность фона меньше 100 %.", |ui| {
                        const ALL: [(&str, &str); 4] = [("none", "Выключено"), ("blur", "Размытие"), ("acrylic", "Акрил"), ("mica", "Mica (Windows 11)")];
                        let cur = ALL.iter().find(|e| e.0 == d.effect).unwrap_or(&ALL[0]).1;
                        theme::combo("effect", 200.0, cur).show_ui(ui, |ui| {
                            for (id, name) in ALL {
                                ui.selectable_value(&mut d.effect, id.to_string(), name);
                            }
                        });
                    });
                }
            }
            SetTab::Panel => {
                row(ui, "Вид окна", "", |ui| {
                    ui.vertical(|ui| {
                        ui.radio_value(&mut d.dock_right, true, "Выдвижная панель с язычком справа");
                        ui.radio_value(&mut d.dock_right, false, "Обычное окно");
                    });
                });
                if d.dock_right {
                    row(ui, "Ширина панели", "Доля ширины экрана. В просмотре файла панель можно временно растянуть.", |ui| {
                        theme::slider(ui, &mut d.dock_width_pct, 20..=50, " %");
                    });
                    row(ui, "Экран", "Если мониторов несколько: язычок у правого края самого правого из них или на основном экране.", |ui| {
                        ui.vertical(|ui| {
                            ui.radio_value(&mut d.dock_screen, "right".to_string(), "Самый правый монитор");
                            ui.radio_value(&mut d.dock_screen, "primary".to_string(), "Основной экран");
                        });
                    });
                    row(ui, "Язычок", "Высота язычка у правого края: 0 % — вверху, 100 % — внизу.", |ui| {
                        theme::slider(ui, &mut d.tab_pos_pct, 5..=95, " %");
                    });
                    row(ui, "Автоскрытие", "Кликнул в другую программу — панель уезжает обратно.", |ui| {
                        ui.checkbox(&mut d.hide_on_blur, "Прятать панель");
                    });
                } else {
                    row(ui, "Поверх окон", "Окно Верстака не закрывается другими программами.", |ui| {
                        ui.checkbox(&mut d.always_on_top, "Всегда сверху");
                    });
                }
            }
            SetTab::Keys => {
                row(ui, "Показать панель", "Работает из любой программы. Повторное нажатие прячет.", |ui| {
                    hotkey_field(ui, "main", &mut d.hotkey);
                });
                row(ui, "История буфера", "Сразу открывает вкладку «Буфер».", |ui| {
                    hotkey_field(ui, "clip", &mut d.clip_hotkey);
                });
                row(
                    ui,
                    "Буфер обмена",
                    "Хранится только в памяти, до выхода из Верстака. Скопированные пароли тоже попадут туда — выключи, если не нужно.",
                    |ui| {
                        ui.checkbox(&mut d.clip_history, "Запоминать скопированный текст");
                    },
                );
                theme::section(ui, "Внутри Верстака");
                ui.add_space(4.0);
                crate::help::shortcuts(ui);
            }
            SetTab::Data => {
                let has_lock = !self.cfg.usb_lock.is_empty();
                row(
                    ui,
                    "Пароль Верстака",
                    "Без него нельзя выгрузить проекты на флешку через Верстак; им же шифруется архив. Это защита кнопки «Флешка» — саму папку проектов можно скопировать и Проводником, от этого спасает только пароль на вход в Windows.",
                    |ui| {
                        if has_lock {
                            ui.label(egui::RichText::new("задан").color(theme::green()));
                        } else {
                            ui.label(egui::RichText::new("не задан").color(theme::orange()));
                        }
                        if self.lock_form.is_none() {
                            if theme::ghost_button(ui, if has_lock { "Сменить…" } else { "Задать…" }).clicked() {
                                self.lock_form = Some(LockForm::new(has_lock));
                            }
                            if has_lock && theme::ghost_button(ui, "Убрать…").clicked() {
                                self.lock_form = Some(LockForm { remove: true, ..LockForm::new(true) });
                            }
                        }
                    },
                );
                if let Some(msg) = self.lock_form_ui(ui) {
                    self.notify(msg, false);
                }
                row(ui, "Флешка", "Перед переустановкой Windows: все проекты — в один архив с паролем, потом обратно.", |ui| {
                    if theme::ghost_button(ui, "Выгрузить на флешку…").clicked() {
                        *open_usb = Some(false);
                    }
                    if theme::ghost_button(ui, "Загрузить с флешки…").clicked() {
                        *open_usb = Some(true);
                    }
                });
                row(ui, "Копии правок", "Перед каждым сохранением правки прежняя версия файла копируется сюда. Сами не удаляются.", |ui| {
                    if theme::ghost_button(ui, "Открыть папку").clicked() {
                        let _ = std::fs::create_dir_all(crate::safe::backup_root());
                        let _ = actions::open_path(&crate::safe::backup_root());
                    }
                });
                row(ui, "Шаблоны", "Шаблоны новых проектов — файлы .toml: их можно править и добавлять свои.", |ui| {
                    if theme::ghost_button(ui, "Открыть папку").clicked() {
                        let _ = actions::open_path(&config::templates_dir());
                    }
                    if theme::ghost_button(ui, "Перечитать").clicked() {
                        self.reload_pending = true;
                    }
                });
                for e in &self.template_errors {
                    ui.colored_label(ui.visuals().warn_fg_color, egui::RichText::new(e).small());
                }
                row(ui, "Обновления", "Раз в день Верстак спрашивает GitHub, нет ли новой версии. Ставится только по кнопке.", |ui| {
                    ui.checkbox(&mut self.settings_draft.check_updates, "Проверять");
                    if theme::ghost_button(ui, "Проверить сейчас").clicked() {
                        self.update.check_now();
                    }
                });
                if let Some(s) = self.update.status_text() {
                    ui.label(egui::RichText::new(s).size(12.0).color(theme::text_2()));
                    ui.add_space(8.0);
                }
                row(ui, "Настройки и журнал", "", |ui| {
                    if theme::ghost_button(ui, "Открыть папку").clicked() {
                        let _ = actions::open_path(&config::app_dir());
                    }
                    if crate::crash_log_path().exists() && theme::ghost_button(ui, "Журнал ошибок").clicked() {
                        let _ = actions::open_path(&crate::crash_log_path());
                    }
                });
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    theme::logo(ui, false, false);
                    ui.label(egui::RichText::new(format!("Верстак {}", env!("CARGO_PKG_VERSION"))).font(theme::semi(13.0)));
                    if theme::ghost_button(ui, "Что умеет Верстак").clicked() {
                        self.help.show_features();
                    }
                    if theme::ghost_button(ui, "Знакомство").on_hover_text("Показать короткий тур ещё раз").clicked() {
                        self.help.start_tour();
                    }
                });
            }
        }
    }

    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut save = false;
        let mut quit = false;
        let mut open_usb: Option<bool> = None;
        let open = theme::dialog(ctx, "Настройки", 560.0, Some(600.0), |ui| {
            let names: Vec<&str> = SetTab::ALL.iter().map(|t| t.1).collect();
            let current = SetTab::ALL.iter().position(|t| t.0 == self.settings_tab).unwrap_or(0);
            let need: f32 = names.iter().map(|n| theme::button_width(ui, n) + 1.0).sum();
            if need < ui.available_width() {
                if let Some(i) = theme::segmented(ui, "tabs", &names, current) {
                    self.settings_tab = SetTab::ALL[i].0;
                }
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for (i, (t, name)) in SetTab::ALL.iter().enumerate() {
                        if theme::chip(ui, name, i == current).clicked() {
                            self.settings_tab = *t;
                        }
                    }
                });
            }
            ui.add_space(10.0);
            let body_h = (ui.available_height() - theme::BTN_H - 16.0).max(120.0);
            theme::scroll(ui, current, body_h, false, |ui| self.settings_page(ui, &mut open_usb));
            ui.horizontal(|ui| {
                save = theme::primary_button(ui, "Сохранить").clicked();
                if theme::ghost_button(ui, "Отмена").clicked() {
                    self.settings_open = false;
                }
                let label = if ui.available_width() < 170.0 { "Выйти" } else { "Выйти из Верстака" };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    quit = theme::danger_button(ui, label).on_hover_text("Полностью закрыть программу до следующего запуска (язычок исчезнет)").clicked();
                });
            });
        });
        if std::mem::take(&mut self.reload_pending) {
            self.reload_templates();
        }
        if let Some(restore) = open_usb {
            self.close_settings(ctx);
            self.usb.show(restore);
        }
        if quit {
            self.close_settings(ctx);
            self.quit();
            return;
        }
        if !open {
            self.settings_open = false;
        }
        if !self.settings_open && !save {
            self.close_settings(ctx);
            return;
        }
        if save {
            let root = PathBuf::from(self.settings_root_text.trim());
            if !root.is_dir() {
                if root.as_os_str().is_empty() || std::fs::create_dir_all(&root).is_err() {
                    self.settings_tab = SetTab::Main;
                    self.notify(format!("Не удалось создать папку проектов: {}", root.display()), true);
                    return;
                }
                self.notify(format!("Создал папку проектов: {}", root.display()), false);
            }
            self.settings_draft.projects_root = root;
            let old = self.cfg.clone();
            self.settings_draft.pinned = self.cfg.pinned.clone(); // закрепы меняются вне настроек
            self.settings_draft.sort = self.cfg.sort.clone();
            self.settings_draft.view = self.cfg.view.clone();
            self.settings_draft.template = self.cfg.template.clone();
            self.settings_draft.date_prefix = self.cfg.date_prefix;
            self.settings_draft.work_asked = self.cfg.work_asked;
            self.settings_draft.welcome_seen = self.cfg.welcome_seen;
            self.settings_draft.usb_lock = self.cfg.usb_lock.clone(); // меняется своей кнопкой
            self.cfg = self.settings_draft.clone();
            if self.settings_autostart_was != self.cfg.autostart {
                if let Err(e) = actions::set_autostart(self.cfg.autostart) {
                    self.notify(format!("Автозапуск: {e}"), true);
                }
            }
            if !self.cfg.clip_history {
                self.clips.clear(); // выключил историю — забываем и то, что уже было
            }
            match self.cfg.save() {
                Ok(()) => self.notify("Настройки сохранены", false),
                Err(e) => self.notify(format!("Не удалось сохранить настройки: {e}"), true),
            }
            self.close_settings(ctx);
            self.group_filter = None;
            self.apply_effect();
            if old.dock_right != self.cfg.dock_right
                || old.dock_width_pct != self.cfg.dock_width_pct
                || old.tab_pos_pct != self.cfg.tab_pos_pct
                || old.dock_screen != self.cfg.dock_screen
            {
                self.apply_mode(ctx);
                if self.cfg.dock_right {
                    // показать панель с новой шириной сразу
                    self.drawer_open(ctx);
                }
            } else {
                self.apply_window_level(ctx);
            }
            self.editor = actions::editor(&self.cfg.editor_cmd);
            self.find_works();
            if old.slicer != self.cfg.slicer {
                self.find_slicers();
            }
            if old.projects_root != self.cfg.projects_root || old.fresh_places != self.cfg.fresh_places {
                self.watch_folders();
                self.rescan();
            }
        }
    }

    /// Закрыть настройки без сохранения: вернуть цвет до предпросмотра и глобальные клавиши
    pub(super) fn close_settings(&mut self, ctx: &egui::Context) {
        self.settings_open = false;
        self.lock_form = None;
        ctx.data_mut(|d| d.remove::<String>(rec_id()));
        theme::set(&self.cfg.accent);
        theme::apply_visuals(ctx);
        self.register_hotkey();
    }
}

#[cfg(test)]
mod tests {
    use super::combo_text;
    use eframe::egui::{Key, Modifiers};
    use global_hotkey::hotkey::HotKey;

    #[test]
    fn recorded_combos_parse() {
        let ca = Modifiers { ctrl: true, alt: true, ..Default::default() };
        for (k, want) in [(Key::Space, "Ctrl+Alt+Space"), (Key::V, "Ctrl+Alt+V"), (Key::Num1, "Ctrl+Alt+1"), (Key::F5, "Ctrl+Alt+F5")] {
            let t = combo_text(k, ca).unwrap();
            assert_eq!(t, want);
            t.parse::<HotKey>().unwrap_or_else(|e| panic!("{t}: {e}"));
        }
        // одна буква без Ctrl/Alt — нельзя, F-клавиша — можно
        assert!(combo_text(Key::A, Modifiers::NONE).is_none());
        assert!(combo_text(Key::A, Modifiers::SHIFT).is_none());
        assert_eq!(combo_text(Key::F9, Modifiers::NONE).unwrap(), "F9");
        "F9".parse::<HotKey>().unwrap();
        "Ctrl+Shift+ArrowUp".parse::<HotKey>().unwrap();
    }
}
