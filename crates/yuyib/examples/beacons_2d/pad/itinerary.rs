//! Controller edges routed through the real HUD, without a physical device.
#![cfg(windows)]

use super::*;
use crate::{hud, model::STEP, terrain::LIGHTS};

fn sample(demo: &Demo, key: Key) -> Intent {
    button(key, &demo.ui, &demo.game.borrow()).unwrap_or_else(|| panic!("refused {key:?}"))
}

fn deliver(demo: &mut Demo, edge: Intent) {
    demo.pad_action(edge, demo.surface).unwrap();
    demo.update(demo.surface, Duration::ZERO).unwrap();
}

fn press(demo: &mut Demo, key: Key) {
    let edge = sample(demo, key);
    deliver(demo, edge);
}

fn confirm(demo: &mut Demo, id: u64) {
    for _ in 0..16 {
        if demo.ui.input_state().unwrap().focused() == Some(WidgetId::new(id)) {
            press(demo, Key::South);
            return;
        }
        press(demo, Key::RightTrigger);
    }
    panic!("RB could not reach HUD button {id}");
}

#[test]
fn y_holds_a_partial_step_until_a_adds_a_beacon_and_undo_restores_the_route() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    confirm(&mut demo, hud::VISIT);
    assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[0]));
    demo.update(size, STEP).unwrap();
    let before = demo.game.borrow().route.position();
    demo.update(size, STEP / 2).unwrap();
    let position = demo.game.borrow().route.position();
    assert_ne!(position, before);
    press(&mut demo, Key::North);
    assert!(demo.game.borrow().status.appending);
    assert!(demo.game.borrow().moving());
    assert!(!demo.game.borrow().travelling());
    demo.update(size, STEP * 4).unwrap();
    assert_eq!(demo.game.borrow().route.position(), position);

    confirm(&mut demo, hud::VISIT + 1);
    {
        let game = demo.game.borrow();
        assert!(!game.status.appending);
        assert!(game.moving());
        assert!(game.travelling());
        assert_eq!(game.route.waypoints().len(), 2);
        assert_eq!(game.route.destination(), Some(LIGHTS[1]));
    }
    confirm(&mut demo, hud::UNDO);
    let game = demo.game.borrow();
    assert_eq!(game.route.waypoints().len(), 1);
    assert_eq!(game.route.destination(), Some(LIGHTS[0]));
}

#[test]
fn compact_y_explores_at_rest_then_offers_three_destinations_and_b_keeps_the_trip() {
    let size = Size::new(214, 320);
    let mut demo = Demo::new(size).unwrap();
    demo.update(size, Duration::ZERO).unwrap();
    assert!(demo.ui.cached_layout().unwrap().bounds(MAP).is_none());
    press(&mut demo, Key::North);
    let goal = demo.game.borrow().route.destination().unwrap();
    let mut reference = Game::new(hud::viewport(size), Default::default()).unwrap();
    reference.command(Command::Explore);
    assert_eq!(reference.route.destination(), Some(goal));
    assert!(demo.game.borrow().moving());
    assert!(!demo.game.borrow().status.appending);
    let steps = demo.game.borrow().route.remaining().len();

    for (key, choosing) in [(Key::North, true), (Key::East, false)] {
        press(&mut demo, key);
        let game = demo.game.borrow();
        assert_eq!(game.status.appending, choosing);
        assert_eq!(game.route.destination(), Some(goal));
        assert_eq!(game.route.remaining().len(), steps);
        let layout = demo.ui.cached_layout().unwrap();
        for id in hud::VISIT..hud::VISIT + 3 {
            assert_eq!(layout.visible_bounds(WidgetId::new(id)).is_some(), choosing);
        }
    }
    assert!(demo.game.borrow().moving());
    press(&mut demo, Key::North);
    confirm(&mut demo, hud::VISIT + 1);
    assert_eq!(demo.game.borrow().route.waypoints().len(), 2);
    assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[1]));
}

#[test]
fn pending_undo_and_y_expire_when_only_the_intermediate_beacon_changes() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    let via = |game: &mut Game, first| {
        game.travel(first);
        game.command(Command::Append);
        game.travel(LIGHTS[1]);
        assert_eq!(game.route.waypoints().len(), 2);
        assert_eq!(game.route.destination(), Some(LIGHTS[1]));
    };
    via(&mut demo.game.borrow_mut(), LIGHTS[0]);
    demo.update(size, Duration::ZERO).unwrap();
    let undo = WidgetId::new(hud::UNDO);
    assert!(demo.ui.focus_control(size, undo).unwrap());
    let pending = [Key::South, Key::North].map(|key| sample(&demo, key));
    // Replace the route between polling and delivery. The same Undo button
    // remains enabled, the number of stops and the destination are identical.
    via(&mut demo.game.borrow_mut(), LIGHTS[2]);
    for edge in pending {
        deliver(&mut demo, edge);
        let game = demo.game.borrow();
        assert_eq!(game.route.waypoints().len(), 2);
        assert!(!game.status.appending);
    }
    confirm(&mut demo, hud::UNDO);
    assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[2]));
}

#[test]
fn pending_a_and_y_expire_when_the_picker_opens_or_closes() {
    let size = hud::SIZE;
    let mut demo = Demo::new(size).unwrap();
    demo.game.borrow_mut().travel(LIGHTS[0]);
    demo.update(size, Duration::ZERO).unwrap();
    let next = WidgetId::new(hud::VISIT + 1);
    for choosing in [true, false] {
        if demo.ui.input_state().unwrap().focused() != Some(next) {
            assert!(demo.ui.focus_control(size, next).unwrap());
        }
        let pending = [Key::South, Key::North].map(|key| sample(&demo, key));
        demo.game.borrow_mut().command(Command::Append);
        for edge in pending {
            deliver(&mut demo, edge);
            let game = demo.game.borrow();
            assert_eq!(game.status.appending, choosing);
            assert_eq!(game.route.waypoints().len(), 1);
            assert_eq!(game.route.destination(), Some(LIGHTS[0]));
        }
    }
    confirm(&mut demo, hud::VISIT + 1);
    assert_eq!(demo.game.borrow().route.destination(), Some(LIGHTS[1]));
}
