use super::*;
use crate::{
    features::drafts::{Drafts, Entry},
    shared::storage::app_data,
};
use std::time::{Duration, SystemTime};

#[derive(Default)]
pub(super) struct Autosave {
    store: Option<Drafts>,
    next: f64,
    pub(super) restored: bool,
    pub(super) error: Option<String>,
}

impl Autosave {
    pub(super) fn finish(&mut self) {
        self.restored = false;
        self.next = 0.;
        if let Some(store) = &mut self.store {
            self.error = store.finish().err();
        }
    }
}

impl Studio {
    pub fn desktop_world(ctx: &Context, source: Option<PathBuf>) -> Self {
        let mut studio = Self::new(ctx, None);
        studio.configure_data(app_data(), false);
        studio.open_levels(ctx, source);
        studio
    }
    pub fn desktop(ctx: &Context, source: Option<PathBuf>) -> Self {
        if let Some(path) = source.as_deref()
            && (path == std::path::Path::new("--design")
                || path.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("ysprite")
                        || ext.eq_ignore_ascii_case("yui")
                        || ext.eq_ignore_ascii_case("png")
                }))
        {
            let mut studio = Self::new(ctx, None);
            studio.configure_data(app_data(), false);
            studio.open_design(
                ctx,
                (path != std::path::Path::new("--design")).then(|| path.to_owned()),
            );
            return studio;
        }
        if let Some(path) = source.as_deref().filter(|p| Self::preview_only(p)) {
            let mut studio = Self::new(ctx, None);
            studio.configure_data(app_data(), false);
            studio.open_preview(ctx, path);
            return studio;
        }
        let prompt = source.is_none();
        let mut studio = Self::new(ctx, source);
        studio.configure_data(app_data(), prompt);
        studio
    }

    pub(super) fn configure_data(&mut self, root: Option<PathBuf>, prompt: bool) {
        if let Some(path) = root {
            self.drafts.store = Some(Drafts::new(path.join("Drafts")));
            if prompt && self.popup.is_none() {
                self.open_drafts(true);
            }
        } else {
            self.drafts.error = Some("Не найдена локальная папка данных приложения".into());
        }
    }

    pub(super) fn needs_save(&self) -> bool {
        self.ed.doc.changed() || (!self.sample && self.ed.doc.path().is_none())
    }

    pub(super) fn sync_draft(&mut self, ctx: &Context) {
        if self.closing {
            return;
        }
        let dirty = self.ed.doc.changed();
        let new_plan = !self.sample && self.ed.doc.path().is_none() && !self.drafts.restored;
        let Some(store) = &mut self.drafts.store else {
            return;
        };
        if !dirty && !new_plan {
            if let Err(why) = store.finish() {
                self.drafts.error = Some(why);
            }
            return;
        }
        if store.current(self.ed.map()) {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now < self.drafts.next
            && (self.drafts.error.is_some() || self.ed.drawing() || ctx.text_edit_focused())
        {
            ctx.request_repaint_after(Duration::from_secs_f64(self.drafts.next - now));
            return;
        }
        let label = self
            .ed
            .doc
            .path()
            .map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_string())
            .unwrap_or_else(|| {
                let name = if self.sample {
                    "Пример"
                } else if self.drafts.restored {
                    "Восстановленная копия"
                } else {
                    "Новая карта"
                };
                format!(
                    "{name}  {} × {}",
                    self.ed.map().width(),
                    self.ed.map().height()
                )
            });
        self.drafts.error = store.write(&label, self.ed.map()).err();
        self.drafts.next = now
            + if self.drafts.error.is_some() {
                10.
            } else {
                0.75
            };
        if self.drafts.error.is_some() {
            ctx.request_repaint_after(Duration::from_secs(10));
        }
        ctx.request_repaint();
    }

    pub(super) fn open_drafts(&mut self, automatic: bool) {
        self.ed.finish();
        let list = self
            .drafts
            .store
            .as_ref()
            .ok_or_else(|| "Нет локальной папки данных приложения".to_owned())
            .and_then(Drafts::list);
        match list {
            Ok(items) if !items.is_empty() || !automatic => {
                self.popup = Some(Popup::Drafts(Box::new(Browser::new(items))));
            }
            Ok(_) => {}
            Err(reason) if automatic => self.drafts.error = Some(reason),
            Err(reason) => self.error(reason),
        }
    }
}

pub(super) struct Browser {
    entries: Vec<Entry>,
    cursor: usize,
    error: Option<String>,
}

fn ago(time: SystemTime) -> String {
    let sec = time.elapsed().unwrap_or_default().as_secs();
    match sec {
        0..60 => "Сейчас".into(),
        60..3600 => format!("{} мин назад", sec / 60),
        3600..86400 => format!("{} ч назад", sec / 3600),
        _ => format!("{} дн назад", sec / 86400),
    }
}

impl Browser {
    fn new(entries: Vec<Entry>) -> Self {
        let cursor = entries
            .iter()
            .position(|e| e.problem.is_none())
            .unwrap_or_default();
        Self {
            entries,
            cursor,
            error: None,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, studio: &mut Studio) -> bool {
        ui.set_width(492.);
        ui.heading("Локальные черновики");
        if self.entries.is_empty() {
            ui.label("Нет черновиков для восстановления.");
            small(
                ui,
                "Копии из работающих окон сюда не попадают. Редактор хранит их в локальной папке приложения.",
            );
            return dialogs::primary(ui, "Закрыть");
        }
        small(
            ui,
            "Выберите версию. Она откроется как новая карта без имени. Исходные TMX и PNG останутся на месте.",
        );
        let key = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let prev = self.cursor;
        if key(Key::ArrowUp) {
            self.cursor = self.cursor.saturating_sub(1);
        }
        if key(Key::ArrowDown) {
            self.cursor = (self.cursor + 1).min(self.entries.len() - 1);
        }
        if key(Key::Home) {
            self.cursor = 0;
        }
        if key(Key::End) {
            self.cursor = self.entries.len() - 1;
        }
        if prev != self.cursor {
            self.error = None;
        }
        let enter = key(Key::Enter);
        let height = (ui.ctx().content_rect().height() - 284.).clamp(120., 370.);
        let mut area = ScrollArea::vertical()
            .id_salt("drafts")
            .max_height(height)
            .auto_shrink([false, true]);
        if prev != self.cursor {
            area = area.vertical_scroll_offset(
                ((self.cursor as f32 + 0.5) * (54. + ui.spacing().item_spacing.y) - height * 0.5)
                    .max(0.),
            );
        }
        area.show_rows(ui, 54., self.entries.len(), |ui, range| {
            for n in range {
                let item = &self.entries[n];
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 54.), Sense::hover());
                let response =
                    ui.interact(r, ui.scope_id().with(("draft", &item.path)), Sense::click());
                let selected = n == self.cursor;
                let p = ui.painter();
                p.rect_filled(
                    r,
                    5,
                    if selected {
                        TINT
                    } else if response.hovered() {
                        HOVER
                    } else {
                        INPUT
                    },
                );
                let label = item.label.as_str();
                let (folder, name) = label.rsplit_once(['\\', '/']).unwrap_or(("", label));
                let fg = if item.problem.is_some() {
                    BAD
                } else if selected {
                    GOLD
                } else {
                    TEXT
                };
                p.text(
                    r.left_top() + vec2(12., 7.),
                    Align2::LEFT_TOP,
                    short(name, 32),
                    title(14.),
                    fg,
                );
                p.text(
                    r.right_top() + vec2(-10., 8.),
                    Align2::RIGHT_TOP,
                    ago(item.modified),
                    body(12.),
                    MUTED,
                );
                let detail = if item.problem.is_some() {
                    "Не удалось прочитать заголовок"
                } else if folder.is_empty() {
                    "Без исходного файла"
                } else {
                    folder
                };
                let detail = if detail.chars().count() > 56 {
                    format!(
                        "…{}",
                        detail
                            .chars()
                            .skip(detail.chars().count() - 55)
                            .collect::<String>()
                    )
                } else {
                    detail.to_string()
                };
                let box_area = Rect::from_min_max(r.min + vec2(12., 26.), r.max - vec2(10., 2.));
                p.with_clip_rect(p.clip_rect().intersect(box_area)).text(
                    box_area.left_center(),
                    Align2::LEFT_CENTER,
                    detail,
                    body(13.),
                    MUTED,
                );
                describe(ui, &response, label, Some(selected));
                if response.clicked() {
                    self.cursor = n;
                    self.error = None;
                }
                response
                    .on_hover_text(label)
                    .on_hover_cursor(CursorIcon::PointingHand);
            }
        });
        let chosen = &self.entries[self.cursor];
        if let Some(why) = self.error.as_ref().or(chosen.problem.as_ref()) {
            ui.colored_label(BAD, why);
        } else {
            small(
                ui,
                "Стрелки для выбора, Enter для открытия. Esc оставит все копии на месте.",
            );
        }
        ui.horizontal(|ui| {
            let enabled = chosen.problem.is_none();
            let open = ui
                .add_enabled_ui(enabled, |ui| dialogs::primary(ui, "Открыть копию"))
                .inner;
            if enabled && (open || enter) {
                match chosen.read() {
                    Ok(map) => {
                        studio.request(ui.ctx(), Action::Recover(Box::new(map)));
                        return true;
                    }
                    Err(why) => self.error = Some(why),
                }
            }
            ui.button("Позже").clicked()
        })
        .inner
    }
}
