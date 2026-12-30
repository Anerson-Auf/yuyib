use super::*;

fn pin(ui: &mut Ui, axis: &str, anchor: &mut Anchor) {
    ui.horizontal(|ui| {
        ui.label(axis);
        for (item, name, tip) in [
            (Anchor::Start, "Нач.", "Привязать к началу"),
            (Anchor::Center, "Центр", "Сохранить отступ от центра"),
            (Anchor::End, "Кон.", "Привязать к концу"),
            (Anchor::Stretch, "Оба", "Растянуть между сторонами"),
        ] {
            ui.spacing_mut().button_padding.x = 4.;
            ui.selectable_value(anchor, item, name).on_hover_text(tip);
        }
    });
}
fn color_field(ui: &mut Ui, title: &str, color: &mut [u8; 3]) {
    ui.horizontal(|ui| {
        ui.add_sized(vec2(68., 24.), Label::new(title));
        ui.color_edit_button_srgb(color);
        ui.label(
            RichText::new(format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]))
                .font(mono(12.))
                .color(MUTED),
        );
    });
}
fn number(ui: &mut Ui, label: &str, value: &mut u32, lower: u32, upper: u32) -> Response {
    ui.add_sized(
        vec2(90., 27.),
        DragValue::new(value)
            .prefix(format!("{label}  "))
            .update_while_editing(false)
            .range(lower..=upper),
    )
}
impl Interface {
    pub(super) fn resize_canvas(&mut self, size: Size, dragging: bool) {
        let doc = &mut self.doc.value;
        if dragging && self.resize_base.is_none() {
            self.resize_base = Some(doc.clone());
        }
        if size != Size::new(doc.width, doc.height) {
            // Clamp and round only once per gesture, even if the pointer reverses.
            if let Some(base) = &self.resize_base {
                doc.items.clone_from(&base.items);
                doc.width = base.width;
                doc.height = base.height;
            }
            let initial = Size::new(doc.width, doc.height);
            for item in &mut doc.items {
                item.reflow(initial, size).expect("bounded editor size");
            }
            doc.width = size.width;
            doc.height = size.height;
        }
        if !dragging {
            self.resize_base = None;
        }
    }

    pub fn check_name(&self) -> Result<()> {
        if self
            .selected
            .is_some_and(|i| self.doc.value.items[i].key != self.key_buffer.trim())
        {
            return Err("Задайте уникальный ключ из латинских букв, цифр или знаков . - _".into());
        }
        Ok(())
    }

    pub(super) fn inspector(&mut self, ui: &mut Ui) {
        let Some(i) = self.selected else {
            caption(ui, "ХОЛСТ");
            ui.add_space(10.);
            let mut size = Size::new(self.doc.value.width, self.doc.value.height);
            let dragging = ui
                .horizontal(|ui| {
                    let width = number(ui, "Ш", &mut size.width, 64, 8192);
                    let height = number(ui, "В", &mut size.height, 64, 8192);
                    width.dragged() || height.dragged()
                })
                .inner;
            self.resize_canvas(size, dragging);
            color_field(ui, "Фон", &mut self.doc.value.background);
            divider(ui);
            small(
                ui,
                "При смене размера элементы следуют выбранным привязкам. Для проверки другого размера без изменения файла нажмите «Проверить».",
            );
            return;
        };
        let count = self.doc.value.items.len();
        let compact = ui.available_height() < 560.;
        ui.horizontal(|ui| {
            caption(ui, "СВОЙСТВА");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Холст").clicked() {
                    self.select(None);
                }
            });
        });
        if self.selected.is_none() {
            return;
        }
        ScrollArea::vertical()
            .id_salt("props")
            .max_height((ui.available_height() - 53.).max(40.))
            .show(ui, |ui| {
                ui.add_space(5.);
                let doc = &mut self.doc.value;
                let it = &mut doc.items[i];
                ui.heading(tag(it.kind));
                ui.add_space(4.);
                small(ui, "Ключ события");
                let r = ui.add(
                    TextEdit::singleline(&mut self.key_buffer)
                        .id(self.field_scope.with("key"))
                        .font(mono(14.))
                        .desired_width(f32::INFINITY),
                );
                if r.changed() || r.lost_focus() {
                    let key = self.key_buffer.trim();
                    let mut candidate = self.doc.value.clone();
                    candidate.items[i].key = key.to_owned();
                    if candidate.validate().is_ok() {
                        self.doc.value = candidate;
                        if r.lost_focus() {
                            self.key_buffer = key.to_owned();
                        }
                        self.status.clear();
                    } else {
                        if r.lost_focus() {
                            self.key_buffer = self.doc.value.items[i].key.clone();
                        }
                        self.status =
                            "Нужен уникальный ключ из латинских букв, цифр или знаков . - _".into();
                    }
                }
                let doc = &mut self.doc.value;
                let it = &mut doc.items[i];
                if it.kind != Kind::Panel {
                    small(ui, "Подпись");
                    ui.add(
                        TextEdit::singleline(&mut it.text)
                            .id(self.field_scope.with("caption"))
                            .desired_width(f32::INFINITY),
                    );
                }
                if compact {
                    ui.spacing_mut().item_spacing.y = 2.;
                }
                divider(ui);
                caption(ui, "ГЕОМЕТРИЯ");
                ui.horizontal(|ui| {
                    number(ui, "X", &mut it.x, 0, doc.width - it.width);
                    number(ui, "Y", &mut it.y, 0, doc.height - it.height);
                });
                ui.horizontal(|ui| {
                    number(ui, "Ш", &mut it.width, 1, doc.width - it.x);
                    number(ui, "В", &mut it.height, 1, doc.height - it.y);
                });
                pin(ui, "X", &mut it.horizontal);
                pin(ui, "Y", &mut it.vertical);
                divider(ui);
                caption(ui, "ОФОРМЛЕНИЕ");
                if it.kind != Kind::Panel {
                    color_field(ui, "Текст", &mut it.ink);
                }
                let mut filled = it.fill.is_some();
                if it.kind != Kind::Panel && ui.checkbox(&mut filled, "Заливка").changed() {
                    it.fill = filled.then_some(PAPER);
                }
                if let Some(fill) = it.fill.as_mut() {
                    color_field(ui, "Фон", fill);
                }
                if matches!(it.kind, Kind::Button | Kind::Toggle | Kind::Checkbox) {
                    ui.horizontal(|ui| {
                        if matches!(it.kind, Kind::Toggle | Kind::Checkbox) {
                            ui.checkbox(&mut it.checked, "Выбрано");
                        }
                        ui.checkbox(&mut it.enabled, "Активно");
                    });
                }
            });
        divider(ui);
        ui.horizontal(|ui| {
            if ui.add_enabled(i + 1 < count, Button::new("Выше")).clicked() {
                self.doc.value.items.swap(i, i + 1);
                self.select(Some(i + 1));
            }
            if ui.add_enabled(i > 0, Button::new("Ниже")).clicked() {
                self.doc.value.items.swap(i, i - 1);
                self.select(Some(i - 1));
            }
            if icon_button(ui, Icon::Copy, "Дублировать   Ctrl+D", count < NODE_LIMIT).clicked()
            {
                self.duplicate()
            }
            if icon_button(ui, Icon::Trash, "Удалить   Delete", true).clicked() {
                self.remove()
            }
        });
    }
}
