use super::super::tests::Harness;
use super::*;
use eframe::egui::Event as Input;
use mapkit::{
    Cell, Document, Layer, Map,
    world::{Address, MAX_PORTALS, Portal, WorldError},
};

impl Desk {
    pub(in crate::app) fn inspect_closure(&mut self) {
        self.inspect_upper_floor([13, 5]);
        self.session
            .as_mut()
            .unwrap()
            .toggle_obstacle([6, 5])
            .unwrap();
    }

    pub(in crate::app) fn inspect_upper_floor(&mut self, goal: [u32; 2]) {
        let session = self.session.as_mut().unwrap();
        session.switch(1);
        session.change_tool(Tool::Reach);
        session.click(goal).unwrap();
    }
}

impl Harness {
    fn open_world(&mut self, size: Vec2, path: &Path) {
        self.size = size;
        self.studio.open_levels(&self.ctx, Some(path.to_owned()));
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn desk(&self) -> &Desk {
        let desk = self.studio.levels.as_deref().unwrap();
        assert_eq!(desk.error, None);
        desk
    }

    fn session(&self) -> &Session {
        self.desk().session.as_ref().unwrap()
    }

    fn cell_pos(&self, x: u32, y: u32) -> Pos2 {
        let [w, h] = self.session().active().grid();
        let rect = self.desk().workspace.bounds();
        let pos = rect.min
            + vec2(
                (x as f32 + 0.5) * rect.width() / w as f32,
                (y as f32 + 0.5) * rect.height() / h as f32,
            );
        assert!(Rect::from_min_size(Pos2::ZERO, self.size).contains(pos));
        pos
    }

    fn choose_cell(&mut self, x: u32, y: u32) {
        self.click(self.cell_pos(x, y));
    }

    fn choose_label(&mut self, name: &str) {
        let pos = self.text_center(name);
        assert!(Rect::from_min_size(Pos2::ZERO, self.size).contains(pos));
        self.click(pos);
    }

    fn tap(&mut self, key: Key) {
        self.frame(
            [true, false]
                .into_iter()
                .map(|pressed| Input::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .collect(),
        );
        self.frame(vec![]);
    }
}

#[test]
fn edit_links_by_clicks_and_leave_without_losing_the_map() {
    for size in [vec2(1000., 650.), vec2(1360., 864.)] {
        let mut h = Harness::new();
        let original = h.studio.ed.map().clone();
        h.open_world(size, Path::new("../examples/levels.yworld"));
        assert_eq!(h.session().doc.plan().unwrap().steps(), Some(35));
        h.key(Key::E, Modifiers::NONE);
        h.choose_cell(21, 14);
        assert!(matches!(h.session().doc.plan(), Err(WorldError::NoPath)));
        h.key(Key::Z, Modifiers::COMMAND);
        assert!(!h.desk().dirty());
        h.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(h.session().world().portals.len(), 1);
        h.key(Key::D, Modifiers::NONE);
        h.choose_cell(21, 14);
        assert_eq!(h.session().id(), "Верх");
        h.choose_cell(10, 5);
        assert!(!h.desk().dirty());
        assert_eq!(h.session().doc.plan().unwrap().steps(), Some(35));
        h.key(Key::PageUp, Modifiers::NONE);
        assert_eq!(h.session().id(), "Тоннель");
        h.key(Key::PageDown, Modifiers::NONE);
        h.key(Key::P, Modifiers::NONE);
        h.choose_cell(3, 5);
        h.choose_cell(5, 5);
        assert_eq!(h.session().doc.plan().unwrap().steps(), Some(2));
        h.key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
        assert!(matches!(h.desk().pending, Some(Intent::Back)));
        h.choose_label("Отмена");
        assert!(h.desk().dirty() && h.desk().pending.is_none());
        h.choose_label("Карта");
        h.choose_label("Не сохранять");
        assert!(h.studio.levels.is_none());
        assert_eq!(h.studio.ed.map(), &original);
    }
}

#[test]
fn reach_inspection_uses_unsaved_links_and_preserves_the_trip() {
    for size in [vec2(1000., 650.), vec2(1360., 864.)] {
        let mut h = Harness::new();
        h.open_world(size, Path::new("../examples/levels.yworld"));
        h.tap(Key::PageDown);
        if size.x > 1200. {
            h.choose_label("К цели");
        } else {
            h.tap(Key::R);
        }
        h.choose_cell(3, 5);
        assert_eq!(h.session().coverage.as_ref().unwrap().reachable, 377);
        h.tap(Key::PageUp);
        assert_eq!(h.session().floor, 0);
        h.choose_label("Без пути    53");
        assert_eq!(h.session().id(), "Верх");
        assert_eq!(h.session().cursor, Some([9, 1]));
        h.tap(Key::ArrowDown);
        h.tap(Key::ArrowDown);
        assert_eq!(h.session().selected, Some(1));
        h.choose_label("В обе стороны");
        assert!(h.session().coverage.as_ref().unwrap().complete());
        assert!(h.desk().dirty());
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.session().coverage.as_ref().unwrap().reachable, 377);
        assert!(!h.desk().dirty());
        assert_eq!(h.session().floor, 0);
        h.tap(Key::PageDown);
        h.choose_cell(13, 5);
        assert!(h.session().coverage.as_ref().unwrap().complete());
        h.tap(Key::PageUp);
        h.choose_label("Макс. шагов    37");
        assert_eq!(h.session().cursor, Some([1, 1]));
        assert_eq!(
            h.session().cursor,
            h.session().coverage.as_ref().unwrap().levels[0].farthest
        );
        h.choose_label("Верх    13,5");
        assert_eq!(h.session().id(), "Верх");
        assert_eq!(h.session().cursor, Some([13, 5]));
        h.tap(Key::Escape);
        assert_eq!(h.session().tool, Tool::Select);
        assert!(h.session().coverage.is_none());
        assert_eq!(h.session().doc.plan().unwrap().steps(), Some(35));
        assert!(!h.desk().dirty() && !h.session().can_undo());
        h.tap(Key::PageUp);
        h.tap(Key::E);
        h.choose_cell(21, 14);
        h.tap(Key::PageDown);
        h.tap(Key::R);
        h.choose_cell(13, 5);
        assert!(h.desk().dirty());
        assert_eq!(h.session().coverage.as_ref().unwrap().reachable, 53);
        h.key(Key::Z, Modifiers::COMMAND);
        assert!(h.session().coverage.as_ref().unwrap().complete());
        assert!(!h.desk().dirty());
    }
}

#[test]
fn shift_click_and_keyboard_preview_closures_on_both_floors() {
    for size in [vec2(1000., 650.), vec2(1360., 864.)] {
        let mut h = Harness::new();
        h.open_world(size, Path::new("../examples/levels.yworld"));
        h.tap(Key::PageDown);
        h.tap(Key::R);
        h.choose_cell(13, 5);
        let pos = h.cell_pos(6, 5);
        h.frame(vec![
            Input::ModifiersChanged(Modifiers::SHIFT),
            Input::PointerMoved(pos),
        ]);
        for pressed in [true, false] {
            h.frame(vec![
                Input::PointerMoved(pos),
                Input::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::SHIFT,
                },
            ]);
        }
        h.frame(vec![Input::ModifiersChanged(Modifiers::NONE)]);
        assert_eq!(h.session().obstacles().len(), 1);
        assert_eq!(h.session().coverage.as_ref().unwrap().reachable, 377);
        h.text_center("×");
        h.key(Key::Enter, Modifiers::SHIFT);
        assert!(h.session().obstacles().is_empty());
        h.key(Key::ArrowLeft, Modifiers::SHIFT);
        assert_eq!(h.session().cursor, Some([5, 5]));
        h.key(Key::Enter, Modifiers::SHIFT);
        assert_eq!(h.session().obstacles()[0].cell, [5, 5]);
        h.tap(Key::PageUp);
        h.choose_cell(4, 14);
        assert_eq!(h.session().coverage.as_ref().unwrap().goal.level, "Тоннель");
        h.key(Key::ArrowRight, Modifiers::SHIFT);
        h.tap(Key::Enter);
        assert_eq!(h.session().coverage.as_ref().unwrap().goal.cell, [5, 14]);
        h.key(Key::ArrowRight, Modifiers::SHIFT);
        h.key(Key::Enter, Modifiers::SHIFT);
        assert_eq!(h.session().obstacles().len(), 2);
        h.choose_label("Открыть все    2");
        assert!(h.session().obstacles().is_empty());
        assert_eq!(h.session().coverage.as_ref().unwrap().walkable, 430);
        h.tap(Key::Escape);
        assert_eq!(h.session().doc.plan().unwrap().steps(), Some(35));
        assert!(!h.desk().dirty() && !h.session().can_undo());
    }
}

#[test]
fn edits_a_zip_route_without_unpacking_files() {
    let input = Path::new("../examples/levels.yworld");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Пересадка.ZIP");
    WorldDocument::open(input)
        .unwrap()
        .export_zip(&path)
        .unwrap();
    let mut h = Harness::new();
    h.open_world(vec2(1000., 650.), &path);
    assert!(h.session().doc.is_bundle());
    assert_eq!(h.session().doc.plan().unwrap().steps(), Some(35));
    h.tap(Key::P);
    h.choose_cell(4, 14);
    h.choose_cell(21, 14);
    assert_eq!(h.session().doc.plan().unwrap().steps(), Some(27));
    assert!(h.desk().dirty());
    h.key(Key::Z, Modifiers::COMMAND);
    assert!(!h.desk().dirty());
    assert_eq!(h.session().doc.plan().unwrap().steps(), Some(35));
    h.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.session().doc.plan().unwrap().steps(), Some(27));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    assert_eq!(
        WorldDocument::open(&path).unwrap().plan().unwrap().steps(),
        Some(35)
    );
}

#[test]
fn minimized_dirty_world_cancels_the_os_close_request() {
    let mut h = Harness::new();
    h.open_world(h.size, Path::new("../examples/levels.yworld"));
    h.tap(Key::ArrowDown);
    h.tap(Key::Delete);
    assert_eq!(h.session().world().portals.len(), 1);
    let mut input = RawInput::default();
    let root = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
    root.minimized = Some(true);
    root.events.push(ViewportEvent::Close);
    let output = h.ctx.run_logic(&input, |ctx| h.studio.guard_close(ctx));
    let commands = &output.viewport_commands[&ViewportId::ROOT];
    assert!(commands.contains(&ViewportCommand::CancelClose));
    assert!(commands.contains(&ViewportCommand::Minimized(false)));
    assert!(matches!(h.desk().pending, Some(Intent::Quit)));
    assert!(h.desk().dirty() && !h.studio.closing);
}

#[test]
fn virtual_links_reveal_selected_endpoints_after_navigation_and_resize() {
    let tmp = tempfile::tempdir().unwrap();
    let mut map = Map::new(32, 32).unwrap();
    for x in 0..32 {
        for y in 0..32 {
            map.paint(Layer::Floor, Cell::new(x, y), true);
        }
    }
    let path = tmp.path().join("room.tmx");
    Document::new(map).save_as(&path).unwrap();
    let mut h = Harness::new();
    h.open_world(vec2(1000., 650.), &path);
    let s = h.studio.levels.as_mut().unwrap().session.as_mut().unwrap();
    let mut world = s.world().clone();
    let floor = world.levels[0].id.clone();
    let mut second = world.levels[0].clone();
    second.id = "Второй".into();
    world.levels.push(second);
    for n in 0..MAX_PORTALS as u32 {
        let cell = [1 + n % 16, 1 + n / 16];
        world.portals.push(Portal {
            from: Address {
                level: floor.clone(),
                cell,
            },
            to: Address {
                level: "Второй".into(),
                cell,
            },
            two_way: false,
        });
    }
    s.doc.replace(world).unwrap();
    s.revision += 1;
    h.tap(Key::ArrowUp);
    assert_eq!(h.session().selected, Some(MAX_PORTALS - 1));
    let pos = h.text_center("Второй   16,16");
    assert!(pos.x > h.size.x - 290. && pos.y < h.size.y - 185.);
    let visible = h
        .frame(vec![])
        .shapes
        .iter()
        .filter(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().starts_with("Второй   ")))
        .count();
    assert!((1..=12).contains(&visible), "{visible} rendered links");
    h.click(pos);
    assert_eq!(h.session().id(), "Второй");
    h.size = vec2(1360., 864.);
    h.key(Key::Escape, Modifiers::NONE);
    h.tap(Key::ArrowDown);
    assert_eq!(h.session().selected, Some(0));
    assert_eq!(h.session().id(), floor);
    h.tap(Key::ArrowDown);
    assert_eq!(h.session().selected, Some(1));
    let pos = h.text_center("Второй   2,1");
    assert!(pos.x > h.size.x - 300. && pos.y < 300.);
}
