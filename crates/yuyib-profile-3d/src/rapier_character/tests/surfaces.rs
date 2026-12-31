use super::*;
use RapierCharacterError3d as Fault;

#[test]
fn fast_ramp_approach_cannot_skip_a_wall_beyond_the_slope() -> Check {
    let mut scene = world();
    let (vertices, faces) = strip(&[(-2., -1.), (1., 0.5), (9., 0.5)]);
    scene.insert_fixed_trimesh(&vertices, &faces)?;
    scene.insert_fixed_cuboid([4., 1., 0.], [0.02, 0.5, 2.])?;
    let mut motor = motor(Vec3::new(0., 0.337, 0.));
    motor.set_config(CharacterControllerConfig3d {
        move_speed: 360.,
        ..motor.config()
    })?;
    let mut actor = RapierCharacter3d::new(motor, Default::default())?;
    actor.step(CharacterInput3d::idle(), &scene)?;
    assert!(actor.controller().is_grounded());
    actor.step(forward(), &scene)?;
    let at = actor.controller().position();
    assert!(at.x < 4., "crossed the wall at {at:?}");
    Ok(())
}

#[test]
fn near_flat_unwalkable_surface_does_not_launch_actor_sideways() -> Check {
    let mut scene = world();
    let (vertices, faces) = strip(&[(-500., -10.), (500., 10.)]);
    scene.insert_fixed_trimesh(&vertices, &faces)?;
    let mut motor = motor(Vec3::new(0., 5., 0.));
    motor.set_config(CharacterControllerConfig3d {
        max_walkable_slope_radians: 0.01,
        gravity_y: -36000.,
        ..motor.config()
    })?;
    let mut actor = RapierCharacter3d::new(motor, Default::default())?;
    actor.step(CharacterInput3d::idle(), &scene)?;
    let at = actor.controller().position();
    assert!(at.x.abs() < 6. && at.y > 0., "unbounded slide {at:?}");
    Ok(())
}

#[test]
fn resting_contact_works_with_zero_gravity_and_no_snap() -> Check {
    let mut scene = world();
    let floor = scene.insert_fixed_cuboid([0., -0.1, 0.], [1., 0.1, 1.])?;
    let mut controller = motor(Vec3::new(0., 0.3, 0.));
    controller.set_config(CharacterControllerConfig3d {
        gravity_y: 0.,
        ..controller.config()
    })?;
    let mut actor = RapierCharacter3d::new(
        controller,
        RapierCharacterConfig3d {
            snap_distance: 0.,
            ..Default::default()
        },
    )?;
    for _ in 0..4 {
        assert_eq!(
            actor.step(CharacterInput3d::idle(), &scene)?.support,
            Some(floor)
        );
    }
    Ok(())
}

#[test]
fn falling_on_a_steep_face_slides_to_walkable_ground() -> Check {
    let mut scene = world();
    let (vertices, faces) = strip(&[(-5., 0.), (0., 0.), (3., 6.)]);
    scene.insert_fixed_trimesh(&vertices, &faces)?;
    let q = scene.queries(Limits::default())?;
    let mut walker = actor(Vec3::new(1., 4., 0.), 0.5);
    for _ in 0..180 {
        walker.step_with_queries(CharacterInput3d::idle(), &q)?;
        if walker.controller().is_grounded() {
            break;
        }
    }
    let at = walker.controller().position();
    assert!(
        at.x < 0. && (at.y - 0.3).abs() < 0.002 && walker.controller().is_grounded(),
        "{at:?}"
    );
    Ok(())
}

#[test]
fn disabling_steps_preserves_ramps_and_blocks_even_shallow_ledges() -> Check {
    for (profile, pass, height) in [
        (vec![(-5., 0.), (0., 0.), (3., 1.5)], true, 0.),
        (vec![(-5., 0.), (0., 0.), (0., 0.05), (3., 0.05)], false, 0.),
        (
            vec![(-5., 0.), (0., 0.), (0., 0.08), (3., 0.08)],
            false,
            0.04,
        ),
        (
            vec![(-5., 0.), (0., 0.), (0., 0.08), (3., 0.08)],
            true,
            0.08,
        ),
    ] {
        let mut scene = world();
        let (points, faces) = strip(&profile);
        scene.insert_fixed_trimesh(&points, &faces)?;
        let q = scene.queries(Limits::default())?;
        let mut walker = RapierCharacter3d::new(
            motor(Vec3::new(-1., 0.301, 0.)),
            RapierCharacterConfig3d {
                step_height: height,
                ..Default::default()
            },
        )?;
        walker.step_with_queries(CharacterInput3d::idle(), &q)?;
        for _ in 0..24 {
            walker.step_with_queries(forward(), &q)?;
        }
        let p = walker.controller().position();
        assert_eq!(p.x > 1., pass, "{profile:?}, limit {height}, {p:?}");
        assert!(walker.controller().is_grounded());
    }
    Ok(())
}

#[test]
fn wall_preserves_tangential_motion_and_a_drop_loses_support() -> Check {
    let mut scene = world();
    let floor = scene.insert_fixed_cuboid([0., -0.1, 0.], [2., 0.1, 1.])?;
    let wall = scene.insert_fixed_cuboid([0.4, 1., 0.], [0.1, 1., 3.])?;
    let mut walker = actor(Vec3::new(-0.001, 0.301, 0.), 0.5);
    walker.step(CharacterInput3d::idle(), &scene)?;
    let diagonal = CharacterInput3d::new(Vec2::new(0.6, 0.8), false)?;
    for tick in 1..=12 {
        let step = walker.step(diagonal, &scene)?;
        assert_eq!(step.support, Some(floor));
        assert_eq!(step.blocked, Some(wall));
        let p = walker.controller().position();
        assert!(
            p.x <= 0.001 && (p.z - 0.08 * tick as f32).abs() < 0.001,
            "{p:?}"
        );
    }
    for _ in 0..24 {
        let before = *walker.controller();
        walker.step(diagonal, &scene)?;
        if !before.is_grounded() {
            assert!(walker.controller().velocity().y < before.velocity().y);
        }
    }
    assert_eq!(walker.support(), None);
    assert!(walker.controller().position().y < -0.5);
    Ok(())
}

#[test]
fn filters_keep_sensors_dynamic_bodies_and_proxy_out_of_lift_carry() -> Check {
    let mut scene = world();
    let floor = scene.insert_fixed_cuboid([0., -0.6, 0.], [6., 0.1, 6.])?;
    let platform = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [1., 0.1, 1.])?;
    let proxy = scene.insert_kinematic_position_sphere([0., 0.3, 0.], 0.3)?;
    scene.insert_trigger_cuboid([0., 1., 0.], [4., 2., 4.])?;
    scene.insert_dynamic_sphere([0., 0.6, 0.], 0.2)?;
    let wrong_membership = scene.insert_fixed_cuboid([0., 0.5, 0.], [0.1; 3])?;
    let wrong_filter = scene.insert_fixed_cuboid([0., 0.7, 0.], [0.1; 3])?;
    scene.set_collision_groups(wrong_membership, CollisionGroups3d::new(4, 1))?;
    scene.set_collision_groups(wrong_filter, CollisionGroups3d::new(2, 8))?;
    scene.set_collision_groups(platform, CollisionGroups3d::new(2, 1))?;
    let start = motor(Vec3::new(0., 0.301, 0.));
    let config = RapierCharacterConfig3d {
        exclude: Some(proxy),
        groups: CollisionGroups3d::new(1, 2),
        half_height: 0.5,
        ..Default::default()
    };
    let mut walker = RapierCharacter3d::new(start, config)?;
    let mut fixed = RapierCharacter3d::new(
        start,
        RapierCharacterConfig3d {
            include_kinematics: false,
            ..config
        },
    )?;
    let idle = CharacterInput3d::idle();
    let q = scene.queries(Limits::default())?;
    for _ in 0..30 {
        walker.step_with_queries(idle, &q)?;
        fixed.step_with_queries(idle, &q)?;
    }
    assert_eq!(walker.support(), Some(platform));
    assert_eq!(fixed.support(), Some(floor));
    scene.set_next_kinematic_translation(platform, [0.5, 0., 0.])?;
    scene.step(None)?;
    assert_eq!(walker.step(idle, &scene)?.carried, Vec3::new(0.5, 0.1, 0.));
    scene.set_collision_groups(platform, CollisionGroups3d::new(4, 4))?;
    scene.set_next_kinematic_translation(platform, [1., 0., 0.])?;
    scene.step(None)?;
    let next = walker.step(idle, &scene)?;
    assert_eq!(next.carried, Vec3::ZERO);
    assert_eq!(next.support, None);
    Ok(())
}

#[test]
fn lift_under_ceiling_rejects_the_whole_move_including_input() -> Check {
    let mut scene = world();
    let lift = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [1., 0.1, 1.])?;
    let roof = scene.insert_fixed_cuboid([0., 2., 0.], [2., 0.1, 2.])?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    walker.step(CharacterInput3d::idle(), &scene)?;
    let saved = walker.clone();
    scene.set_next_kinematic_translation(lift, [0., 0.4, 0.])?;
    scene.step(None)?;
    assert!(matches!(walker.step(forward(), &scene),Err(Fault::CarryBlocked(h)) if h.body==roof));
    assert_eq!(walker, saved);
    scene.set_translation(roof, [0., 4., 0.])?;
    let report = walker.step(forward(), &scene)?;
    assert_eq!(report.carried, Vec3::new(0., 0.5, 0.));
    assert_eq!(report.support, Some(lift));
    Ok(())
}

#[test]
fn fast_thin_wall_and_diagonal_midair_obstacle_stop_both_shapes() -> Check {
    for h in [0., 0.5] {
        let mut scene = world();
        let (vertices, faces) = strip(&[(2., -1.), (2., 6.)]);
        let wall = scene.insert_fixed_trimesh(&vertices, &faces)?;
        let mut controller = motor(Vec3::new(-2., 1., 0.));
        controller.set_config(CharacterControllerConfig3d {
            move_speed: 1200.,
            ..controller.config()
        })?;
        let mut walker = RapierCharacter3d::new(
            controller,
            RapierCharacterConfig3d {
                half_height: h,
                ..Default::default()
            },
        )?;
        let frame = walker.step(forward(), &scene)?;
        assert_eq!(frame.blocked, Some(wall));
        assert!((walker.controller().position().x - 1.699).abs() < 0.001);

        let mut scene = world();
        let obstacle = scene.insert_fixed_cuboid([5., 5., 0.], [0.01, 0.05, 1.])?;
        let mut controller = motor(Vec3::new(0., 10., 0.));
        controller.set_config(CharacterControllerConfig3d {
            move_speed: 600.,
            gravity_y: -36000.,
            ..controller.config()
        })?;
        let mut walker = RapierCharacter3d::new(
            controller,
            RapierCharacterConfig3d {
                half_height: h,
                ..Default::default()
            },
        )?;
        let frame = walker.step(forward(), &scene)?;
        assert!(
            frame.support == Some(obstacle) || frame.blocked == Some(obstacle),
            "{frame:?}"
        );
        assert!(walker.controller().position().x < 5.);
    }
    Ok(())
}

#[test]
fn jump_hits_a_low_ceiling_and_falls_back_to_the_floor() -> Check {
    let mut scene = world();
    let ground = scene.insert_fixed_cuboid([0., -0.5, 0.], [2., 0.5, 2.])?;
    let roof = scene.insert_fixed_cuboid([0., 1.75, 0.], [2., 0.05, 2.])?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    walker.step(CharacterInput3d::idle(), &scene)?;
    let frame = walker.step(CharacterInput3d::new(Vec2::ZERO, true)?, &scene)?;
    assert_eq!(frame.ceiling, Some(roof));
    assert_eq!(frame.support, None);
    assert!(walker.controller().position().y < 0.4);
    assert_eq!(walker.controller().velocity().y, 0.);
    for _ in 0..30 {
        walker.step(CharacterInput3d::idle(), &scene)?;
    }
    assert_eq!(walker.support(), Some(ground));
    Ok(())
}
