//! Exercise the mounted HUD and typed commands without opening a window.
#![cfg(windows)]

use super::*;
use hud::{APPEND, PAUSE, UNDO, VISIT};
use yuyib::{
    ui::{KeyboardInput, Point, Rect, Widget, WidgetId},
    ui_render::UiClipRect,
};

fn button(demo: &Demo, id: u64) -> &Widget {
    demo.ui
        .tree()
        .root()
        .children()
        .iter()
        .find(|widget| widget.id().get() == id)
        .unwrap()
}

fn activate(demo: &mut Demo, size: Size, id: u64) {
    let id = WidgetId::new(id);
    if demo.ui.input_state().unwrap().focused() != Some(id) {
        assert!(demo.ui.focus_control(size, id).unwrap());
    }
    assert!(demo.ui.control_input(size, KeyboardInput::Enter).unwrap());
    demo.update(size, Duration::ZERO).unwrap();
}

fn check_picker(demo: &Demo, world: Rect, choosing: bool) {
    let layout = demo.ui.cached_layout().unwrap();
    let frame_id = WidgetId::new(44);
    if !choosing {
        assert!(layout.bounds(frame_id).is_none());
        assert!(layout.bounds(model::MAP).is_none());
        return;
    }

    let frame = layout.bounds(frame_id).unwrap();
    let chart = layout.bounds(model::MAP).unwrap();
    assert_eq!(layout.visible_bounds(frame_id), Some(frame));
    assert_eq!(layout.visible_bounds(model::MAP), Some(chart));
    assert_eq!(UiClipRect::new(world).intersection(frame), Some(frame));
    assert_eq!(UiClipRect::new(frame).intersection(chart), Some(chart));
    assert_eq!(frame.origin.y as u32 + frame.size.height, world.size.height);
    assert_eq!(
        frame.origin.x as u32,
        (world.size.width - frame.size.width) / 2
    );
    assert!(frame.size.width <= 210);
    assert!(chart.size.width >= 84 && chart.size.width < frame.size.width);
    assert_eq!(chart.size.width * 2, chart.size.height * 3);
    let map = demo.game.borrow().map.projection(chart).unwrap();
    assert_eq!(map.bounds(), chart);
    for cell in LIGHTS {
        assert_eq!(map.cell_at(map.marker(cell).unwrap()), Some(cell));
    }
}

#[test]
fn route_actions_fit_beside_the_status_map_and_world_across_breakpoints() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    demo.game.borrow_mut().command(Command::Visit(0));
    for (w, h, dpi) in [
        (112, 120, 1.),
        (640, 120, 1.),
        (159, 240, 1.),
        (160, 240, 1.),
        (203, 320, 1.),
        (204, 320, 1.),
        (320, 480, 1.5),
        (219, 320, 1.),
        (220, 320, 1.),
        (251, 320, 1.),
        (252, 320, 1.),
        (268, 320, 1.),
        (640, 240, 1.),
        (284, 344, 1.),
        (320, 480, 1.),
        (730, 490, 1.),
        (1152, 704, 1.),
    ] {
        let size = Size::new(w, h);
        demo.ui.change_scale(dpi).unwrap();
        let logical = demo.ui.scale().logical_size(size).unwrap();
        let viewport = hud::viewport(logical);
        let world = Rect {
            origin: Point::new(0, 0),
            size: Size::new(viewport.width(), viewport.height()),
        };
        let compact = logical.height - world.size.height == 42;
        let mut previous = None;
        for choosing in [false, true] {
            if demo.game.borrow().status.appending != choosing {
                demo.game.borrow_mut().command(Command::Append);
            }
            demo.update(size, Duration::ZERO).unwrap();
            let layout = demo.ui.cached_layout().unwrap();
            let controls =
                [APPEND, UNDO, PAUSE].map(|id| layout.bounds(WidgetId::new(id)).unwrap());
            if let Some(before) = previous.replace(controls) {
                assert_eq!(
                    before, controls,
                    "buttons moved while choosing at {logical:?}"
                );
            }
            if compact {
                check_picker(&demo, world, choosing);
                assert_eq!(
                    layout.bounds(WidgetId::new(32)).is_some(),
                    logical.width >= 252
                );
            } else {
                assert!(layout.visible_bounds(model::MAP).is_some());
                assert!(layout.bounds(WidgetId::new(44)).is_none());
            }
            for id in [APPEND, UNDO, PAUSE, VISIT, VISIT + 1, VISIT + 2] {
                let key = WidgetId::new(id);
                if (VISIT..VISIT + 3).contains(&id) && compact && (!choosing || logical.width < 204)
                {
                    assert!(layout.bounds(key).is_none());
                    continue;
                }
                let rect = layout.bounds(key).unwrap();
                assert_eq!(layout.visible_bounds(key), Some(rect), "{logical:?} {id}");
                assert!(rect.size.width >= 24 && rect.size.height >= 24);
                assert_eq!(UiClipRect::new(world).intersection(rect), None);
                for other in demo.ui.tree().root().children() {
                    if other.id() == key || matches!(other.id().get(), 1 | 2) {
                        continue; // Background panels contain the buttons.
                    }
                    let bounds = layout.bounds(other.id()).unwrap();
                    assert_eq!(
                        UiClipRect::new(rect).intersection(bounds),
                        None,
                        "{logical:?} {id} overlaps {:?}",
                        other.id()
                    );
                }
            }
        }
    }
}

#[test]
fn smallest_dock_accepts_a_keyboard_waypoint_and_retires_the_map_focus() {
    let size = Size::new(112, 120);
    let mut demo = Demo::new(size).unwrap();
    demo.game.borrow_mut().travel([16, 14]);
    demo.update(size, Duration::ZERO).unwrap();
    assert!(
        demo.ui
            .cached_layout()
            .unwrap()
            .bounds(model::MAP)
            .is_none()
    );
    activate(&mut demo, size, APPEND);
    assert!(demo.ui.focus_control(size, model::MAP).unwrap());
    let focus = demo.ui.input_state().unwrap().focused();
    assert_eq!(focus, Some(model::MAP));
    demo.input.key(
        &mut demo.game.borrow_mut(),
        focus,
        KeyCode::ArrowRight,
        false,
    );
    assert_eq!(demo.game.borrow().map.cursor(), [17, 14]);
    activate(&mut demo, size, model::MAP.get());

    let game = demo.game.borrow();
    assert!(game.travelling());
    assert_eq!(game.route.waypoints().len(), 2);
    assert_eq!(game.route.destination(), Some([17, 14]));
    let layout = demo.ui.cached_layout().unwrap();
    assert!(layout.bounds(model::MAP).is_none());
    assert!(layout.bounds(WidgetId::new(44)).is_none());
    assert_ne!(demo.ui.input_state().unwrap().focused(), Some(model::MAP));
}

#[test]
fn compact_picker_activates_named_destinations_undo_cancel_and_pause() {
    let size = Size::new(320, 480);
    let mut demo = Demo::new(size).unwrap();
    demo.ui.change_scale(1.5).unwrap();
    demo.game.borrow_mut().command(Command::Visit(0));
    demo.update(size, Duration::ZERO).unwrap();
    assert!(!button(&demo, UNDO).enabled());
    let name = |id| button(&demo, id).accessible_label().unwrap();
    assert!(name(APPEND).contains("Добавить точку"));
    assert_eq!(name(PAUSE), "Пауза");
    assert!(name(UNDO).contains("последнюю точку"));
    activate(&mut demo, size, APPEND);
    assert!(demo.game.borrow().status.appending);
    assert!(
        button(&demo, APPEND)
            .accessible_label()
            .unwrap()
            .contains("Отменить выбор")
    );
    assert!(
        button(&demo, VISIT + 1)
            .accessible_label()
            .unwrap()
            .contains(terrain::NAMES[1])
    );
    activate(&mut demo, size, VISIT + 1);
    assert!(!demo.game.borrow().status.appending);
    assert_eq!(demo.game.borrow().route.waypoints().len(), 2);
    assert!(button(&demo, UNDO).enabled());
    activate(&mut demo, size, UNDO);
    assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[0]));
    assert!(!button(&demo, UNDO).enabled());
    activate(&mut demo, size, APPEND);
    activate(&mut demo, size, APPEND);
    assert!(!demo.game.borrow().status.appending);
    assert_eq!(demo.game.borrow().route.waypoints().len(), 1);
    let layout = demo.ui.cached_layout().unwrap();
    assert!(layout.bounds(model::MAP).is_none());
    assert!(layout.bounds(WidgetId::new(44)).is_none());
    activate(&mut demo, size, PAUSE);
    assert!(demo.game.borrow().status.paused);
    assert!(
        demo.ui
            .cached_layout()
            .unwrap()
            .bounds(WidgetId::new(APPEND))
            .is_none()
    );
}

#[test]
fn full_route_disables_append_until_the_last_point_is_removed() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    {
        let mut game = demo.game.borrow_mut();
        game.travel([16, 14]);
        for x in 17..=19 {
            game.command(Command::Append);
            game.travel([x, 14]);
        }
        assert_eq!(game.route.waypoints().len(), model::MAX_WAYPOINTS);
    }
    demo.update(size, Duration::ZERO).unwrap();
    assert!(!button(&demo, APPEND).enabled());
    assert!(button(&demo, APPEND).text().unwrap().contains("4/4"));
    assert!(!demo.ui.focus_control(size, WidgetId::new(APPEND)).unwrap());
    activate(&mut demo, size, UNDO);
    assert_eq!(demo.game.borrow().route.waypoints().len(), 3);
    assert!(button(&demo, APPEND).enabled());
}
