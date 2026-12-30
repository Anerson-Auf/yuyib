mod canvas;
mod inspector;

use crate::{features::projects::Project, shared::ui::*};
use eframe::egui::*;
use mapkit::Result;
use yuyib_ui::{KeyboardInput, Size, UiInputState};
use yuyib_ui_layout::{Anchor, Item, Kind, Layout as Document, NODE_LIMIT};

const INK: [u8; 3] = [231, 236, 241];
const AQUA: [u8; 3] = [110, 220, 192];
const PAPER: [u8; 3] = [36, 48, 57];

fn tag(kind: Kind) -> &'static str {
    match kind {
        Kind::Panel => "Панель",
        Kind::Label => "Текст",
        Kind::Button => "Кнопка",
        Kind::Checkbox => "Флажок",
        Kind::Toggle => "Переключатель",
    }
}

fn sample() -> Document {
    Document::decode(include_bytes!("../../../../examples/panel.yui"))
        .expect("bundled control panel")
}

struct Drag {
    original: Item,
    origin: Pos2,
    resize: bool,
}
struct Preview {
    doc: Document,
    state: UiInputState,
    width: u32,
    result: String,
}

pub struct Interface {
    pub doc: Project<Document>,
    selected: Option<usize>,
    field_scope: Id,
    key_buffer: String,
    snap: bool,
    drag: Option<Drag>,
    resize_base: Option<Document>,
    preview: Option<Preview>,
    scroll_to_selection: bool,
    pub status: String,
}
impl Default for Interface {
    fn default() -> Self {
        Self::from(Project::new(sample()))
    }
}
impl Interface {
    #[cfg(test)]
    pub fn preview_result(&self) -> Option<&str> {
        self.preview.as_ref().map(|preview| preview.result.as_str())
    }

    pub fn from(doc: Project<Document>) -> Self {
        let mut this = Self {
            doc,
            selected: None,
            field_scope: Id::NULL,
            key_buffer: String::new(),
            snap: true,
            drag: None,
            resize_base: None,
            preview: None,
            scroll_to_selection: false,
            status: String::new(),
        };
        this.select(this.doc.value.items.len().checked_sub(1));
        this
    }
    pub fn reset_selection(&mut self) {
        self.preview = None;
        self.select(self.selected.filter(|i| *i < self.doc.value.items.len()));
    }
    fn select(&mut self, id: Option<usize>) {
        self.drag = None;
        self.resize_base = None;
        self.field_scope = super::new_field_scope();
        self.selected = id;
        self.key_buffer = id.map_or_else(String::new, |i| self.doc.value.items[i].key.clone());
        self.scroll_to_selection = true;
    }
    fn next_key(&self) -> String {
        (1..=NODE_LIMIT + 1)
            .map(|id| format!("item_{id}"))
            .find(|key| self.doc.value.items.iter().all(|it| it.key != *key))
            .unwrap()
    }
    fn add(&mut self, kind: Kind) {
        if self.doc.value.items.len() >= NODE_LIMIT {
            return;
        }
        let (w, h) = (self.doc.value.width, self.doc.value.height);
        let width = w.min(if kind == Kind::Button { 146 } else { 190 });
        let height = h.min(38);
        self.doc.value.items.push(Item {
            key: self.next_key(),
            kind,
            text: if kind == Kind::Panel {
                String::new()
            } else {
                tag(kind).into()
            },
            x: (w - width) / 2,
            y: (h - height) / 2,
            width,
            height,
            horizontal: Anchor::Start,
            vertical: Anchor::Start,
            enabled: true,
            checked: false,
            ink: if kind == Kind::Button {
                [11, 35, 34]
            } else {
                INK
            },
            fill: match kind {
                Kind::Panel => Some(PAPER),
                Kind::Button => Some(AQUA),
                _ => None,
            },
        });
        self.select(Some(self.doc.value.items.len() - 1));
    }
    fn duplicate(&mut self) {
        let Some(i) = self.selected else { return };
        if self.doc.value.items.len() >= NODE_LIMIT {
            return;
        }
        let mut item = self.doc.value.items[i].clone();
        item.key = self.next_key();
        item.x = (item.x + 12).min(self.doc.value.width - item.width);
        item.y = (item.y + 12).min(self.doc.value.height - item.height);
        self.doc.value.items.insert(i + 1, item);
        self.select(Some(i + 1));
    }
    fn remove(&mut self) {
        if let Some(i) = self.selected {
            self.doc.value.items.remove(i);
            self.select(self.doc.value.items.len().checked_sub(1).map(|n| i.min(n)));
        }
    }

    fn layers(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            caption(ui, "СЛОИ");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                small(
                    ui,
                    &format!("{} / {NODE_LIMIT}", self.doc.value.items.len()),
                );
            });
        });
        ui.add_space(6.);
        let w = ui.available_width();
        ui.add_enabled_ui(self.doc.value.items.len() < NODE_LIMIT, |ui| {
            for pair in [[Kind::Label, Kind::Button], [Kind::Panel, Kind::Checkbox]] {
                ui.horizontal(|ui| {
                    for kind in pair {
                        if ui
                            .add_sized(
                                vec2((w - 6.) * 0.5, 29.),
                                Button::new(format!("+ {}", tag(kind))),
                            )
                            .clicked()
                        {
                            self.add(kind);
                        }
                    }
                });
            }
            if ui
                .add_sized(vec2(w, 29.), Button::new("+ Переключатель"))
                .clicked()
            {
                self.add(Kind::Toggle);
            }
        });
        divider(ui);
        let len = self.doc.value.items.len();
        if len == 0 {
            small(ui, "Добавьте первый элемент сверху.");
            return;
        }
        let stride = 36. + ui.spacing().item_spacing.y;
        let mut list = ScrollArea::vertical()
            .id_salt("interface.layers")
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.scroll_to_selection)
            && let Some(i) = self.selected
        {
            list = list.vertical_scroll_offset(
                ((len - 1 - i) as f32 * stride - ui.available_height() / 2.).max(0.),
            );
        }
        list.show_rows(ui, 36., len, |ui, range| {
            for row in range {
                let i = len - row - 1;
                let item = &self.doc.value.items[i];
                let key = &item.key;
                let chosen = self.selected == Some(i);
                let label = if item.text.is_empty() {
                    tag(item.kind)
                } else {
                    &item.text
                };
                let resp = ui
                    .push_id(key, |ui| {
                        let (r, resp) = ui.allocate_exact_size(
                            vec2(ui.available_width() - 5., 36.),
                            Sense::click(),
                        );
                        if chosen || resp.hovered() {
                            ui.painter()
                                .rect_filled(r, 4, if chosen { TINT } else { HOVER });
                        }
                        let color = if chosen { GOLD } else { MUTED };
                        let icon = match item.kind {
                            Kind::Panel => Icon::Rect,
                            Kind::Label => Icon::Region,
                            Kind::Button => Icon::Target,
                            Kind::Checkbox => Icon::Check,
                            Kind::Toggle => Icon::Eye,
                        };
                        glyph(ui.painter(), r.left_center() + vec2(16., 0.), icon, color);
                        let p = ui.painter_at(r.shrink(2.));
                        p.text(
                            r.min + vec2(34., 1.),
                            Align2::LEFT_TOP,
                            short(label, 18),
                            title(13.),
                            if chosen { GOLD } else { TEXT },
                        );
                        p.text(
                            r.min + vec2(34., 19.),
                            Align2::LEFT_TOP,
                            short(key, 20),
                            mono(11.),
                            MUTED,
                        );
                        describe(ui, &resp, label, Some(chosen));
                        resp.on_hover_text(format!("{}   {}", tag(item.kind), key))
                    })
                    .inner;
                if resp.clicked() {
                    self.select(Some(i));
                    self.scroll_to_selection = false;
                }
            }
        });
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            if let Some(live) = &mut self.preview {
                caption(ui, "ШИРИНА");
                ui.add(
                    DragValue::new(&mut live.width)
                        .range(64..=8192)
                        .update_while_editing(false)
                        .suffix(" px"),
                );
                if ui.button("Сброс").clicked() {
                    live.width = self.doc.value.width;
                }
            } else {
                ui.checkbox(&mut self.snap, "Шаг 4 px");
                if ui.available_width() > 330. {
                    bar_divider(ui);
                    small(
                        ui,
                        &format!("{} × {}", self.doc.value.width, self.doc.value.height),
                    );
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let view = self.preview.is_some();
                if button(
                    ui,
                    if view { Icon::Brush } else { Icon::Eye },
                    if view {
                        "Изменить"
                    } else {
                        "Проверить"
                    },
                    126.,
                    true,
                    true,
                )
                .clicked()
                {
                    self.preview = if view {
                        None
                    } else {
                        Some(Preview {
                            doc: self.doc.value.clone(),
                            state: UiInputState::default(),
                            width: self.doc.value.width,
                            result: "Выберите элемент мышью или клавишей Tab".into(),
                        })
                    };
                    self.drag = None;
                    self.resize_base = None;
                }
            });
        });
    }

    // egui resolves Tab before layout and turns Enter into a click while
    // constructing each button. Claim preview keys before drawing the header.
    pub fn take_preview_keys(&self, ctx: &Context) -> Vec<KeyboardInput> {
        let mut keys = Vec::new();
        if self.preview.is_none() || ctx.text_edit_focused() {
            return keys;
        }
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } = event
                else {
                    return true;
                };
                let action = match key {
                    Key::Tab if modifiers.shift_only() => KeyboardInput::ShiftTab,
                    Key::Tab if !modifiers.any() => KeyboardInput::Tab,
                    Key::Enter if !modifiers.any() => KeyboardInput::Enter,
                    Key::Space if !modifiers.any() => KeyboardInput::Space,
                    _ => return true,
                };
                if !repeat || *key == Key::Tab {
                    keys.push(action);
                }
                false
            });
        });
        if !keys.is_empty() {
            ctx.memory_mut(|m| {
                m.move_focus(FocusDirection::None);
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        keys
    }

    pub fn show(&mut self, ui: &mut Ui, keys: &[KeyboardInput]) -> Result<()> {
        let ctx = ui.ctx().clone();
        let old = self.doc.value.clone();
        let narrow = ui.available_width() < 1150.;
        let mut result = Ok(());
        if ui.is_enabled()
            && self.preview.is_some()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.preview = None;
        }
        if self.preview.is_none() && !ctx.text_edit_focused() && ui.is_enabled() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D)) {
                self.duplicate()
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete)) {
                self.remove()
            }
            if let Some(i) = self.selected {
                let doc = &mut self.doc.value;
                let item = &mut doc.items[i];
                let step = if ctx.input(|i| i.modifiers.shift) {
                    8
                } else {
                    1
                };
                let (dx, dy) = ctx.input(|i| {
                    (
                        i32::from(i.key_pressed(Key::ArrowRight))
                            - i32::from(i.key_pressed(Key::ArrowLeft)),
                        i32::from(i.key_pressed(Key::ArrowDown))
                            - i32::from(i.key_pressed(Key::ArrowUp)),
                    )
                });
                item.x = item
                    .x
                    .saturating_add_signed(dx * step)
                    .min(doc.width - item.width);
                item.y = item
                    .y
                    .saturating_add_signed(dy * step)
                    .min(doc.height - item.height);
            }
        }
        Panel::left("interface.items")
            .exact_size(if narrow { 201. } else { 226. })
            .resizable(false)
            .frame(framed(PANEL, 12, 16))
            .show(ui, |ui| {
                ui.add_enabled_ui(self.preview.is_none(), |ui| self.layers(ui));
            });
        Panel::right("interface.inspect")
            .exact_size(if narrow { 245. } else { 273. })
            .resizable(false)
            .frame(framed(PANEL, 14, 16))
            .show(ui, |ui| {
                if let Some(live) = &self.preview {
                    caption(ui, "СОБЫТИЕ");
                    ui.add_space(8.);
                    ui.label(RichText::new(&live.result).font(mono(14.)).color(GREEN));
                    divider(ui);
                    small(ui, "Tab перемещает фокус. Enter и пробел активируют элемент. Esc вернёт к правке макета.");
                    ui.add_space(14.);
                    small(ui, "Изменения в режиме проверки временные.");
                } else {
                    self.inspector(ui);
                }
            });
        Panel::top("interface.tools")
            .exact_size(48.)
            .resizable(false)
            .frame(framed(BAR, 14, 0))
            .show(ui, |ui| self.toolbar(ui));
        CentralPanel::default()
            .frame(framed(CANVAS, 0, 0))
            .show(ui, |ui| {
                result = self.canvas(ui, keys);
            });
        if let Err(e) = self.doc.value.validate() {
            self.doc.value = old;
            self.reset_selection();
            return Err(e);
        }
        super::record_edit(&ctx, &mut self.doc, old);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_resize_uses_the_initial_extent_even_after_clipping() {
        let mut desk = Interface::default();
        desk.select(None);
        let doc = &mut desk.doc.value;
        doc.items[1].horizontal = Anchor::Center;
        let old = doc.clone();
        let size = |width| Size::new(width, old.height);
        desk.resize_canvas(size(64), true);
        assert_eq!(desk.doc.value.items[1].width, 64);
        for width in 65..=old.width + 2 {
            desk.resize_canvas(size(width), true);
        }
        desk.resize_canvas(size(old.width + 2), false);
        assert_eq!(desk.doc.value.items[1].x, old.items[1].x + 1);
        assert_eq!(desk.doc.value.items[1].width, old.items[1].width);
        assert!(desk.resize_base.is_none());
        desk.resize_canvas(size(old.width), false);
        assert_eq!(desk.doc.value, old);
    }

    #[test]
    fn preview_accepts_the_minimum_authoring_width() {
        let ctx = Context::default();
        let mut desk = Interface::default();
        desk.resize_canvas(Size::new(64, 344), false);
        desk.preview = Some(Preview {
            doc: desk.doc.value.clone(),
            state: UiInputState::default(),
            width: 64,
            result: String::new(),
        });
        for _ in 0..3 {
            ctx.run_ui(Default::default(), |ui| desk.toolbar(ui))
                .textures_delta
                .clear();
            assert_eq!(desk.preview.as_ref().unwrap().width, 64);
        }
    }
}
