//! Вкладки «Полка» и «Буфер».

use super::home::{group, title};
use super::*;
use crate::theme::{ic, plural};
use std::path::Path;
use std::time::SystemTime;

fn empty(ui: &mut egui::Ui, icon: &str, head: &str, text: &str) {
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new(icon).font(theme::icon_font(32.0)).color(theme::accent()));
        ui.add_space(6.0);
        ui.label(egui::RichText::new(head).font(theme::semi(16.0)));
        ui.set_max_width(360.0);
        theme::note(ui, text);
    });
}

/// Поля нового сниппета: ключ и текст
pub(super) const SNIPPET_FIELDS: [&str; 2] = ["snippet_key", "snippet_text"];

impl VerstakApp {
    pub(super) fn shelf_ui(&mut self, ui: &mut egui::Ui) {
        self.list(ui, "shelf", |this, ui, nav, acts| {
            let items = this.shelf.items.clone();
            if items.is_empty() {
                empty(
                    ui,
                    ic::PACKAGE,
                    "Полка пуста",
                    "Перетащи сюда файлы из Проводника, Telegram или браузера — прямо на язычок у края экрана. Отсюда их можно вытащить в любую программу или разложить по проектам.",
                );
                return;
            }
            title(ui, &plural(items.len(), "файл", "файла", "файлов"), |ui| {
                let m = theme::icon_button(ui, ic::MORE);
                egui::Popup::menu(&m).show(|ui| shelf_menu(ui, &items, acts));
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for (label, copy) in [("Переместить в проект", false), ("Копировать в проект", true)] {
                    let r = if copy { theme::ghost_button(ui, label) } else { theme::primary_button(ui, label) };
                    egui::Popup::menu(&r).show(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(egui::RichText::new("Файлы сами лягут в подходящие папки: фото — в «Фото»…").small().color(theme::text_2()));
                        egui::ScrollArea::vertical().max_height(320.0).min_scrolled_height(320.0).show(ui, |ui| {
                            // свежие проекты — первыми: чаще всего нужен один из них
                            for p in this.projects.iter().filter(|p| !p.rel.is_empty()) {
                                if theme::menu_item(ui, ic::FOLDER, &p.title()).on_hover_text(&p.rel).clicked() {
                                    acts.push(Act::ShelfTo(p.path.clone(), copy));
                                }
                            }
                        });
                    });
                }
                let print: Vec<PathBuf> = items.iter().filter(|p| crate::slicer::printable(p)).cloned().collect();
                if !print.is_empty() && !this.slicers.is_empty() {
                    let n = print.iter().map(|p| crate::kompas::part_key(p)).collect::<std::collections::HashSet<_>>().len();
                    let hint = format!("Открыть в {}: {}", this.slicers[0].name, plural(n, "деталь", "детали", "деталей"));
                    if theme::icon_text(ui, ic::PRINTER, "В слайсер").on_hover_text(hint).clicked() {
                        acts.push(Act::Slice(print, None));
                    }
                }
                if items.len() > 1 {
                    let r = theme::icon_text(ui, ic::OPEN, "Тянуть все").on_hover_text("Потяни эту кнопку мышкой в другую программу — перенесутся все файлы");
                    if ui.interact(r.rect, r.id.with("drag"), egui::Sense::drag()).drag_started() {
                        acts.push(Act::Drag(items.clone()));
                    }
                }
            });
            ui.add_space(4.0);
            group(ui, |ui| for p in &items {
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                let place = this.place(p.parent().unwrap_or(p));
                let thumb = this.thumbs.borrow_mut().get(p, None);
                let row = theme::Row {
                    kind: project::file_kind(&name).unwrap_or(if p.extension().is_none() { "Папка" } else { "Файл" }),
                    thumb: thumb.as_ref(),
                    title: &name,
                    sub: &place,
                    path: true,
                    height: 46.0,
                    ..Default::default()
                };
                let x = (ic::CLOSE, "Убрать с полки (файл остаётся на месте)", Act::Unshelf(p.clone()));
                this.file_line(ui, "shelf", row, &[p.clone()], Act::Preview(p.clone(), items.clone()), Some(x), false, nav, acts);
            });
        });
    }

    /// Перетаскивание файлов из Верстака в другую программу (Windows, через OLE)
    pub(super) fn start_drag_out(&mut self, paths: Vec<PathBuf>) {
        #[cfg(windows)]
        {
            let Some(w) = self.window else { return };
            // функция возвращается, когда файлы уже отпустили
            let r = drag::start_drag(&w, drag::DragItem::Files(paths), drag::Image::Raw(self.drag_icon.clone()), |_result, _pos| {}, drag::Options::default());
            self.dragged_at = Some(Instant::now());
            self.release_mouse = true;
            if let Err(e) = r {
                self.notify(format!("Не удалось начать перетаскивание: {e}"), true);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = paths;
            self.notify("Перетаскивание наружу работает в Windows", false);
        }
    }

    pub(super) fn shelf_to_project(&mut self, proj: &Path, copy: bool) {
        let mut done = 0;
        let mut errors = Vec::new();
        let mut copied_instead = 0;
        for f in self.shelf.items.clone() {
            match crate::shelf::put_into_project(&f, proj, copy) {
                Ok((_, moved)) => {
                    done += 1;
                    if !copy && !moved {
                        copied_instead += 1;
                    }
                    self.shelf.remove(&f);
                }
                Err(e) => errors.push(e),
            }
        }
        let name = proj.file_name().unwrap_or_default().to_string_lossy();
        let mut msg = format!("{} {} в «{name}»", if copy { "Скопировано:" } else { "Перемещено:" }, plural(done, "файл", "файла", "файлов"));
        if copied_instead > 0 {
            msg += &format!(" · с другого диска скопировано {copied_instead}, оригиналы на месте");
        }
        if !errors.is_empty() {
            msg += &format!("\nНе получилось: {}", errors.join("; "));
        }
        self.notify(msg, !errors.is_empty());
        self.rescan();
    }

    pub(super) fn copy_text(&mut self, text: &str) {
        let ok = self.clipboard.as_mut().map(|c| c.set_text(text.to_string()).is_ok()).unwrap_or(false);
        if ok {
            if self.cfg.clip_history {
                crate::shelf::clip_push(&mut self.clips, text);
            }
            self.notify("Скопировано — вставь Ctrl+V", false);
        } else {
            self.notify("Не удалось записать в буфер обмена", true);
        }
    }

    /// Вкладка «Буфер»: история копирования и сниппеты
    pub(super) fn clip_ui(&mut self, ui: &mut egui::Ui) {
        let (mut key, mut text) = (std::mem::take(&mut self.new_snip_key), std::mem::take(&mut self.new_snip_text));
        self.list(ui, "clip", |this, ui, nav, acts| {
            let q = this.search.trim().to_lowercase();
            let hit = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
            title(ui, "Заготовки", |_| {});
            let snippets: Vec<_> = this.snippets.items.iter().enumerate().filter(|(_, s)| hit(&s.key) || hit(&s.text)).collect();
            if !snippets.is_empty() {
                group(ui, |ui| for (i, sn) in snippets {
                    let line = crate::shelf::one_line(&sn.text, 120);
                    let row = theme::Row { kind: "Текст", title: &line, badges: &[(sn.key.clone(), false)], ..Default::default() };
                    this.text_line(ui, ("snip", i), row, &sn.text, Some(Act::DelSnippet(i)), nav, acts);
                });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let add_w = theme::button_width(ui, "Добавить") + 8.0;
                let [k, t] = SNIPPET_FIELDS.map(egui::Id::unique);
                let a = ui.add(egui::TextEdit::singleline(&mut key).id(k).hint_text(";ключ").desired_width(70.0));
                let b = ui.add(egui::TextEdit::singleline(&mut text).id(t).hint_text("Текст, который часто вставляешь").desired_width((ui.available_width() - add_w - 8.0).max(80.0)));
                let enter = |r: &egui::Response| r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let (next, done) = (enter(&a), enter(&b));
                if next {
                    b.request_focus();
                }
                let ready = !key.trim().is_empty() && !text.is_empty();
                if ui.add_enabled_ui(ready, |ui| theme::ghost_button(ui, "Добавить")).inner.clicked() || (done && ready) {
                    acts.push(Act::AddSnippet(std::mem::take(&mut key).trim().to_string(), std::mem::take(&mut text)));
                }
            });
            ui.add_space(6.0);
            title(ui, "История копирования", |_| {});
            let now = SystemTime::now();
            let clips: Vec<_> = this.clips.iter().enumerate().filter(|(_, c)| hit(&c.text)).collect();
            if !clips.is_empty() {
                group(ui, |ui| for (i, c) in clips {
                    let line = crate::shelf::one_line(&c.text, 160);
                    let kind = if c.text.starts_with("http") { "Ссылка" } else { "Строка" };
                    let row = theme::Row { kind, title: &line, right: &crate::fresh::ago(c.at.into(), now), ..Default::default() };
                    this.text_line(ui, ("clip", i), row, &c.text, None, nav, acts);
                });
            }
            if this.clips.is_empty() {
                let text = if this.cfg.clip_history {
                    "Скопируй что-нибудь (Ctrl+C) — появится здесь. Хранится, только пока Верстак запущен."
                } else {
                    "История выключена: Настройки → Клавиши → Буфер обмена."
                };
                theme::note(ui, text);
            }
        });
        // очередь могла забрать текст в «Добавить» — тогда поля уже пустые
        if self.new_snip_key.is_empty() && self.new_snip_text.is_empty() {
            (self.new_snip_key, self.new_snip_text) = (key, text);
        }
    }

    /// Строка с текстом: щелчок копирует
    #[allow(clippy::too_many_arguments)]
    fn text_line(&self, ui: &mut egui::Ui, id: (&str, usize), mut row: theme::Row, text: &str, del: Option<Act>, nav: &mut home::Nav, acts: &mut Vec<Act>) {
        row.selected = nav.item();
        row.height = 36.0;
        row.actions = if del.is_some() { 28.0 } else { 0.0 };
        let (r, spot) = theme::row(ui, id, &row);
        if let (Some(s), Some(del)) = (spot, del) {
            theme::row_actions(ui, &s, |ui| {
                if theme::icon_button(ui, ic::DELETE).on_hover_text("Удалить заготовку").clicked() {
                    acts.push(del);
                }
            });
        }
        let k = nav.keys(row.selected, r.rect);
        let r = r.on_hover_text(crate::shelf::one_line(text, 400));
        if r.clicked() || k.enter {
            acts.push(Act::CopyText(text.to_string()));
        }
    }
}

fn shelf_menu(ui: &mut egui::Ui, items: &[PathBuf], acts: &mut Vec<Act>) {
    ui.spacing_mut().item_spacing.y = 2.0;
    if theme::menu_item(ui, ic::COPY, "Копировать все файлы").on_hover_text("Вставь Ctrl+V в Telegram, письмо или Проводник").clicked() {
        acts.push(Act::CopyFiles(items.to_vec()));
    }
    if theme::menu_item(ui, ic::DELETE, "Очистить полку").on_hover_text("Файлы остаются на своих местах").clicked() {
        acts.push(Act::ShelfClear);
    }
    let mut all: Vec<crate::convert::Conv> = Vec::new();
    for c in items.iter().flat_map(|f| crate::convert::options_for(f)) {
        if !all.contains(&c) {
            all.push(c);
        }
    }
    if !all.is_empty() {
        ui.separator();
    }
    for c in all {
        let fit: Vec<PathBuf> = items.iter().filter(|f| crate::convert::options_for(f).contains(&c)).cloned().collect();
        if theme::menu_item(ui, ic::REFRESH, &format!("{}  ·  {}", c.label(), fit.len())).clicked() {
            // «Фото → один PDF» — одно задание на все фото, страницы PDF — по заданию на файл
            if c == crate::convert::Conv::PdfToPng {
                acts.extend(fit.into_iter().map(|f| Act::Convert(c.clone(), vec![f])));
            } else {
                acts.push(Act::Convert(c, fit));
            }
        }
    }
}
