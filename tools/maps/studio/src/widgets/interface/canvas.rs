use super::*;
use yuyib_ui::{
    self as native, KeyboardInput, PointerInput, UiAction, UiLayout, UiResponse, UiTree,
};
use yuyib_ui_render::extract_draw_list_with_input;

#[derive(Clone, Copy)]
struct Transform {
    view: Rect,
    scale: f32,
}
impl Transform {
    fn new(surface: Rect, size: Size) -> Self {
        let design = vec2(size.width as f32, size.height as f32);
        let room = (surface.size() - vec2(60., 80.)).max(vec2(1., 1.));
        let scale = (room.x / design.x).min(room.y / design.y).min(1.6);
        Self {
            view: Rect::from_center_size(surface.center(), design * scale),
            scale,
        }
    }
    fn rect(self, b: native::Rect) -> Rect {
        Rect::from_min_size(
            self.view.min + vec2(b.origin.x as f32, b.origin.y as f32) * self.scale,
            vec2(b.size.width as f32, b.size.height as f32) * self.scale,
        )
    }
    fn point(self, pos: Pos2) -> native::Point {
        let p = (pos - self.view.min) / self.scale;
        native::Point::new(p.x.floor() as i32, p.y.floor() as i32)
    }
}

impl Preview {
    fn emit(&mut self, resp: UiResponse) {
        for action in resp.actions() {
            match *action {
                UiAction::Activated(id) | UiAction::Clicked(id) | UiAction::Focused(id) => {
                    if let Some(item) = self.doc.item(id) {
                        self.result = format!(
                            "{}   {}",
                            if matches!(action, UiAction::Focused(_)) {
                                "Фокус"
                            } else {
                                "Нажатие"
                            },
                            item.key
                        );
                    }
                }
                UiAction::Toggled(id, value) => {
                    if let Some(item) = self.doc.items.iter_mut().find(|it| it.id() == id) {
                        item.checked = value;
                        self.result =
                            format!("{}   {}", item.key, if value { "Вкл" } else { "Выкл" });
                    }
                }
                _ => {}
            }
        }
    }
    fn interact(
        &mut self,
        ui: &Ui,
        tree: &UiTree,
        layout: &UiLayout,
        view: Transform,
    ) -> Result<()> {
        if !ui.is_enabled() {
            return Ok(());
        }
        let (point, down, up, tab, enter, space, shift) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.key_pressed(Key::Tab),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Space),
                i.modifiers.shift,
            )
        });
        let loc = point
            .filter(|p| view.view.contains(*p))
            .map_or(native::Point::new(-1, -1), |p| view.point(p));
        for (active, event) in [
            (true, PointerInput::Move(loc)),
            (down && loc.x >= 0, PointerInput::PrimaryDown(loc)),
            (up, PointerInput::PrimaryUp(loc)),
        ] {
            if active {
                let response = native::handle_input(tree, layout, &mut self.state, event)
                    .map_err(|e| e.to_string())?;
                self.emit(response);
            }
        }
        if !ui.ctx().text_edit_focused() {
            for (active, key) in [
                (
                    tab,
                    if shift {
                        KeyboardInput::ShiftTab
                    } else {
                        KeyboardInput::Tab
                    },
                ),
                (enter, KeyboardInput::Enter),
                (space, KeyboardInput::Space),
            ] {
                if active {
                    let response =
                        native::handle_keyboard_input(tree, layout, &mut self.state, key)
                            .map_err(|e| e.to_string())?;
                    self.emit(response);
                }
            }
        }
        Ok(())
    }
}

fn paint(
    ui: &Ui,
    doc: &Document,
    tree: &UiTree,
    layout: &UiLayout,
    input: &UiInputState,
    view: Transform,
) -> Result<()> {
    let draws = extract_draw_list_with_input(
        tree.root(),
        layout,
        Default::default(),
        input,
        Default::default(),
        Default::default(),
    )
    .map_err(|e| e.to_string())?;
    let painter = ui.painter_at(view.view);
    for draw in draws.rectangles() {
        let c = draw.color;
        painter.rect_filled(
            view.rect(draw.bounds),
            0,
            Color32::from_rgba_unmultiplied(c.red, c.green, c.blue, c.alpha),
        );
    }
    for item in &doc.items {
        let Some(bounds) = layout.bounds(item.id()) else {
            continue;
        };
        if item.kind == Kind::Panel {
            continue;
        }
        let [r, g, b] = item.ink;
        let rect = view.rect(bounds);
        let inset = if item.fill.is_some() || item.kind == Kind::Button {
            8.
        } else {
            0.
        };
        let pos = rect.min + vec2(inset, inset) * view.scale;
        painter.with_clip_rect(rect).text(
            pos,
            Align2::LEFT_TOP,
            item.caption(),
            body((16. * view.scale).max(1.)),
            Color32::from_rgb(r, g, b),
        );
    }
    Ok(())
}

impl Interface {
    fn edit_pointer(&mut self, ui: &Ui, resp: &Response, layout: &UiLayout, view: Transform) {
        if !ui.is_enabled() {
            return;
        }
        let (pos, start, down, pressed, shift) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.press_origin(),
                i.pointer.primary_down(),
                i.pointer.primary_pressed(),
                i.modifiers.shift,
            )
        });
        let Some(pos) = pos else {
            self.drag = None;
            return;
        };
        let chosen = self
            .selected
            .and_then(|i| layout.bounds(self.doc.value.items[i].id()))
            .map(|b| view.rect(b));
        let resizing = chosen.is_some_and(|r| r.max.distance(pos) < 11.);
        if resizing && resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
        }
        if pressed && resp.contains_pointer() {
            let origin = start.unwrap_or(pos);
            let hit = if resizing {
                self.selected
            } else {
                self.doc.value.items.iter().rposition(|it| {
                    layout
                        .bounds(it.id())
                        .is_some_and(|r| r.contains(view.point(origin)))
                })
            };
            self.select(hit);
            self.drag = hit.map(|idx| Drag {
                original: self.doc.value.items[idx].clone(),
                origin,
                resize: resizing,
            });
        }
        if let (Some(drag), Some(idx)) = (&self.drag, self.selected) {
            let delta = (pos - drag.origin) / view.scale;
            if delta.length() > 0.25 {
                let doc = &mut self.doc.value;
                let item = &mut doc.items[idx];
                let move_by = |value: u32, change: f32, max: u32| {
                    let step = if self.snap && !shift { 4. } else { 1. };
                    (((value as f32 + change) / step).round() * step).clamp(0., max as f32) as u32
                };
                if drag.resize {
                    item.width = move_by(drag.original.width, delta.x, doc.width - item.x).max(1);
                    item.height =
                        move_by(drag.original.height, delta.y, doc.height - item.y).max(1);
                } else {
                    item.x = move_by(drag.original.x, delta.x, doc.width - item.width);
                    item.y = move_by(drag.original.y, delta.y, doc.height - item.height);
                }
            }
        }
        if !down {
            self.drag = None;
        }
    }
    pub(super) fn canvas(&mut self, ui: &mut Ui) -> Result<()> {
        let (outer, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let size = Size::new(
            self.preview
                .as_ref()
                .map_or(self.doc.value.width, |p| p.width),
            self.doc.value.height,
        );
        let view = Transform::new(outer, size);
        let p = ui.painter_at(outer);
        for n in 0..(outer.width() / 24.) as usize {
            p.vline(
                outer.left() + 24. * n as f32,
                outer.y_range(),
                Stroke::new(1., Color32::from_rgb(25, 30, 37)),
            );
        }
        for n in 0..(outer.height() / 24.) as usize {
            p.hline(
                outer.x_range(),
                outer.top() + 24. * n as f32,
                Stroke::new(1., Color32::from_rgb(25, 30, 37)),
            );
        }
        let info = if self.preview.is_some() {
            "ПРОВЕРКА"
        } else {
            "МАКЕТ"
        };
        p.text(
            view.view.min - vec2(0., 10.),
            Align2::LEFT_BOTTOM,
            format!("{info}   {} × {}", size.width, size.height),
            mono(12.),
            MUTED,
        );
        p.rect_stroke(
            view.view.expand(1.),
            0,
            Stroke::new(1., HOVER),
            StrokeKind::Inside,
        );
        let doc = self
            .preview
            .as_ref()
            .map_or(&self.doc.value, |preview| &preview.doc);
        let tree = doc.tree(size)?;
        let layout = native::layout(&tree, size).map_err(|e| e.to_string())?;
        if let Some(live) = &mut self.preview {
            live.interact(ui, &tree, &layout, view)?;
            paint(ui, &live.doc, &tree, &layout, &live.state, view)?;
        } else {
            self.edit_pointer(ui, &resp, &layout, view);
            paint(
                ui,
                &self.doc.value,
                &tree,
                &layout,
                &UiInputState::default(),
                view,
            )?;
            if let Some(i) = self.selected {
                let item = &self.doc.value.items[i];
                if let Some(bounds) = layout.bounds(item.id()) {
                    let r = view.rect(bounds);
                    p.rect_stroke(r.expand(1.), 0, Stroke::new(1.5, GOLD), StrokeKind::Outside);
                    p.rect_filled(Rect::from_center_size(r.max, vec2(9., 9.)), 1, GOLD);
                }
            }
        }
        Ok(())
    }
}
