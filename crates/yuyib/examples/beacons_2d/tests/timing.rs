use super::*;

#[test]
fn clicking_the_current_cell_does_not_freeze_the_fade() {
    let mut game = game();
    let here = [16, 14];
    game.travel(here);
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP).unwrap();
    assert_eq!(game.route.cell(), here);
    assert!(!game.moving() && game.fade.is_active());

    let mut left = game.fade.remaining();
    let half = left / 2;
    for dt in [half, left - half] {
        game.travel(here);
        game.tick(dt).unwrap();
        left -= dt;
        assert_eq!(game.fade.remaining(), left);
        assert!(!game.moving());
    }
    assert!(!game.fade.is_active());
    assert_eq!((game.steps, game.time), (1, STEP));
}

#[test]
fn turning_back_mid_step_lights_the_beacon_and_arrives_in_one_or_two_frames() {
    let half = STEP / 2;
    let to_beacon = STEP - half;
    let split = [to_beacon, STEP];
    let joined = [to_beacon + STEP];
    for frames in [split.as_slice(), joined.as_slice()] {
        let mut game = game();
        game.travel(LIGHTS[0]);
        game.tick(Duration::ZERO).unwrap();
        let length = game.route.remaining().len();
        for _ in 1..length {
            game.tick(STEP).unwrap();
        }
        let previous = game.route.cell();
        game.tick(half).unwrap();
        assert!(!game.status.lit[0]);
        let (steps, time) = (game.steps, game.time);

        game.travel(previous);
        assert!(game.route.remaining().eq([LIGHTS[0], previous]));
        assert_eq!(game.route.segment_elapsed(), half);
        for &dt in frames {
            game.tick(dt).unwrap();
        }
        assert_eq!(game.status.lit, [true, false, false]);
        assert_eq!(game.route.cell(), previous);
        assert_eq!(game.route.destination(), None);
        assert_eq!(game.steps, steps + 2);
        assert_eq!(game.time, time + to_beacon + STEP);
        assert_eq!(game.status.message, "На месте", "{frames:?}");
    }
}

#[cfg(windows)]
#[test]
fn returning_before_an_update_skips_only_the_first_idle_fade_delta() {
    let size = hud::SIZE;
    let frame = Duration::from_millis(16);
    for (away, back) in [
        (WindowEvent::Occluded(true), WindowEvent::Occluded(false)),
        (WindowEvent::Focused(false), WindowEvent::Focused(true)),
    ] {
        let mut demo = Demo::new(size).unwrap();
        assert!(!demo.update_ui(size, Duration::ZERO).unwrap());
        demo.game.borrow_mut().travel([16, 14]);
        assert!(demo.update_ui(size, Duration::ZERO).unwrap());
        assert!(demo.update_ui(size, STEP).unwrap());
        assert!(!demo.game.borrow().moving());
        let remaining = demo.game.borrow().fade.remaining();
        assert!(remaining > frame);

        demo.event(&away);
        demo.event(&back);
        let redraw = demo.update_ui(size, Duration::from_secs(5)).unwrap();
        assert_eq!(demo.game.borrow().fade.remaining(), remaining, "{back:?}");
        assert!(redraw);
        assert!(demo.update_ui(size, frame).unwrap());
        assert_eq!(demo.game.borrow().fade.remaining(), remaining - frame);
        assert!(!demo.update_ui(size, remaining - frame).unwrap());
        assert_eq!(demo.game.borrow().time, STEP);
    }
}
