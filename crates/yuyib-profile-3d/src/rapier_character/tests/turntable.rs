use super::*;
use RapierCharacterError3d as Fault;
use std::f32::consts::{FRAC_PI_2, SQRT_2, TAU};
use yuyib_physics::queries3d::KinematicPose;

#[test]
fn turntable_carries_both_shapes_about_the_moving_center() -> Check {
    let mut scene = world();
    let deck = scene.insert_kinematic_position_cuboid([5., -0.1, 2.], [2., 0.1, 0.5])?;
    let mut riders = [0., 0.5].map(|h| actor(Vec3::new(6., 0.301, 2.), h));
    for rider in &mut riders {
        assert_eq!(
            rider.step(CharacterInput3d::idle(), &scene)?.support,
            Some(deck)
        );
    }
    scene.set_next_kinematic_pose(
        deck,
        KinematicPose {
            translation: Vec3::new(5.5, 0.4, 2.),
            yaw_radians: FRAC_PI_2,
        },
    )?;
    scene.step(None)?;
    let q = scene.queries(Limits::default())?;
    for rider in &mut riders {
        let frame = rider.step_with_queries(CharacterInput3d::idle(), &q)?;
        let p = rider.controller().position();
        assert!(
            (p - Vec3::new(5.5, 0.801, 1.)).length_squared() < 1e-6,
            "{p:?}"
        );
        assert_eq!(frame.support, Some(deck));
        assert!((frame.carried - Vec3::new(-0.5, 0.5, -1.)).length_squared() < 1e-8);
        assert_eq!(
            rider
                .step_with_queries(CharacterInput3d::idle(), &q)?
                .carried,
            Vec3::ZERO
        );
    }
    Ok(())
}

#[test]
fn curved_carry_checks_the_arc_and_rolls_back_before_retry() -> Check {
    let mut scene = world();
    let deck = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [3., 0.1, 3.])?;
    let mut rider = actor(Vec3::new(2., 0.301, 0.), 0.5);
    let idle = CharacterInput3d::idle();
    rider.step(idle, &scene)?;
    // Эта стойка пересекает только дугу. Вторая стоит на прямой хорде внутри круга.
    let post = scene.insert_fixed_cuboid([SQRT_2, 0.9, -SQRT_2], [0.02; 3])?;
    scene.insert_fixed_cuboid([1., 0.9, -1.], [0.02; 3])?;
    scene.set_next_kinematic_pose(
        deck,
        KinematicPose {
            translation: Vec3::new(0., -0.1, 0.),
            yaw_radians: FRAC_PI_2,
        },
    )?;
    scene.step(None)?;
    let saved = rider.clone();
    assert!(
        matches!(rider.step(forward(), &scene), Err(Fault::CarryBlocked(hit)) if hit.body == post)
    );
    assert_eq!(rider, saved);
    scene.set_translation(post, [0., 10., 0.])?;
    for limit in [0, 7, 8, 9] {
        rider.set_cast_limit(limit)?;
        let saved = rider.clone();
        assert!(matches!(rider.step(idle, &scene), Err(Fault::CastLimit(n)) if n == limit));
        assert_eq!(rider, saved);
    }
    rider.set_cast_limit(10)?;
    let frame = rider.step(idle, &scene)?;
    assert_eq!(frame.casts, 10);
    assert_eq!(frame.support, Some(deck));
    assert!((frame.carried - Vec3::new(-2., 0., -2.)).length_squared() < 1e-8);
    Ok(())
}

#[test]
fn short_arc_crosses_zero_and_carry_ends_at_jump_or_filter_change() -> Check {
    let mut scene = world();
    let deck = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [4., 0.1, 4.])?;
    let pose = |yaw_radians| KinematicPose {
        translation: Vec3::new(0., -0.1, 0.),
        yaw_radians,
    };
    scene.set_next_kinematic_pose(deck, pose(TAU - 0.05))?;
    scene.step(None)?;
    let mut jumper = actor(Vec3::new(2., 0.301, 0.), 0.);
    let idle = CharacterInput3d::idle();
    jumper.step(idle, &scene)?;
    let mut filtered = RapierCharacter3d::new(
        *jumper.controller(),
        RapierCharacterConfig3d {
            groups: CollisionGroups3d::new(1, 2),
            ..Default::default()
        },
    )?;
    assert_eq!(filtered.step(idle, &scene)?.support, Some(deck));
    scene.set_collision_groups(deck, CollisionGroups3d::new(4, 4))?;
    scene.set_next_kinematic_pose(deck, pose(0.05))?;
    scene.step(None)?;
    let detached = filtered.step(idle, &scene)?;
    assert_eq!((detached.carried, detached.support), (Vec3::ZERO, None));
    let frame = jumper.step(CharacterInput3d::new(Vec2::ZERO, true)?, &scene)?;
    assert_eq!(frame.support, None);
    assert!((frame.carried.z + 2. * 0.1_f32.sin()).abs() < 1e-5);
    scene.set_next_kinematic_pose(deck, pose(0.25))?;
    scene.step(None)?;
    assert_eq!(jumper.step(idle, &scene)?.carried, Vec3::ZERO);
    Ok(())
}

#[test]
fn repeated_revolutions_keep_stationary_riders_at_their_radius() -> Check {
    let mut scene = world();
    let deck = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [3., 0.1, 0.5])?;
    let mut center = actor(Vec3::new(0., 0.301, 0.), 0.);
    let mut rim = actor(Vec3::new(2., 0.301, 0.), 0.5);
    let idle = CharacterInput3d::idle();
    for tick in 0_u16..=3600 {
        let angle = -TAU * f32::from(tick % 360) / 360.;
        scene.set_next_kinematic_pose(
            deck,
            KinematicPose {
                translation: Vec3::new(0., -0.1, 0.),
                yaw_radians: angle,
            },
        )?;
        scene.step(None)?;
        let q = scene.queries(Limits::default())?;
        let stationary = center.step_with_queries(idle, &q)?;
        assert_eq!((stationary.carried, stationary.casts), (Vec3::ZERO, 2));
        let frame = rim.step_with_queries(idle, &q)?;
        assert_eq!(frame.support, Some(deck));
        let expected = Vec3::new(2. * angle.cos(), 0.301, -2. * angle.sin());
        let error = (rim.controller().position() - expected)
            .length_squared()
            .sqrt();
        assert!(error < 0.0005, "tick {tick}, deviation {error}");
    }
    Ok(())
}
