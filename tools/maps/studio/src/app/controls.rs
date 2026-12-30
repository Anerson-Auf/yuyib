use super::*;

impl Studio {
    pub(super) fn header(&mut self, ui: &mut Ui, narrow: bool) {
        let ctx = ui.ctx().clone();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing = vec2(4., 0.);
            let (r, _) =
                ui.allocate_exact_size(vec2(if narrow { 135. } else { 175. }, 36.), Sense::hover());
            let switch = ui.interact(r, ui.scope_id().with("open-design"), Sense::click());
            describe(ui, &switch, "Интерфейс и анимация", None);
            if switch.hovered() {
                ui.painter().rect_filled(r, 5, HOVER);
            }
            if switch
                .on_hover_text("Интерфейс и анимация   Ctrl+Shift+D")
                .clicked()
            {
                self.open_design(&ctx, None);
            }
            let p = ui.painter();
            glyph(p, r.right_center() - vec2(12., 0.), Icon::Chevron, MUTED);
            mark(p, r.left_center() + vec2(16., 0.));
            p.text(
                r.left_center() + vec2(44., -1.),
                Align2::LEFT_CENTER,
                "YUYIB",
                title(18.),
                TEXT,
            );
            if !narrow {
                p.text(
                    r.left_center() + vec2(108., 0.),
                    Align2::LEFT_CENTER,
                    "MAPS",
                    mono(13.),
                    MUTED,
                );
            }
            bar_divider(ui);
            if button(ui, Icon::Plus, "Создать", 96., false, true)
                .on_hover_text("Новая карта   Ctrl+N")
                .clicked()
            {
                self.request(&ctx, Action::New)
            }
            if button(ui, Icon::Open, "Открыть", 101., false, true)
                .on_hover_text("Открыть TMX или просмотреть YPACK и YWORLD   Ctrl+O")
                .clicked()
            {
                self.choose(&ctx)
            }
            if button(ui, Icon::Save, "Сохранить", 114., false, true)
                .on_hover_text("Сохранить TMX   Ctrl+S")
                .clicked()
            {
                self.save(&ctx, false);
            }
            let copy = if narrow {
                icon_button(ui, Icon::Copy, "Сохранить в новый TMX   Ctrl+Shift+S", true)
            } else {
                button(ui, Icon::Copy, "Сохранить как", 139., false, true)
                    .on_hover_text("Сохранить в новый TMX   Ctrl+Shift+S")
            };
            if copy.clicked() {
                self.save(&ctx, true);
            }
            bar_divider(ui);
            if icon_button(ui, Icon::Undo, "Отменить   Ctrl+Z", self.ed.can_undo()).clicked()
            {
                self.ed.undo()
            }
            if icon_button(ui, Icon::Redo, "Повторить   Ctrl+Y", self.ed.can_redo()).clicked()
            {
                self.ed.redo()
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, Icon::Export, "Экспорт", 110., true, true)
                    .on_hover_text("PNG, JSON, GLB или ZIP   Ctrl+E")
                    .clicked()
                    && self.valid()
                {
                    self.popup = Some(Popup::Export)
                }
                ui.add_space(5.);
                if icon_button(ui, Icon::Help, "Помощь   F1", true).clicked() {
                    self.popup = Some(Popup::Help)
                }
                let drafts = if narrow {
                    icon_button(ui, Icon::History, "Черновики   Ctrl+Shift+R", true)
                } else {
                    button(ui, Icon::History, "Черновики", 118., false, true)
                        .on_hover_text("Восстановить локальную копию   Ctrl+Shift+R")
                };
                if drafts.clicked() {
                    self.open_drafts(false);
                }
                let hint = "Показать текущую карту в 2D и 3D без сохранения   F5";
                let preview = if ui.available_width() >= 103. {
                    button(ui, Icon::Play, "2D / 3D", 98., false, true).on_hover_text(hint)
                } else {
                    icon_button(ui, Icon::Play, hint, true)
                };
                if preview.clicked() {
                    self.preview_scene(&ctx);
                }
                let hint = "Редактировать этажи и переходы   Ctrl+Shift+L";
                let levels = if ui.available_width() >= 95. {
                    button(ui, Icon::Stairs, "Этажи", 92., false, true).on_hover_text(hint)
                } else {
                    icon_button(ui, Icon::Stairs, hint, true)
                };
                if levels.clicked() {
                    self.open_levels(&ctx, None);
                }
            });
        });
    }
    pub(super) fn navigation(&mut self, ui: &mut Ui) {
        if self.ed.tool == Tool::Region {
            self.region_commands(ui);
            return;
        }
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let width = ui.available_width();
            let name = self.name();
            let count = if width < 620. { 16 } else { 27 };
            let path = self.ed.doc.path().map_or_else(
                || "Сохраните в новую папку".into(),
                |p| p.display().to_string(),
            );
            ui.label(
                RichText::new(short(&name, count))
                    .font(title(14.))
                    .color(TEXT),
            )
            .on_hover_text(path.trim_start_matches(r"\\?\"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Fit, "Вписать карту   F", true).clicked() {
                    self.view.fit()
                }
                if icon_button(ui, Icon::Plus, "Приблизить", true).clicked() {
                    self.view.zoom(1.25)
                }
                if ui
                    .add_sized(
                        vec2(54., 27.),
                        Button::new(
                            RichText::new(format!("{:.0}%", self.view.scale * 100.))
                                .font(mono(13.)),
                        )
                        .frame(false),
                    )
                    .on_hover_text("Сбросить до 100%")
                    .clicked()
                {
                    self.view.zoom(1. / self.view.scale);
                }
                if icon_button(ui, Icon::Minus, "Отдалить", true).clicked() {
                    self.view.zoom(0.8)
                }
                bar_divider(ui);
                for (id, icon, label, active) in [
                    (0, Icon::Grid, "Сетка", &mut self.view.grid),
                    (1, Icon::Target, "Подписи", &mut self.view.labels),
                    (2, Icon::Eye, "Связи", &mut self.view.links),
                ] {
                    let w = if width >= 740. {
                        [72., 91., 75.][id]
                    } else {
                        30.
                    };
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 27.), Sense::click());
                    if resp.clicked() {
                        *active = !*active
                    }
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 4, HOVER);
                    }
                    let col = if *active { TEXT } else { DIM };
                    let at = r.left_center() + vec2(14., 0.);
                    glyph(ui.painter(), at, icon, if *active { GOLD } else { DIM });
                    if width >= 740. {
                        ui.painter().text(
                            at + vec2(14., 0.),
                            Align2::LEFT_CENTER,
                            label,
                            body(13.),
                            col,
                        );
                    }
                    describe(ui, &resp, label, Some(*active));
                    resp.on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(format!("{label}. Показать или скрыть"));
                }
            });
        });
    }
    pub(super) fn status(&mut self, ui: &mut Ui) {
        let now = ui.input(|i| i.time);
        if self.message.as_ref().is_some_and(|(_, until)| *until < now) {
            self.message = None;
        }
        ui.horizontal_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(118., 22.), Sense::hover());
            let coords = self.view.hover.map_or_else(
                || "X    -   Y    -".into(),
                |c| format!("X  {:>3}   Y  {:>3}", c.x, c.y),
            );
            ui.painter().text(
                r.left_center(),
                Align2::LEFT_CENTER,
                coords,
                mono(13.),
                MUTED,
            );
            bar_divider(ui);
            ui.label(
                RichText::new(format!("Слой   {}", self.ed.plane.title()))
                    .font(body(13.))
                    .color(TEXT),
            );
            bar_divider(ui);
            let advice = if !self.ed.visible[self.ed.plane.index()] {
                "Активный слой скрыт"
            } else if self.ed.plane == Plane::Points && self.ed.tool == Tool::Brush {
                "Щелчок ставит точку, правая кнопка удаляет её"
            } else if self.ed.tool == Tool::Select {
                "Потяните точку для переноса или выберите её в списке"
            } else if self.ed.tool == Tool::Fill {
                "Щелчок заполняет или очищает область"
            } else if self.ed.tool == Tool::Pan {
                "Тяните мышью, колесо меняет масштаб"
            } else {
                "ЛКМ рисует, ПКМ стирает, пробел двигает карту"
            };
            if let Some(reason) = &self.drafts.error {
                ui.label(
                    RichText::new("Ошибка черновика. Сохраните карту вручную")
                        .font(body(13.))
                        .color(BAD),
                )
                .on_hover_text(reason);
            } else if self.ed.pasting() && !self.ed.fits_paste() {
                ui.label(
                    RichText::new("За краем карты. Передвиньте область внутрь")
                        .font(body(13.))
                        .color(BAD),
                );
            } else if self.ed.pasting() {
                ui.label(
                    RichText::new("Стрелки для перемещения, Enter для вставки, Esc для отмены")
                        .font(body(13.))
                        .color(GREEN),
                );
            } else if let Some((msg, _)) = &self.message {
                ui.label(RichText::new(short(msg, 56)).font(body(13.)).color(GREEN));
            } else if self.ed.tool == Tool::Route {
                let (msg, blocked) = self.ed.route_hint();
                ui.label(RichText::new(msg).font(body(13.)).color(if blocked {
                    BAD
                } else {
                    GREEN
                }));
                ui.label(
                    RichText::new("Esc сбрасывает путь")
                        .font(body(13.))
                        .color(MUTED),
                );
            } else if self.ed.tool == Tool::Region && self.ed.visible[self.ed.plane.index()] {
                let tip = if self.ed.region().is_some() {
                    "Ctrl+C копирует, Ctrl+V показывает вставку"
                } else {
                    "Обведите клетки на активном слое"
                };
                ui.label(RichText::new(tip).font(body(13.)).color(MUTED));
            } else {
                ui.label(RichText::new(advice).font(body(13.)).color(MUTED));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (msg, color) = if self.needs_save() {
                    ("Есть изменения", GOLD)
                } else if self.ed.doc.path().is_some() {
                    ("Сохранено", MUTED)
                } else if self.sample {
                    ("Открыт пример", MUTED)
                } else {
                    ("Новая карта", MUTED)
                };
                ui.label(RichText::new(msg).font(body(13.)).color(color));
            });
        });
    }
    fn copy_tiles(&mut self, ctx: &Context) {
        match self.ed.copy_region() {
            Ok(()) => self.notify(ctx, "Область скопирована. Ctrl+V для вставки"),
            Err(e) => self.error(e),
        }
    }

    fn paste_tiles(&mut self, ctx: &Context) {
        self.message = None;
        if let Err(e) = self.ed.start_paste(self.view.hover) {
            self.notify(ctx, e);
        }
    }

    fn region_commands(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            if self.ed.pasting() {
                ui.label(
                    RichText::new("Вставить щелчком или Enter")
                        .color(MUTED)
                        .font(body(13.)),
                );
            } else {
                if ui
                    .add_enabled(self.ed.region().is_some(), Button::new("Копировать"))
                    .on_hover_text("Ctrl+C")
                    .clicked()
                {
                    self.copy_tiles(&ctx);
                }
                if ui
                    .add_enabled(self.ed.can_paste(), Button::new("Вставить"))
                    .on_hover_text("Ctrl+V")
                    .clicked()
                {
                    self.paste_tiles(&ctx);
                }
            }
            if ui
                .add_enabled(
                    self.ed.region().is_some(),
                    Button::new(if self.ed.pasting() {
                        "Отмена"
                    } else {
                        "Снять"
                    }),
                )
                .on_hover_text("Отменить выделение или вставку   Esc")
                .clicked()
            {
                self.ed.cancel();
                self.message = None;
            }
            if let Some(area) = self.ed.region() {
                ui.label(
                    RichText::new(format!(
                        "{} × {}   ({}, {})",
                        area.width, area.height, area.start.x, area.start.y
                    ))
                    .font(mono(13.))
                    .color(if self.ed.pasting() && !self.ed.fits_paste() {
                        BAD
                    } else {
                        TEXT
                    }),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Fit, "Вписать карту   F", true).clicked() {
                    self.view.fit()
                }
                ui.label(
                    RichText::new(format!("{:.0}%", self.view.scale * 100.))
                        .font(mono(13.))
                        .color(MUTED),
                );
            });
        });
    }

    pub(super) fn text_clipboard(ctx: &Context) {
        for (mods, key, action) in [
            (Modifiers::COMMAND, Key::C, ViewportCommand::RequestCopy),
            (Modifiers::COMMAND, Key::V, ViewportCommand::RequestPaste),
            (Modifiers::COMMAND, Key::X, ViewportCommand::RequestCut),
            (
                Modifiers::COMMAND,
                Key::Insert,
                ViewportCommand::RequestCopy,
            ),
            (Modifiers::SHIFT, Key::Insert, ViewportCommand::RequestPaste),
            (Modifiers::SHIFT, Key::Delete, ViewportCommand::RequestCut),
        ] {
            if ctx.input_mut(|i| i.consume_key(mods, key)) {
                ctx.send_viewport_cmd(action);
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn shortcuts(&mut self, ctx: &Context) {
        let key = |mods, k| ctx.input_mut(|i| i.consume_key(mods, k));
        let cmd = Modifiers::COMMAND;
        if key(cmd | Modifiers::SHIFT, Key::R) {
            self.open_drafts(false);
            return;
        }
        if key(cmd, Key::F) {
            self.ed.finish();
            self.ed.selected = None;
            self.inspector.find();
            return;
        }
        let none = Modifiers::NONE;
        if key(cmd | Modifiers::SHIFT, Key::S) {
            self.save(ctx, true);
            return;
        }
        if key(cmd, Key::S) {
            self.save(ctx, false);
            return;
        }
        if key(cmd, Key::O) {
            self.choose(ctx);
            return;
        }
        if key(cmd, Key::N) {
            self.request(ctx, Action::New);
            return;
        }
        if key(cmd, Key::E) {
            if self.valid() {
                self.popup = Some(Popup::Export)
            }
            return;
        }
        if key(none, Key::F1) {
            self.popup = Some(Popup::Help);
            return;
        }
        if ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    Event::Key {
                        key: Key::F5,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        }) && key(none, Key::F5)
        {
            self.preview_scene(ctx);
            return;
        }
        if ctx.text_edit_focused() {
            return;
        }
        if key(Modifiers::ALT, Key::ArrowLeft) {
            if let Some(cell) = self.inspector.return_to_source(&mut self.ed) {
                self.view.focus(self.ed.map(), cell);
            }
            return;
        }
        if key(cmd, Key::C) && self.ed.tool == Tool::Region && !self.ed.pasting() {
            self.copy_tiles(ctx);
            return;
        }
        if key(cmd, Key::V) {
            if self.ed.can_paste() || self.ed.tool == Tool::Region {
                self.paste_tiles(ctx);
            }
            return;
        }
        if self.ed.pasting() && key(none, Key::Enter) {
            self.ed.commit_paste();
            return;
        }
        if key(cmd | Modifiers::SHIFT, Key::T) {
            self.compose_tiles();
            return;
        }
        if key(cmd | Modifiers::SHIFT, Key::Z) || key(cmd, Key::Y) {
            self.ed.redo();
            return;
        }
        if key(cmd, Key::Z) {
            self.ed.undo();
            return;
        }
        if key(none, Key::F) {
            self.view.fit()
        }
        if key(none, Key::Escape) {
            self.message = None;
            self.ed.cancel()
        }
        if key(none, Key::Delete) {
            self.ed.delete()
        }
        for (k, t) in [
            (Key::B, Tool::Brush),
            (Key::V, Tool::Select),
            (Key::R, Tool::Rect),
            (Key::G, Tool::Fill),
            (Key::E, Tool::Erase),
            (Key::H, Tool::Pan),
            (Key::M, Tool::Region),
            (Key::P, Tool::Route),
        ] {
            if key(none, k) {
                self.ed.set_tool(t)
            }
        }
        for (k, plane) in [
            (Key::Num1, Plane::Floor),
            (Key::Num2, Plane::Walls),
            (Key::Num3, Plane::Points),
        ] {
            if key(none, k) {
                self.ed.set_plane(plane)
            }
        }
        for (k, dx, dy) in [
            (Key::ArrowUp, 0, -1),
            (Key::ArrowRight, 1, 0),
            (Key::ArrowDown, 0, 1),
            (Key::ArrowLeft, -1, 0),
        ] {
            if key(none, k)
                && let Err(e) = self.ed.move_by(dx, dy)
            {
                self.error(e)
            }
        }
    }
}
