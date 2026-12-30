mod references;

use crate::{
    features::edits::{Editor, Plane, Tool},
    shared::ui::*,
};
use eframe::egui::*;
use mapkit::{Cell, MAX_FIELDS, Marker, Result, Severity};

#[derive(Default)]
pub struct Inspector {
    key: String,
    filter: String,
    last: Option<u32>,
    show_report: bool,
    sort_by_name: bool,
    focus_filter: bool,
    current: usize,
    picker: references::Picker,
    back: Option<(u32, u32)>,
}
impl Inspector {
    pub fn find(&mut self) {
        self.focus_filter = true;
    }
    pub fn report(&mut self) {
        self.show_report = true;
    }
    pub fn return_to_source(&mut self, ed: &mut Editor) -> Option<Cell> {
        let (source, target) = self.back.take()?;
        if ed.selected != Some(target) {
            return None;
        }
        let cell = ed.map().marker(source)?.cell;
        ed.select(source);
        Some(cell)
    }
    pub fn show(&mut self, ui: &mut Ui, ed: &mut Editor) -> Result<Option<Cell>> {
        let mut focus = None;
        if self
            .back
            .is_some_and(|(_, target)| Some(target) != ed.selected)
        {
            self.back = None;
        }
        if self.last != ed.selected {
            self.key.clear();
            self.last = ed.selected;
        }
        let h = ui.available_height();
        let show_list = self.show_report && !ed.issues.is_empty();
        let bottom = if show_list {
            (h * 0.36)
                .clamp(125., 300.)
                .min(60. + ed.issues.len() as f32 * 70.)
        } else {
            57.
        };
        let upper = (h - bottom - 7.).max(60.);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), upper),
            Layout::top_down(Align::Min),
            |ui| -> Result<()> {
                if let Some(point) = ed.marker().cloned() {
                    ScrollArea::vertical()
                        .id_salt(("inspector", point.id))
                        .max_height(upper)
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.edit(ui, ed, point, &mut focus))
                        .inner?;
                } else {
                    self.summary(ui, ed, &mut focus);
                }
                Ok(())
            },
        )
        .inner?;
        let gap = h - ui.min_rect().height() - bottom;
        if gap > 0. {
            ui.add_space(gap);
        }
        self.checks(ui, ed, &mut focus);
        Ok(focus)
    }
    fn summary(&mut self, ui: &mut Ui, ed: &mut Editor, focus: &mut Option<Cell>) {
        let map = ed.map();
        caption(ui, "КАРТА");
        ui.add_space(3.);
        let w = map.width();
        let h = map.height();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{w} × {h}"))
                    .font(title(24.))
                    .color(TEXT),
            );
            small(ui, "клеток");
        });
        ui.label(
            RichText::new(format!("{} × {} px", w * 32, h * 32))
                .font(mono(13.))
                .color(MUTED),
        );
        ui.add_space(5.);
        let links = map
            .markers()
            .iter()
            .map(|m| m.fields.keys().filter(|k| k.starts_with("ref_")).count())
            .sum::<usize>();
        for (name, num) in [
            ("Клетки пола", ed.tile_count),
            ("Стены", ed.wall_count),
            ("Связи", links),
        ] {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 21.), Sense::hover());
            ui.painter()
                .text(r.left_center(), Align2::LEFT_CENTER, name, body(14.), MUTED);
            ui.painter().text(
                r.right_center(),
                Align2::RIGHT_CENTER,
                num.to_string(),
                mono(14.),
                TEXT,
            );
        }
        ui.add_space(4.);
        divider(ui);
        let point_count = map.markers().len();
        let mut reset = false;
        ui.horizontal(|ui| {
            caption(ui, &format!("ТОЧКИ  {point_count}"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Plus, "Поставить новую точку на карте", true).clicked()
                {
                    ed.set_plane(Plane::Points);
                    ed.set_tool(Tool::Brush);
                }
                if ui
                    .add(
                        Button::new(
                            RichText::new(if self.sort_by_name { "A-Z" } else { "ID" })
                                .font(mono(12.))
                                .color(MUTED),
                        )
                        .frame(false),
                    )
                    .on_hover_text(if self.sort_by_name {
                        "Упорядочить по номеру"
                    } else {
                        "Упорядочить по имени"
                    })
                    .clicked()
                {
                    self.sort_by_name = !self.sort_by_name;
                    reset = true;
                }
            });
        });
        let search = ui.add(
            TextEdit::singleline(&mut self.filter)
                .hint_text("Найти точку  Ctrl+F")
                .desired_width(f32::INFINITY)
                .char_limit(64)
                .margin(Margin::symmetric(9, 6)),
        );
        if self.focus_filter {
            search.request_focus();
            self.focus_filter = false;
        }
        if search.changed() || reset {
            self.current = 0;
            reset = true;
        }
        ui.add_space(2.);
        let filter = self.filter.to_lowercase();
        let mut points: Vec<_> = ed
            .map()
            .markers()
            .iter()
            .filter(|m| {
                m.name.to_lowercase().contains(&filter)
                    || m.class.to_lowercase().contains(&filter)
                    || m.fields
                        .get("label")
                        .is_some_and(|s| s.to_lowercase().contains(&filter))
            })
            .collect();
        if self.sort_by_name {
            points.sort_by_cached_key(|m| (m.name.to_ascii_lowercase(), m.id));
        } else {
            points.sort_by_key(|m| m.id)
        }
        self.current = self.current.min(points.len().saturating_sub(1));
        let mut keyboard = false;
        if search.has_focus() && !points.is_empty() {
            let last = points.len() - 1;
            if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                self.current = (self.current + 1).min(last);
                keyboard = true;
            }
            if ui.input(|i| i.key_pressed(Key::ArrowUp)) {
                self.current = self.current.saturating_sub(1);
                keyboard = true;
            }
        }
        if points.is_empty() {
            small(
                ui,
                if self.filter.is_empty() {
                    "Нажмите + и укажите клетку на карте"
                } else {
                    "Нет совпадений"
                },
            );
        }
        let mut jump = if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            points.get(self.current).map(|p| (p.id, p.cell))
        } else {
            None
        };
        let height = ui.available_height().max(20.);
        let mut list = ScrollArea::vertical()
            .id_salt("points")
            .max_height(height)
            .auto_shrink([false, false]);
        if reset || keyboard {
            let row_height = 33. + ui.spacing().item_spacing.y;
            let offset =
                (self.current as f32 * row_height - height * 0.5 + row_height * 0.5).max(0.);
            list = list.vertical_scroll_offset(offset);
        }
        list.show_rows(ui, 33., points.len(), |ui, range| {
            for index in range {
                let m = points[index];
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 33.), Sense::hover());
                let response = ui.interact(r, ui.scope_id().with(("select", m.id)), Sense::click());
                let p = ui.painter();
                if response.hovered() || (search.has_focus() && self.current == index) {
                    p.rect_filled(r, 4, HOVER);
                }
                describe(
                    ui,
                    &response,
                    &format!("{}  {}, {}", m.name, m.cell.x, m.cell.y),
                    None,
                );
                glyph(p, r.left_center() + vec2(12., 0.), Icon::Target, GOLD);
                p.text(
                    r.left_center() + vec2(30., 0.),
                    Align2::LEFT_CENTER,
                    short(&m.name, if r.width() < 218. { 12 } else { 15 }),
                    mono(14.),
                    TEXT,
                );
                p.text(
                    r.right_center() - vec2(7., 0.),
                    Align2::RIGHT_CENTER,
                    format!("{}, {}", m.cell.x, m.cell.y),
                    mono(12.),
                    DIM,
                );
                if response.clicked() {
                    jump = Some((m.id, m.cell))
                }
                response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(format!("{} / {}", m.name, m.class));
            }
        });
        if let Some((id, cell)) = jump {
            ed.select(id);
            *focus = Some(cell)
        }
    }
    fn edit(
        &mut self,
        ui: &mut Ui,
        ed: &mut Editor,
        mut mark: Marker,
        focus: &mut Option<Cell>,
    ) -> Result<()> {
        let mut follow = None;
        let mut choose = None;
        let mut go_back = false;
        if let Some((source, _)) = self.back
            && let Some(origin) = ed.map().marker(source)
        {
            let back = ui
                .button(format!("К точке {}", short(&origin.name, 15)))
                .on_hover_text("Вернуться к источнику ссылки   Alt+←");
            go_back = back.clicked();
        }
        let mut close = false;
        let mut remove = false;
        let mut changed = false;
        let mut commit = false;
        ui.horizontal(|ui| {
            caption(ui, &format!("ТОЧКА  #{}", mark.id));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = icon_button(ui, Icon::Close, "К списку точек", true).clicked();
                remove = icon_button(ui, Icon::Trash, "Удалить точку   Delete", true).clicked();
            });
        });
        for (key, value) in [("Имя", &mut mark.name), ("Класс", &mut mark.class)] {
            small(ui, key);
            let input = ui.add(
                TextEdit::singleline(value)
                    .font(mono(14.))
                    .id_salt((mark.id, key))
                    .char_limit(64)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(8, 6)),
            );
            changed |= input.changed();
            commit |= input.lost_focus();
        }
        ui.add_space(3.);
        small(ui, "Координаты клетки");
        ui.horizontal(|ui| {
            for (key, value, max) in [
                ("X", &mut mark.cell.x, ed.map().width() - 1),
                ("Y", &mut mark.cell.y, ed.map().height() - 1),
            ] {
                ui.label(RichText::new(key).font(mono(13.)).color(MUTED));
                let rsp = ui.add_sized(vec2(76., 28.), DragValue::new(value).range(0..=max));
                changed |= rsp.changed();
                commit |= rsp.drag_stopped() || rsp.lost_focus();
            }
        });
        let (x, y) = mark.cell.center();
        small(ui, &format!("Центр в пикселях  {x}, {y}"));
        divider(ui);
        caption(ui, "СТРОКОВЫЕ ПОЛЯ");
        let mut drop_key = None;
        ScrollArea::vertical()
            .id_salt(("fields", mark.id))
            .max_height(196.)
            .auto_shrink([false, true])
            .show_rows(ui, 58., mark.fields.len(), |ui, range| {
                for (key, value) in mark.fields.iter_mut().skip(range.start).take(range.len()) {
                    ui.push_id((mark.id, key), |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        let (r, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 25.), Sense::hover());
                        ui.painter().text(
                            r.left_center(),
                            Align2::LEFT_CENTER,
                            short(
                                key,
                                if key.starts_with("ref_") {
                                    if r.width() < 218. { 12 } else { 16 }
                                } else {
                                    22
                                },
                            ),
                            mono(13.),
                            if key.starts_with("ref_") { GOLD } else { MUTED },
                        );
                        let del = Rect::from_center_size(
                            r.right_center() - vec2(12., 0.),
                            vec2(24., 24.),
                        );
                        let rsp = ui.interact(del, ui.scope_id().with("drop"), Sense::click());
                        glyph(
                            ui.painter(),
                            del.center(),
                            Icon::Close,
                            if rsp.hovered() { BAD } else { DIM },
                        );
                        describe(ui, &rsp, &format!("Удалить поле {key}"), None);
                        if rsp.clicked() {
                            drop_key = Some(key.to_owned());
                        }
                        rsp.on_hover_text(format!("Удалить поле {key}"));
                        if key.starts_with("ref_") {
                            match references::actions(ui, r, ed.map(), key, value) {
                                Some(references::Action::Pick) => choose = Some(key.to_owned()),
                                Some(references::Action::Follow(id)) => follow = Some(id),
                                None => {}
                            }
                        }
                        let field = ui.add(
                            TextEdit::singleline(value)
                                .desired_width(f32::INFINITY)
                                .id_salt("value")
                                .char_limit(256)
                                .margin(Margin::symmetric(8, 6)),
                        );
                        changed |= field.changed();
                        commit |= field.lost_focus();
                        if key.starts_with("ref_")
                            && field.has_focus()
                            && ui.is_enabled()
                            && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::L))
                        {
                            choose = Some(key.to_owned())
                        }
                    });
                }
            });
        if let Some(key) = drop_key {
            mark.fields.remove(&key);
            changed = true;
            commit = true
        }
        if mark.fields.len() < MAX_FIELDS {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 38.).max(60.);
                let field = ui.add(
                    TextEdit::singleline(&mut self.key)
                        .hint_text("Имя нового поля")
                        .char_limit(64)
                        .desired_width(w - 14.)
                        .margin(Margin::symmetric(7, 6)),
                );
                let ok = !self.key.trim().is_empty() && !mark.fields.contains_key(self.key.trim());
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if (icon_button(ui, Icon::Plus, "Добавить строковое поле", ok).clicked() || enter)
                    && ok
                {
                    mark.fields.insert(self.key.trim().into(), String::new());
                    self.key.clear();
                    changed = true;
                    commit = true;
                }
            });
            if mark.fields.contains_key(self.key.trim()) {
                ui.colored_label(BAD, "Поле уже существует");
            }
            small(
                ui,
                "Для ссылки начните ключ с ref_. Выберите точку или впишите её имя.",
            );
        }
        if ui.is_enabled()
            && !ui.ctx().text_edit_focused()
            && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::L))
        {
            choose = mark.fields.keys().find(|k| k.starts_with("ref_")).cloned();
        }
        let owner = mark.id;
        if changed {
            ed.edit(mark)?
        }
        if commit || close || remove {
            ed.finish()
        }
        if close {
            ed.selected = None;
        }
        if remove {
            ed.delete();
        } else if let Some(key) = choose {
            ed.finish();
            self.picker.open(owner, key);
        } else if let Some(target) = follow {
            if owner != target {
                self.back = Some((owner, target));
            }
            ed.select(target);
            *focus = ed.marker().map(|m| m.cell);
        } else if go_back {
            *focus = self.return_to_source(ed);
        }
        Ok(())
    }
    fn checks(&mut self, ui: &mut Ui, ed: &mut Editor, focus: &mut Option<Cell>) {
        divider(ui);
        let empty = ed.issues.is_empty();
        let color = if empty {
            GREEN
        } else if ed.errors > 0 {
            BAD
        } else {
            GOLD
        };
        let (r, button) = ui.allocate_exact_size(
            vec2(ui.available_width(), 32.),
            if empty {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        if button.hovered() && !empty {
            ui.painter().rect_filled(r, 4, HOVER);
        }
        glyph(
            ui.painter(),
            r.left_center() + vec2(12., 0.),
            if empty { Icon::Check } else { Icon::Warn },
            color,
        );
        let summary = if empty {
            "Ошибок нет".to_owned()
        } else {
            format!("Замечаний  {}", ed.issues.len())
        };
        ui.painter().text(
            r.left_center() + vec2(31., 0.),
            Align2::LEFT_CENTER,
            summary,
            title(14.),
            color,
        );
        if !empty {
            glyph(
                ui.painter(),
                r.right_center() - vec2(13., 0.),
                if self.show_report {
                    Icon::Minus
                } else {
                    Icon::Chevron
                },
                MUTED,
            );
        }
        if !empty {
            describe(ui, &button, "Показать замечания", Some(self.show_report));
        }
        if button.clicked() {
            self.show_report = !self.show_report;
        }
        if !empty && self.show_report {
            let mut selected = None;
            ScrollArea::vertical()
                .id_salt("issues")
                .auto_shrink([false, true])
                .show_rows(ui, 64., ed.issues.len(), |ui, range| {
                    for index in range {
                        let issue = &ed.issues[index];
                        let (r, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 64.), Sense::hover());
                        let res = ui.interact(
                            r,
                            ui.scope_id().with((
                                issue.code,
                                issue.cell,
                                issue.marker,
                                &issue.message,
                            )),
                            Sense::click(),
                        );
                        let p = ui.painter();
                        p.rect_filled(r, 4, if res.hovered() { HOVER } else { INPUT });
                        describe(
                            ui,
                            &res,
                            &format!("{}  {}", issue.location(), issue.message),
                            None,
                        );
                        p.text(
                            r.left_top() + vec2(7., 5.),
                            Align2::LEFT_TOP,
                            issue.location(),
                            mono(12.),
                            if issue.severity == Severity::Error {
                                BAD
                            } else {
                                GOLD
                            },
                        );
                        let mut job = text::LayoutJob::simple(
                            short(&issue.message, 110),
                            body(13.),
                            TEXT,
                            r.width() - 14.,
                        );
                        job.wrap.max_rows = 2;
                        let galley = p.layout_job(job);
                        p.galley(r.left_top() + vec2(7., 23.), galley, TEXT);
                        if res.clicked() {
                            selected = Some((issue.marker, issue.cell, issue.layer))
                        }
                        res.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(format!("{}\n{}", issue.code, issue.message));
                    }
                });
            if let Some((mark, cell, layer)) = selected {
                if let Some(id) = mark {
                    ed.select(id)
                } else {
                    ed.set_plane(if layer == "floor" {
                        Plane::Floor
                    } else {
                        Plane::Walls
                    });
                    ed.set_tool(Tool::Brush);
                }
                *focus = cell;
            }
        }
    }
}
