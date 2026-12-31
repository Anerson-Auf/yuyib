use super::*;

const KEY: u64 = 0x1234_5678_fedc_ba09;
const UPPER: CollisionGroups2d = CollisionGroups2d::new(4, 6);

#[test]
fn fresh_profile_resumes_motion_smoothing_and_subtick_without_copying_input() {
    for shape in [BALL, CAPSULE] {
        let (mut original, mut desc) = setup(shape);
        desc.camera = desc.camera.with_smoothing(0.35).with_look_ahead_scale(0.1);
        desc.rotate_sprite = true;
        let mut a = original.spawn_top_down(desc).unwrap();
        a.relocate(&mut original, [-9.0, 5.0], UPPER).unwrap();
        a.set_external_move_axis([0.6, -0.8]).unwrap();
        let _ = a
            .step(&mut original, Duration::from_nanos(26_719_419))
            .unwrap();
        let bytes = a.save_checkpoint(&original, KEY).unwrap();
        let mut copy = Game2dProfile::new(Game2dSceneConfig::default());
        let _ = copy.world_mut().spawn_empty();
        desc.actor = copy.world_mut().spawn_empty().id();
        assert_ne!(a.actor(), desc.actor);
        let mut b = copy.spawn_top_down(desc).unwrap();
        b.set_external_move_axis([-1.0, 1.0]).unwrap();
        let id = b.body();
        let other = a
            .dynamics_mut()
            .insert_dynamic_ball([40.0, 8.0], 0.1)
            .unwrap();
        a.dynamics_mut()
            .set_linear_velocity(other, [3.0, 0.0])
            .unwrap();
        let marker = b
            .dynamics_mut()
            .insert_dynamic_ball([40.0, 8.0], 0.1)
            .unwrap();
        b.dynamics_mut()
            .set_linear_velocity(marker, [3.0, 0.0])
            .unwrap();
        assert_eq!(
            b.restore_checkpoint(&mut copy, KEY, &bytes).unwrap(),
            a.pose(&original).unwrap()
        );
        assert_eq!(b.dynamics().translation(marker), Some([40.0, 8.0]));
        assert_eq!(b.dynamics().top_down_state(id).unwrap().2, UPPER);
        assert_eq!(b.save_checkpoint(&copy, KEY).unwrap(), bytes);
        a.clear_external_move_axis();
        for n in 0..120 {
            if n == 1 {
                a.set_external_move_axis([-1.0, 0.0]).unwrap();
                b.set_external_move_axis([-1.0, 0.0]).unwrap();
            }
            let delta = Duration::from_nanos(7_000_001 + n * 141_599);
            let first = a.step(&mut original, delta).unwrap();
            if n == 0 {
                assert_eq!(first.ticks.len(), 1);
            }
            assert_eq!(first, b.step(&mut copy, delta).unwrap());
            assert_eq!(
                a.dynamics().translation(other),
                b.dynamics().translation(marker)
            );
            assert_eq!(
                a.save_checkpoint(&original, KEY).unwrap(),
                b.save_checkpoint(&copy, KEY).unwrap()
            );
        }
    }
}

#[test]
fn malformed_foreign_and_blocked_checkpoints_preserve_the_live_loop() {
    let (mut profile, desc) = setup(CAPSULE);
    let mut p = profile.spawn_top_down(desc).unwrap();
    let before = p.save_checkpoint(&profile, KEY).unwrap();
    p.relocate(&mut profile, [-4.0, 3.0], UPPER).unwrap();
    p.set_external_move_axis([1.0, 0.0]).unwrap();
    let _ = p.step(&mut profile, Duration::from_millis(9)).unwrap();
    let current = p.save_checkpoint(&profile, KEY).unwrap();
    for len in 0..before.len() {
        assert!(
            p.restore_checkpoint(&mut profile, KEY, &before[..len])
                .is_err()
        );
    }
    for i in [
        0, 1, 2, 3, 4, 5, 6, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19,
    ] {
        let mut wrong = before;
        wrong[i * 4..(i + 1) * 4].fill(255);
        assert!(matches!(
            p.restore_checkpoint(&mut profile, KEY, &wrong),
            Err(TopDownPlayableError2d::InvalidCheckpoint(_))
        ));
    }
    assert!(
        p.restore_checkpoint(&mut profile, KEY + 1, &before)
            .is_err()
    );
    let blocker = p.dynamics_mut().insert_dynamic_ball([0.0; 2], 0.1).unwrap();
    assert!(matches!(p.restore_checkpoint(&mut profile, KEY, &before),
        Err(TopDownPlayableError2d::Relocation(yuyib_physics::TopDownMoveError2d::DestinationBlocked {body,..})) if body == blocker));
    assert_eq!(p.save_checkpoint(&profile, KEY).unwrap(), current);
    let frame = p.step(&mut profile, Duration::from_millis(8)).unwrap();
    assert_eq!(frame.ticks.len(), 1);
    assert!(frame.ticks[0].translation[0] > 0.0);
}
