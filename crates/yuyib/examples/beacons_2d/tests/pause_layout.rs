use super::*;

fn widget(demo: &Demo, id: u64) -> &yuyib::ui::Widget {
    demo.ui
        .tree()
        .root()
        .children()
        .iter()
        .find(|w| w.id().get() == id)
        .unwrap()
}

#[test]
fn clock_and_slot_keep_separate_targets_at_pause_breakpoints() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    demo.game.borrow_mut().command(Command::Pause);
    for (w, h, factor) in [
        (203, 320, 1.),
        (204, 271, 1.), // 229 px of world above the dock
        (204, 272, 1.),
        (214, 320, 1.),
        (269, 300, 1.),
        (269, 600, 1.),
        (240, 150, 1.),
        (255, 340, 1.25),
        (306, 408, 1.5),
        (320, 480, 1.5),
        (270, 159, 1.),
        (270, 201, 1.), // 270 x 159 island above the bottom strip
        (284, 344, 1.),
        (280, 256, 1.),
        (303, 600, 1.),
        (304, 600, 1.),
        (317, 600, 1.),
        (318, 516, 1.),
        (318, 517, 1.),
        (318, 600, 1.),
        (320, 600, 1.),
        (343, 600, 1.),
        (344, 600, 1.),
        (1152, 704, 1.),
        (480, 900, 1.5),
    ] {
        let size = Size::new(w, h);
        demo.ui.change_scale(factor).unwrap();
        demo.update(size, Duration::ZERO).unwrap();
        let scale = demo.ui.scale();
        let layout = demo.ui.cached_layout().unwrap();
        let area = |id| {
            let id = WidgetId::new(id);
            let rect = layout.bounds(id).unwrap();
            assert_eq!(layout.visible_bounds(id), Some(rect), "{size:?} {id:?}");
            rect
        };
        let view = area(50);
        let compact = view.size.width < 270;
        if view.size.height < 159 || (compact && (view.size.width < 204 || view.size.height < 230))
        {
            for id in [55, hud::AUTO, model::TIME.get(), hud::SAVE, hud::LOAD] {
                assert!(layout.bounds(WidgetId::new(id)).is_none(), "{size:?} {id}");
            }
            assert_eq!(UiClipRect::new(view).intersection(area(51)), Some(area(51)));
            continue;
        }
        let panel = area(55);
        assert_eq!(UiClipRect::new(view).intersection(panel), Some(panel));
        assert_eq!(
            layout.bounds(WidgetId::new(60)).is_some(),
            !compact && view.size.height >= 344
        );
        let title = area(57);
        let auto = area(hud::AUTO);
        let clock = area(model::TIME.get());
        for rect in [area(51), area(56), title, auto, clock] {
            assert_eq!(UiClipRect::new(panel).intersection(rect), Some(rect));
        }
        let bottom = |r: Rect| r.origin.y + r.size.height as i32;
        assert!(bottom(area(51)) <= area(56).origin.y);
        assert!(bottom(area(56)) <= title.origin.y.min(auto.origin.y));
        assert!(title.size.width >= 64 && clock.size.width >= 176);
        assert!(
            title.origin.x + title.size.width as i32 + 8 <= auto.origin.x,
            "{size:?}"
        );
        assert!(
            bottom(title).max(bottom(auto)) + 6 <= clock.origin.y,
            "{size:?}"
        );
        assert!(auto.size.width >= 104 && auto.size.height >= 24);
        assert_eq!(clock.size.height, 52);
        if view.size.height >= 214 {
            let save = area(hud::SAVE);
            let load = area(hud::LOAD);
            assert!(save.origin.x + save.size.width as i32 + 8 <= load.origin.x);
            for slot in [save, load] {
                assert!(slot.size.width >= 84 && slot.size.height >= 32);
                assert!(bottom(clock) + 10 <= slot.origin.y, "{size:?}");
                assert_eq!(UiClipRect::new(panel).intersection(slot), Some(slot));
            }
        }
        // A click in the physical gap must not toggle the mode or seek the clock.
        let auto = scale.physical_rect(auto).unwrap();
        let clock = scale.physical_rect(clock).unwrap();
        let x = auto.origin.x + auto.size.width as i32 / 2;
        let y = bottom(auto).midpoint(clock.origin.y);
        click(&mut demo, size, [f64::from(x), f64::from(y)]);
        let game = demo.game.borrow();
        assert!(!game.automatic(), "{size:?}");
        assert_eq!(game.daylight.value(), 48, "{size:?}");
    }
}

#[test]
fn compact_pause_keeps_accessible_controls_and_physical_hit_targets_at_fractional_dpi() {
    let size = Size::new(320, 480);
    let mut demo = Demo::new(size).unwrap();
    demo.ui.change_scale(1.5).unwrap();
    demo.game.borrow_mut().command(Command::Pause);
    demo.update(size, Duration::ZERO).unwrap();
    assert_eq!(widget(&demo, 57).text(), Some("Время · T"));
    assert_eq!(widget(&demo, hud::AUTO).text(), Some("Авто  ·  выкл"));
    for (id, label, key) in [
        (hud::SAVE, "Сохранить", "F5"),
        (hud::LOAD, "Загрузить", "F9"),
    ] {
        assert_eq!(widget(&demo, id).text(), Some(label));
        let name = widget(&demo, id).accessible_label().unwrap();
        assert!(name.contains(label) && name.contains(key));
    }
    let clock = widget(&demo, model::TIME.get());
    assert!(clock.accessible_label().unwrap().contains("12:00"));
    assert_eq!(clock.slider_range().unwrap().value(), 48);
    assert!(
        widget(&demo, hud::AUTO)
            .accessible_label()
            .unwrap()
            .contains("Смена времени")
    );

    let tap = |demo: &mut Demo, id| {
        let bounds = demo
            .ui
            .cached_layout()
            .unwrap()
            .visible_bounds(WidgetId::new(id))
            .unwrap();
        let area = demo.ui.scale().physical_rect(bounds).unwrap();
        let x = f64::from(area.origin.x) + f64::from(area.size.width) / 4.;
        let y = f64::from(area.origin.y) + f64::from(area.size.height) / 2.;
        click(demo, size, [x, y]);
    };
    tap(&mut demo, model::TIME.get());
    assert!(demo.game.borrow().daylight.value() < 48);
    tap(&mut demo, hud::AUTO);
    assert!(demo.game.borrow().automatic());
    tap(&mut demo, hud::SAVE);
    assert_eq!(
        demo.game.borrow().status.feedback,
        Some("Сохранено в памяти")
    );
    tap(&mut demo, hud::LOAD);
    assert_eq!(demo.game.borrow().status.feedback, Some("Игра загружена"));
    assert!(demo.game.borrow().status.paused);
    demo.game.borrow_mut().pad_hints = true;
    demo.update(size, Duration::ZERO).unwrap();
    assert_eq!(widget(&demo, 57).text(), Some("Время · A"));
}

#[test]
fn time_captions_keep_space_for_both_modes_and_route_hints() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    demo.game.borrow_mut().command(Command::Visit(0));
    demo.game.borrow_mut().command(Command::Pause);
    for (width, title, mode) in [
        (270, "Время", "Авто"),
        (318, "Время суток", "Авто"),
        (344, "Время суток", "Авто в пути"),
    ] {
        for pad in [false, true] {
            demo.game.borrow_mut().pad_hints = pad;
            demo.game.borrow_mut().command(Command::Automatic(pad));
            demo.update(Size::new(width, 600), Duration::ZERO).unwrap();
            let text = |id| widget(&demo, id).text().unwrap();
            let key = if pad { "A" } else { "T" };
            let state = if pad { "вкл" } else { "выкл" };
            assert_eq!(text(57), format!("{title}  ·  {key}"));
            assert_eq!(text(hud::AUTO), format!("{mode}  ·  {state}"));
            assert!(!text(53).contains("разведка") && !text(53).contains('Y'));
            assert_eq!(
                text(60),
                if pad {
                    "R3 — весь путь     Y — точка"
                } else {
                    "V — весь путь     Q — точка"
                }
            );
            let layout = demo.ui.cached_layout().unwrap();
            let area = |id| layout.visible_bounds(WidgetId::new(id)).unwrap();
            assert!(area(57).size.width >= if width == 270 { 110 } else { 144 });
            assert!(area(60).origin.y + area(60).size.height as i32 <= area(56).origin.y);
        }
    }
    // At three lines the controller shortcut moves up instead of disappearing.
    demo.game.borrow_mut().pad_hints = true;
    demo.update(Size::new(280, 320), Duration::ZERO).unwrap();
    assert!(widget(&demo, 53).text().unwrap().contains("Y — точка"));
    assert!(
        demo.ui
            .cached_layout()
            .unwrap()
            .bounds(WidgetId::new(60))
            .is_none()
    );
}

#[test]
fn idle_pause_explains_exploration_without_promising_a_route() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    demo.game.borrow_mut().command(Command::Pause);
    for pad in [false, true] {
        demo.game.borrow_mut().pad_hints = pad;
        demo.update(hud::SIZE, Duration::ZERO).unwrap();
        let hint = |id| widget(&demo, id).text().unwrap();
        if pad {
            assert!(hint(53).contains("Y — разведка"));
            assert!(!hint(60).contains('Y'));
        } else {
            assert!(hint(60).contains("E — разведка"));
        }
        assert!(!hint(60).contains("точка"));
    }
}
