use super::*;

#[test]
fn clock_and_slot_keep_separate_targets_at_pause_breakpoints() {
    let mut demo = Demo::new(hud::SIZE).unwrap();
    demo.game.borrow_mut().command(Command::Pause);
    for (w, h, factor) in [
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
        if h == 159 {
            assert!(layout.bounds(model::TIME).is_none());
            assert_eq!(UiClipRect::new(view).intersection(area(51)), Some(area(51)));
            continue;
        }
        let panel = area(55);
        assert_eq!(UiClipRect::new(view).intersection(panel), Some(panel));
        assert_eq!(
            layout.bounds(WidgetId::new(60)).is_some(),
            view.size.height >= 344
        );
        let title = area(57);
        let auto = area(hud::AUTO);
        let clock = area(model::TIME.get());
        for rect in [title, auto, clock] {
            assert_eq!(UiClipRect::new(panel).intersection(rect), Some(rect));
        }
        let bottom = |r: Rect| r.origin.y + r.size.height as i32;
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
            for id in [hud::SAVE, hud::LOAD] {
                let slot = area(id);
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
            let children = demo.ui.tree().root().children();
            let text = |id| {
                children
                    .iter()
                    .find(|w| w.id().get() == id)
                    .unwrap()
                    .text()
                    .unwrap()
            };
            let key = if pad { "A" } else { "T" };
            let state = if pad { "вкл" } else { "выкл" };
            assert_eq!(text(57), format!("{title}  ·  {key}"));
            assert_eq!(text(hud::AUTO), format!("{mode}  ·  {state}"));
            assert_eq!(
                text(60),
                if pad {
                    "R3 — весь путь"
                } else {
                    "V — весь путь"
                }
            );
            let layout = demo.ui.cached_layout().unwrap();
            let area = |id| layout.visible_bounds(WidgetId::new(id)).unwrap();
            assert!(area(57).size.width >= if width == 270 { 110 } else { 144 });
            assert!(area(60).origin.y + area(60).size.height as i32 <= area(56).origin.y);
        }
    }
}
