use super::*;
use mapkit::{Cell, Layer};
use std::fs;

pub(super) struct Harness {
    pub(super) ctx: Context,
    pub(super) studio: Studio,
    pub(super) size: Vec2,
    time: f64,
}
impl Harness {
    pub(super) fn new() -> Self {
        let ctx = Context::default();
        let studio = Studio::new(&ctx, None);
        let mut h = Self {
            ctx,
            studio,
            size: vec2(1360., 864.),
            time: 0.,
        };
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }
    pub(super) fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.time += 0.018;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        let mut frame = self.ctx.run_ui(input, |ui| self.studio.draw(ui));
        frame.textures_delta.clear();
        frame
    }
    pub(super) fn key(&mut self, key: Key, mods: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: mods,
            }]);
        }
    }
    fn pointer(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    pub(super) fn click(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.pointer(pos, PointerButton::Primary, true);
        self.pointer(pos, PointerButton::Primary, false);
        self.frame(vec![]);
    }

    pub(super) fn text_center(&mut self, label: &str) -> Pos2 {
        self.frame(vec![])
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing label {label}"))
    }
}

#[test]
fn route_clicks_draw_two_pins_and_clear_without_erasing() {
    use crate::features::edits::RoutePreview;
    let mut h = Harness::new();
    let original = h.studio.ed.map().clone();
    let button = h.text_center("Маршрут");
    h.click(button);
    assert_eq!(h.studio.ed.tool, Tool::Route);
    let a = pos2(350., 280.);
    let b = a + vec2(30., 0.);
    h.click(a);
    h.click(b);
    assert!(matches!(&h.studio.ed.route,RoutePreview::Complete(r) if r.steps == Some(1)));
    for label in ["A", "B"] {
        h.text_center(label);
    }
    h.pointer(b, PointerButton::Secondary, true);
    h.pointer(b, PointerButton::Secondary, false);
    assert!(matches!(h.studio.ed.route, RoutePreview::Empty));
    h.key(Key::B, Modifiers::NONE);
    h.key(Key::P, Modifiers::NONE);
    assert_eq!(h.studio.ed.tool, Tool::Route);
    h.click(a);
    assert!(matches!(h.studio.ed.route, RoutePreview::Start(_)));
    h.key(Key::Escape, Modifiers::NONE);
    assert!(matches!(h.studio.ed.route, RoutePreview::Empty));
    assert_eq!(h.studio.ed.map(), &original);
    assert!(!h.studio.ed.can_undo() && !h.studio.ed.doc.changed());
}

#[test]
fn desktop_pointer_keyboard_and_unsaved_cancel() {
    let mut h = Harness::new();
    let original = h.studio.ed.map().clone();
    assert_eq!(h.studio.view.scale, 30. / 32.);
    let pos = pos2(350., 280.);
    h.frame(vec![Event::PointerMoved(pos)]);
    let c = h.studio.view.hover.unwrap();
    assert_eq!(original.tile(Layer::Walls, c), Some(0));
    h.pointer(pos, PointerButton::Primary, true);
    h.frame(vec![Event::PointerMoved(pos + vec2(90., 0.))]);
    h.pointer(pos + vec2(90., 0.), PointerButton::Primary, false);
    assert_eq!(h.studio.ed.map().tile(Layer::Walls, c), Some(2));
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.ed.map(), &original);
    h.key(Key::Y, Modifiers::COMMAND);
    assert_ne!(h.studio.ed.map(), &original);
    h.key(Key::N, Modifiers::COMMAND);
    assert!(matches!(h.studio.popup, Some(Popup::Confirm(Action::New))));
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.studio.popup.is_none());
    assert!(h.studio.ed.doc.changed());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.ed.map(), &original);
    h.key(Key::E, Modifiers::COMMAND);
    assert!(matches!(h.studio.popup, Some(Popup::Export)));
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.studio.popup.is_none());
}
#[test]
fn sidebar_tools_work_independently_from_visibility_buttons() {
    let mut h = Harness::new();
    let rect = h.text_center("Прямоугольник");
    h.click(rect);
    assert_eq!(h.studio.ed.tool, Tool::Rect);
    let points = h.text_center("Точки");
    h.click(points);
    assert_eq!(h.studio.ed.plane, Plane::Points);
    assert_eq!(h.studio.ed.tool, Tool::Brush);
    let walls = h.text_center("Стены");
    h.click(pos2(185., walls.y));
    assert!(!h.studio.ed.visible[1]);
    assert_eq!(h.studio.ed.plane, Plane::Points);
    h.click(pos2(1150., 345.));
    assert_eq!(h.studio.ed.selected, Some(1));
    h.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(h.studio.ed.marker().unwrap().cell, Cell::new(4, 3));
    h.key(Key::Delete, Modifiers::NONE);
    assert_eq!(h.studio.ed.map().markers().len(), 7);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.ed.map().markers().len(), 8);
}
#[test]
fn ctrl_save_then_external_change_shows_error_without_discarding_work() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("draft.tmx");
    let mut h = Harness::new();
    h.studio.ed.doc.save_as(&path).unwrap();
    h.studio.ed.begin(Cell::new(5, 2), false).unwrap();
    h.studio.ed.finish();
    h.key(Key::S, Modifiers::COMMAND);
    assert_eq!(mapkit::read_map(&path).unwrap(), *h.studio.ed.map());
    assert!(!h.studio.ed.doc.changed());
    h.studio.ed.begin(Cell::new(6, 2), false).unwrap();
    h.studio.ed.finish();
    fs::write(&path, "external changes").unwrap();
    h.key(Key::S, Modifiers::COMMAND);
    assert_eq!(fs::read_to_string(&path).unwrap(), "external changes");
    assert!(matches!(h.studio.popup, Some(Popup::Error(_))));
    assert!(h.studio.ed.doc.changed());
    h.key(Key::Escape, Modifiers::NONE);
    let retained = h.studio.ed.map().clone();
    h.studio.perform(&h.ctx, Action::Open(path));
    assert!(matches!(h.studio.popup, Some(Popup::Error(_))));
    assert_eq!(*h.studio.ed.map(), retained);
}
#[test]
fn large_document_filter_resize_and_small_screen() {
    let mut h = Harness::new();
    let mut map = Map::new(128, 128).unwrap();
    for n in 0..256 {
        map.add_marker(Cell::new(n % 128, n / 128)).unwrap();
    }
    h.studio.change(Document::new(map), false);
    h.size = vec2(1000., 650.);
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert!(h.studio.view.scale <= 0.125);
    let render = h.frame(vec![]);
    let rows = render
        .shapes
        .iter()
        .filter(
            |item| matches!(&item.shape, Shape::Text(t) if t.galley.text().starts_with("mark_")),
        )
        .count();
    assert!(
        (1..=15).contains(&rows),
        "expected only visible list rows, saw {rows}"
    );
    let start_zoom = h.studio.view.scale;
    let first = |r: &FullOutput| {
        r.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with("mark_") => {
                Some(t.galley.text().to_owned())
            }
            _ => None,
        })
    };
    assert_eq!(first(&render).as_deref(), Some("mark_01"));
    let at = pos2(844., 419.);
    h.frame(vec![Event::PointerMoved(at)]);
    h.frame(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0., -380.),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    }]);
    for _ in 0..15 {
        h.frame(vec![]);
    }
    let scrolled = h.frame(vec![]);
    let top = first(&scrolled);
    assert!(top.is_some() && top.as_deref() != Some("mark_01"));
    assert_eq!(h.studio.view.scale, start_zoom);
    h.frame(vec![]);
    assert_eq!(first(&h.frame(vec![])), top);
    h.click(pos2(944., 269.));
    assert_eq!(first(&h.frame(vec![])).as_deref(), Some("mark_01"));
    h.key(Key::F, Modifiers::COMMAND);
    h.frame(vec![Event::Text("mark_256".into())]);
    assert_eq!(first(&h.frame(vec![])).as_deref(), Some("mark_256"));
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.ed.selected, Some(256));
    h.key(Key::Escape, Modifiers::NONE);
    h.studio.view.fit();
    h.size = vec2(1560., 1040.);
    h.frame(vec![]);
    assert!(h.studio.view.scale > 0.125);
    assert!(first(&h.frame(vec![])).is_some());
    h.studio.ed.select(256);
    for marker in ["Длинная строка с пробелами", "Ещё один пример"]
    {
        let mut item = h.studio.ed.marker().unwrap().clone();
        item.fields.insert("label".into(), marker.repeat(5));
        h.studio.ed.edit(item).unwrap();
        h.studio.ed.finish();
        h.frame(vec![]);
    }
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.studio.ed.selected.is_none());
}

#[test]
fn keyboard_search_selects_sorted_match_and_handles_no_results() {
    let mut h = Harness::new();
    h.key(Key::F, Modifiers::COMMAND);
    h.frame(vec![Event::Text("axis".into())]);
    h.key(Key::ArrowDown, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(
        h.studio.ed.marker().map(|m| m.name.as_str()),
        Some("axis_w")
    );
    h.key(Key::Escape, Modifiers::NONE);
    h.key(Key::F, Modifiers::COMMAND);
    h.frame(vec![Event::Text("missing".into())]);
    let frame = h.frame(vec![]);
    assert!(
        frame
            .shapes
            .iter()
            .any(|it| matches!(&it.shape, Shape::Text(t) if t.galley.text()=="Нет совпадений"))
    );
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.ed.selected.is_none());
}

#[test]
fn confirm_only_discards_after_choosing_a_new_document() {
    let mut h = Harness::new();
    h.studio.ed.begin(Cell::new(4, 4), false).unwrap();
    h.studio.ed.finish();
    let current = h.studio.ed.map().clone();
    h.studio.request(&h.ctx, Action::New);
    assert!(matches!(h.studio.popup, Some(Popup::Confirm(_))));
    h.studio.perform(&h.ctx, Action::New);
    h.frame(vec![]);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(&current, h.studio.ed.map());
    assert!(h.studio.ed.doc.changed());
}

#[test]
fn atlas_dialog_opens_from_palette_and_keyboard_without_side_effects() {
    let mut h = Harness::new();
    let before = h.studio.ed.map().clone();
    for size in [vec2(1000., 650.), vec2(1360., 864.)] {
        h.size = size;
        h.frame(vec![]);
        let frame = h.frame(vec![]);
        let button = frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "Собрать из двух плиток" => {
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(s.clip_rect.contains_rect(rect));
                    Some(rect.center())
                }
                _ => None,
            })
            .unwrap();
        h.click(button);
        assert!(matches!(h.studio.popup, Some(Popup::Tiles(_))));
        h.key(Key::Escape, Modifiers::NONE);
        assert!(h.studio.popup.is_none());
        h.key(Key::T, Modifiers::COMMAND | Modifiers::SHIFT);
        assert!(matches!(h.studio.popup, Some(Popup::Tiles(_))));
        h.key(Key::Escape, Modifiers::NONE);
        assert_eq!(h.studio.ed.map(), &before);
    }
}

#[test]
fn copy_region_from_canvas_and_paste_without_touching_text_shortcuts() {
    let mut h = Harness::new();
    let before = h.studio.ed.map().clone();
    h.key(Key::M, Modifiers::NONE);
    let at = pos2(290., 224.);
    h.pointer(at, PointerButton::Primary, true);
    h.pointer(at + vec2(60., 30.), PointerButton::Primary, false);
    let selected = h.studio.ed.region().unwrap();
    assert_eq!(
        (selected.start, selected.width, selected.height),
        (Cell::new(0, 0), 3, 2)
    );
    h.key(Key::C, Modifiers::COMMAND);
    assert!(h.studio.ed.can_paste());
    h.frame(vec![Event::PointerMoved(at + vec2(120., 90.))]);
    h.key(Key::V, Modifiers::COMMAND);
    h.key(Key::ArrowRight, Modifiers::NONE);
    assert!(h.studio.ed.pasting());
    assert_eq!(h.studio.ed.region().unwrap().start, Cell::new(5, 3));
    assert_eq!(h.studio.ed.map(), &before);
    h.key(Key::Enter, Modifiers::NONE);
    assert_ne!(h.studio.ed.map(), &before);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.ed.map(), &before);
    h.key(Key::F, Modifiers::COMMAND);
    assert!(h.ctx.text_edit_focused());
    for key in [Key::C, Key::V] {
        let response = h.frame(vec![Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]);
        assert!(
            response
                .viewport_output
                .values()
                .flat_map(|v| &v.commands)
                .any(|c| matches!(
                    (key, c),
                    (Key::C, ViewportCommand::RequestCopy)
                        | (Key::V, ViewportCommand::RequestPaste)
                ))
        );
        assert!(!h.studio.ed.pasting() && h.studio.popup.is_none());
    }
    h.frame(vec![Event::Paste("survey_a".into())]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.ed.selected, Some(1));
    assert_eq!(&before, h.studio.ed.map());
}

impl Harness {
    fn open_picker(&mut self) {
        self.key(Key::L, Modifiers::COMMAND);
        self.frame(vec![]);
        assert!(self.studio.inspector.picking());
        assert!(self.ctx.text_edit_focused());
    }
    fn type_filter(&mut self, text: &str) {
        self.key(Key::A, Modifiers::COMMAND);
        self.frame(vec![Event::Text(text.into())]);
        self.frame(vec![]);
    }
}

#[test]
fn reference_picker_search_follow_back_and_one_undo() {
    let mut h = Harness::new();
    h.size = vec2(1000., 650.);
    h.studio.ed.select(6);
    h.frame(vec![]);
    let before = h.studio.ed.map().clone();
    let scale = h.studio.view.scale;
    let choose = h.text_center("Выбрать");
    h.click(choose);
    assert!(h.studio.inspector.picking());
    h.type_filter("другой класс");
    h.text_center("Совпадений нет. Измените запрос.");
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.inspector.picking());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.studio.inspector.picking());
    assert_eq!(h.studio.ed.map(), &before);
    assert_eq!(h.studio.ed.selected, Some(6));
    assert_eq!(h.studio.view.scale, scale);
    h.open_picker();
    h.type_filter("axis");
    h.text_center("Найдено 4 из 8");
    h.type_filter("(8, 8)");
    h.text_center("Найдено 1 из 8");
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.ed.marker().unwrap().fields["ref_target"], "axis_w");
    let button = h.text_center("Выбрать");
    h.click(button + vec2(43., 0.));
    assert_eq!(h.studio.ed.selected, Some(4));
    h.key(Key::ArrowLeft, Modifiers::ALT);
    assert_eq!(h.studio.ed.selected, Some(6));
    h.open_picker();
    h.text_center("Найдено 1 из 8");
    h.key(Key::Escape, Modifiers::NONE);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.ed.map(), &before);
    assert!(!h.studio.ed.can_undo());
}

#[test]
fn reference_picker_virtualizes_and_rejects_repeated_or_deleted_names() {
    let mut h = Harness::new();
    let mut map = Map::new(32, 32).unwrap();
    for n in 0..256 {
        map.add_marker(Cell::new(n % 32, n / 32)).unwrap();
    }
    let mut origin = map.marker(1).unwrap().clone();
    origin.fields.insert("ref_to".into(), "mark_02".into());
    map.update_marker(origin).unwrap();
    h.studio.change(Document::new(map), false);
    h.studio.view.labels = false;
    h.studio.ed.select(1);
    h.frame(vec![]);
    h.open_picker();
    h.key(Key::End, Modifiers::NONE);
    let frame = h.frame(vec![]);
    let mounted = frame
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with("mark_") => Some(t.galley.text()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        mounted.contains(&"mark_256") && mounted.len() < 24,
        "{mounted:?}"
    );
    h.size = vec2(1000., 650.);
    h.frame(vec![]);
    h.text_center("mark_256");
    h.key(Key::PageUp, Modifiers::NONE);
    h.key(Key::End, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.ed.marker().unwrap().fields["ref_to"], "mark_256");
    h.studio.ed.select(256);
    let mut point = h.studio.ed.marker().unwrap().clone();
    point.name = "renamed".into();
    h.studio.ed.edit(point).unwrap();
    h.studio.ed.finish();
    assert_eq!(
        h.studio.ed.map().marker(1).unwrap().fields["ref_to"],
        "renamed"
    );
    h.studio.ed.delete();
    assert!(h.studio.ed.issues.iter().any(|i| i.code == "REF_MISSING"));
    h.studio.ed.select(3);
    let mut point = h.studio.ed.marker().unwrap().clone();
    point.name = "mark_02".into();
    h.studio.ed.edit(point).unwrap();
    h.studio.ed.select(1);
    h.frame(vec![]);
    h.open_picker();
    h.type_filter("mark_02");
    h.text_center("Повтор имени");
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.inspector.picking());
    assert_eq!(h.studio.ed.marker().unwrap().fields["ref_to"], "renamed");
    h.type_filter("#4");
    let pick = h.text_center("mark_04");
    h.click(pick);
    assert_eq!(h.studio.ed.marker().unwrap().fields["ref_to"], "mark_04");
}

#[test]
fn crash_recovery_after_undo_needs_consent_and_protects_the_new_copy() {
    // A child exits before destructors run, leaving a real orphaned lock behind.
    const WORK: &str = "YUYIB_MAP_TEST_RECOVERY_PATH";
    if let Some(path) = std::env::var_os(WORK) {
        let path = PathBuf::from(path);
        assert!(
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("studio-restart-")
        );
        let mut h = Harness::new();
        h.studio.configure_data(Some(path), false);
        h.studio
            .change(Document::new(Map::new(8, 6).unwrap()), false);
        h.frame(vec![]);
        h.studio.ed.set_plane(Plane::Points);
        h.studio.ed.begin(Cell::new(2, 2), false).unwrap();
        h.studio.ed.finish();
        let mut m = h.studio.ed.marker().unwrap().clone();
        m.fields.insert("ref_to".into(), "missing".into());
        m.fields.insert("label".into(), "Вариант 007".into());
        h.studio.ed.edit(m).unwrap();
        h.studio.ed.finish();
        h.frame(vec![]);
        h.studio.ed.move_by(2, 1).unwrap();
        h.frame(vec![]);
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.studio.ed.marker().unwrap().cell, Cell::new(2, 2));
        assert!(h.studio.drafts.error.is_none());
        std::process::exit(42);
    }
    let dir = tempfile::Builder::new()
        .prefix("studio-restart-")
        .tempdir()
        .unwrap();
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env(WORK, dir.path())
        .args([
            "--exact",
            "app::tests::crash_recovery_after_undo_needs_consent_and_protects_the_new_copy",
        ])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(42), "{result:?}");
    let mut h = Harness::new();
    h.size = vec2(1000., 650.);
    h.studio.configure_data(Some(dir.path().into()), true);
    h.frame(vec![]);
    assert!(matches!(h.studio.popup, Some(Popup::Drafts(_))));
    assert_eq!(h.studio.ed.map(), &Map::demo());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.studio.popup.is_none());
    assert_eq!(h.studio.ed.map(), &Map::demo());
    h.key(Key::R, Modifiers::COMMAND | Modifiers::SHIFT);
    h.frame(vec![]);
    let open = h.text_center("Открыть копию");
    h.click(open);
    assert!(h.studio.popup.is_none());
    let m = h.studio.ed.map().marker(1).unwrap();
    assert_eq!(m.cell, Cell::new(2, 2));
    assert_eq!(m.fields["label"], "Вариант 007");
    assert_eq!(m.fields["ref_to"], "missing");
    assert!(h.studio.ed.doc.path().is_none());
    assert_eq!(h.studio.ed.errors, 1);
    assert!(h.studio.needs_save());
    h.studio.request(&h.ctx, Action::Quit);
    assert!(matches!(h.studio.popup, Some(Popup::Confirm(Action::Quit))));
    let drafts = crate::features::drafts::Drafts::new(dir.path().join("Drafts"));
    assert_eq!(drafts.list().unwrap().len(), 1);
}

#[test]
fn dismiss_or_decline_recovery_and_remove_only_current_cleaned_slot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Drafts");
    let mut store = crate::features::drafts::Drafts::new(path.clone());
    store
        .write("первый/план.tmx", &Map::new(8, 8).unwrap())
        .unwrap();
    drop(store);
    fs::write(path.join("draft-damaged.p07draft"), b"bad").unwrap();
    let mut h = Harness::new();
    h.studio.configure_data(Some(dir.path().into()), false);
    let at = Cell::new(1, 1);
    h.studio.ed.begin(at, false).unwrap();
    h.studio.ed.finish();
    h.frame(vec![]);
    let active = h.studio.ed.map().clone();
    h.key(Key::R, Modifiers::COMMAND | Modifiers::SHIFT);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(matches!(
        h.studio.popup,
        Some(Popup::Confirm(Action::Recover(_)))
    ));
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.studio.ed.map(), &active);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.ed.map(), &Map::demo());
    let records = crate::features::drafts::Drafts::new(path).list().unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records.iter().filter(|e| e.problem.is_some()).count(), 1);
}

#[test]
fn minimized_map_close_restores_dirty_work_and_allows_clean_exit() {
    let mut h = Harness::new();
    let mut input = RawInput::default();
    let root = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
    root.minimized = Some(true);
    root.events.push(ViewportEvent::Close);
    let output = h.ctx.run_logic(&input, |ctx| h.studio.guard_close(ctx));
    assert!(
        !output
            .viewport_commands
            .values()
            .flatten()
            .any(|cmd| *cmd == ViewportCommand::CancelClose)
    );
    h.click(pos2(350., 280.));
    assert!(h.studio.ed.doc.changed());
    let output = h.ctx.run_logic(&input, |ctx| h.studio.guard_close(ctx));
    let commands = &output.viewport_commands[&ViewportId::ROOT];
    assert!(commands.contains(&ViewportCommand::CancelClose));
    assert!(commands.contains(&ViewportCommand::Minimized(false)));
    assert!(matches!(h.studio.popup, Some(Popup::Confirm(Action::Quit))));
    assert!(h.studio.ed.doc.changed());
}

#[test]
fn keyboard_export_announces_each_file_format_in_focus_order() {
    let mut h = Harness::new();
    h.ctx.enable_accesskit();
    h.key(Key::E, Modifiers::COMMAND);
    for extension in ["PNG", "JSON", "GLB", "YPACK", "ZIP"] {
        h.key(Key::Tab, Modifiers::NONE);
        let frame = h.frame(vec![]);
        let tree = frame.platform_output.accesskit_update.unwrap();
        let name = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .and_then(|(_, node)| node.label())
            .expect("focus must identify an export button");
        assert!(
            name.starts_with(extension),
            "expected {extension}, got {name}"
        );
    }
}

#[test]
fn export_panel_shows_all_formats_on_the_smallest_window() {
    let mut h = Harness::new();
    h.size = vec2(1000., 650.);
    h.frame(vec![]);
    h.key(Key::E, Modifiers::COMMAND);
    h.frame(vec![]);
    let mut last = 0.;
    for text in ["PNG", "JSON", "GLB", "YPACK", "ZIP", "Отмена"] {
        let center = h.text_center(text);
        assert!(center.x >= 10. && center.x <= h.size.x - 10.);
        assert!(center.y > last && center.y <= h.size.y - 16.);
        last = center.y;
    }
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.studio.popup.is_none());
}

#[test]
fn glb_export_uses_the_unsaved_stroke_and_preserves_undo() {
    use std::time::Duration;
    use yuyib_physics::{Ray3d, Vec3};
    use yuyib_profile_3d::{Game3dProfile, Game3dProfileConfig};

    let mut h = Harness::new();
    let original = h.studio.ed.map().clone();
    let pos = pos2(350., 280.);
    h.frame(vec![Event::PointerMoved(pos)]);
    let cell = h.studio.view.hover.unwrap();
    assert_eq!(original.tile(Layer::Walls, cell), Some(0));
    h.click(pos);
    assert_eq!(h.studio.ed.map().tile(Layer::Walls, cell), Some(2));
    h.key(Key::E, Modifiers::COMMAND);
    assert!(matches!(h.studio.popup, Some(Popup::Export)));
    assert!(h.text_center("GLB").is_finite());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stroke.glb");
    h.studio.ed.map().export(Output::Glb, &path).unwrap();
    let mut profile = Game3dProfile::new(Game3dProfileConfig::new(dir.path())).unwrap();
    profile.start_gltf(&path).unwrap();
    let map = profile.wait_ready(Duration::from_secs(30)).unwrap();
    let origin = Vec3::new(cell.x as f32 + 0.5, 3., cell.y as f32 + 0.5);
    let ray = Ray3d::new(origin, Vec3::new(0., -1., 0.)).unwrap();
    let hit = map
        .collider()
        .unwrap()
        .mesh()
        .raycast(ray, 4.)
        .unwrap()
        .unwrap();
    assert!((hit.position.y - 1.44).abs() < 0.001);
    h.key(Key::Escape, Modifiers::NONE);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.ed.map(), &original);
}

#[test]
fn preview_keyboard_cannot_activate_a_file_or_navigation_button() {
    let mut h = Harness::new();
    h.key(Key::D, Modifiers::COMMAND | Modifiers::SHIFT);
    h.frame(vec![]);
    let check = h.text_center("Проверить");
    h.click(check);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(
        h.studio.designer.is_some(),
        "Enter activated the Maps button"
    );
    assert!(h.text_center("grid   Выкл").is_finite());
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::Tab, Modifiers::SHIFT);
    h.key(Key::Space, Modifiers::NONE);
    assert!(h.text_center("grid   Вкл").is_finite());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.text_center("Проверить").is_finite());
}
