use super::*;
use std::f32::consts::{PI, TAU};
use yuyib_physics::queries3d::{KinematicLeg3d, KinematicTrack3d, MotionTick3d};

fn idle() -> CharacterInput3d {
    CharacterInput3d::idle()
}
fn moves(body: BodyId3d, legs: &[KinematicLeg3d]) -> KinematicTrack3d<'_> {
    KinematicTrack3d { body, legs }
}
fn leg(x: f32, y: f32, angle: f32) -> KinematicLeg3d {
    KinematicLeg3d {
        translation: Vec3::new(x, y, 0.),
        turn: Vec3::new(0., angle, 0.),
    }
}

#[test]
fn trapped_capsule_and_other_riders_rollback_together() -> Check {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0., -5000., 0.],
        ..DynamicsWorldConfig3d::earth_60hz()
    })?;
    scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 3.])?;
    let ball = scene.insert_dynamic_sphere([0., 1.822, 0.], 0.2)?;
    scene.set_linear_velocity(ball, [0., -6., 0.])?;
    let mut actors = [
        actor(Vec3::new(4., 0.301, 0.), 0.5),
        actor(Vec3::new(0., 0.301, 0.), 0.5),
    ];
    for a in &mut actors {
        a.step(idle(), &scene)?;
    }
    let before = actors.clone();
    let tick = MotionTick3d {
        substeps: 32,
        ..Default::default()
    };
    let pos = scene.translation(ball);
    let inputs = [CharacterInput3d::new(Vec2::new(1., 0.), true)?, idle()];
    let err = RapierCharacter3d::step_ccd_batch(
        &mut actors,
        &inputs,
        &mut scene,
        tick,
        RapierContactConfig3d::default(),
    )
    .unwrap_err();
    assert!(
        matches!(err, RapierCharacterError3d::ReactionBlocked(_)),
        "{err:?}"
    );
    assert_eq!(actors, before);
    assert_eq!(scene.translation(ball), pos);
    Ok(())
}

#[test]
fn invalid_track_never_consumes_the_queued_target() -> Check {
    let mut scene = world();
    let deck = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [2., 0.1, 2.])?;
    scene.set_next_kinematic_translation(deck, [1., -0.1, 0.])?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    walker.step(idle(), &scene)?;
    let start = walker.clone();
    for (n, angle) in [(0, PI), (65, PI), (1, PI), (2, TAU), (8, f32::NAN)] {
        let legs = [leg(2., 0., angle)];
        let tracks = [moves(deck, &legs)];
        let tick = MotionTick3d {
            substeps: n,
            tracks: &tracks,
            ..Default::default()
        };
        assert!(
            walker
                .step_ccd_tick(idle(), &mut scene, tick, RapierContactConfig3d::default())
                .is_err()
        );
        assert_eq!(walker, start);
    }
    walker.step_ccd_tick(
        idle(),
        &mut scene,
        MotionTick3d::default(),
        RapierContactConfig3d::default(),
    )?;
    assert!((walker.controller().position().x - 1.).abs() < 1e-4);
    Ok(())
}

#[test]
fn signed_turns_carry_the_anchor_through_every_quadrant() -> Check {
    for angle in [PI, -PI, PI * 1.5, -PI * 1.5, TAU, TAU * 2.] {
        let mut scene = world();
        let deck = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [3., 0.1, 3.])?;
        let mut walker = actor(Vec3::new(1., 0.301, 0.), 0.5);
        walker.step(idle(), &scene)?;
        let config = walker.controller().config();
        let legs = [leg(1., 0.4, angle)];
        let tracks = [moves(deck, &legs)];
        let tick = MotionTick3d {
            substeps: 16,
            tracks: &tracks,
            ..Default::default()
        };
        let result =
            walker.step_ccd_tick(idle(), &mut scene, tick, RapierContactConfig3d::default())?;
        let mut before = Vec3::new(1., 0.301, 0.);
        for (i, s) in (1u8..).zip(result.steps()) {
            let t = f32::from(i) / 16.;
            let after = Vec3::new(t + (angle * t).cos(), 0.301 + t * 0.5, -(angle * t).sin());
            assert_eq!(s.result.motion.support, Some(deck));
            assert!(
                (s.result.motion.carried - (after - before)).length_squared() < 1e-8,
                "angle={angle} t={t}"
            );
            before = after;
        }
        assert!((walker.controller().position() - before).length_squared() < 1e-8);
        assert_eq!(walker.controller().config(), config);
    }
    Ok(())
}

#[test]
fn paddle_returns_after_separation_without_double_counting_the_exit() -> Check {
    let mut scene = world();
    let paddle = scene.insert_kinematic_position_cuboid([-1., 0.8, 0.], [0.1, 0.5, 0.5])?;
    let legs = [
        leg(-0.2, 0.8, 0.),
        leg(-1., 0.8, 0.),
        leg(0.1, 0.8, 0.),
        leg(-1., 0.8, 0.),
    ];
    let tracks = [moves(paddle, &legs)];
    let tick = MotionTick3d {
        tracks: &tracks,
        ..Default::default()
    };
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    let result =
        walker.step_ccd_tick(idle(), &mut scene, tick, RapierContactConfig3d::default())?;
    let hits = result.impacts().collect::<Vec<_>>();
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits.iter().all(|h| h.hit.body == paddle));
    assert!((hits[0].fraction - 0.599 / 3.2).abs() < 0.0001);
    assert!((hits[1].fraction - (0.5 + 0.8 / 4.4)).abs() < 0.0001);
    assert!((walker.controller().position().x - 0.501).abs() < 0.0001);
    Ok(())
}

#[test]
fn ball_bounces_twice_and_a_late_budget_failure_rolls_back_both() -> Check {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0., -5000., 0.],
        ..DynamicsWorldConfig3d::earth_60hz()
    })?;
    let ball = scene.insert_dynamic_sphere([0., 1.822, 0.], 0.2)?;
    scene.set_linear_velocity(ball, [0., -6., 0.])?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    let tick = MotionTick3d {
        substeps: 32,
        ..Default::default()
    };
    let mut options = RapierContactConfig3d::default();
    options.impulse.restitution = 1.;
    let start = walker.clone();
    let before = scene.translation(ball);
    let motion = scene.dynamic_motion(ball)?;
    options.impulse.max_impulse = 1.5;
    let err = walker
        .step_ccd_tick(idle(), &mut scene, tick, options)
        .unwrap_err();
    assert!(
        matches!(err,RapierCharacterError3d::ImpulseLimit{required,..} if required>1.5),
        "{err:?}"
    );
    assert_eq!(walker, start);
    assert_eq!(scene.translation(ball), before);
    assert_eq!(scene.dynamic_motion(ball)?, motion);
    options.impulse.max_impulse = 10.;
    let report = walker.step_ccd_tick(idle(), &mut scene, tick, options)?;
    let impacts = report.impacts().collect::<Vec<_>>();
    let impulses = report
        .steps()
        .iter()
        .flat_map(|s| &s.result.exchanges)
        .collect::<Vec<_>>();
    assert!(impulses.len() >= 2, "{impacts:?}");
    assert!(
        impulses
            .iter()
            .all(|x| x.hit.body == ball && x.normal_impulse() > 0.)
    );
    assert!(impulses[0].normal_impulse() < 1.5 && report.total_impulse() > 1.5);
    assert!(
        impacts
            .windows(2)
            .all(|p| p[1].fraction - p[0].fraction > 0.1)
    );
    Ok(())
}
