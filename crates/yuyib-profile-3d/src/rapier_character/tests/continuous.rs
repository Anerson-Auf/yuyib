use super::*;

fn isolated() -> RapierDynamicsWorld3d {
    RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        ..DynamicsWorldConfig3d::earth_60hz()
    })
    .unwrap()
}
fn options() -> RapierContactConfig3d {
    RapierContactConfig3d {
        impulse: RapierImpulseConfig3d {
            mass: 1.,
            max_impulse: 500.,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn passenger_takes_a_dynamic_lift_and_jumps_off() -> Check {
    let mut scene = isolated();
    let id = scene.insert_dynamic_cuboid([0., -0.1, 0.], [2., 0.1, 2.])?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    let idle = CharacterInput3d::idle();
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let landed = walker.step_continuous(idle, &mut frame, options())?;
    assert_eq!(walker.support(), Some(id), "{landed:?}");
    scene.set_linear_velocity(id, [3., 1., 0.])?;
    for _ in 0..30 {
        let mut frame = scene.step_with_motion(None, Limits::default())?;
        let report = walker.step_continuous(idle, &mut frame, options())?;
        assert_eq!(walker.support(), Some(id), "{report:?}");
        assert!(report.impacts.is_empty(), "{report:?}");
        assert!((report.result.motion.carried.x - 0.05).abs() < 0.0001);
    }
    let at = walker.controller().position();
    assert!(
        (at.x - 1.5).abs() < 0.001 && (at.y - 0.801).abs() < 0.001,
        "{at:?}"
    );
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    walker.step_continuous(
        CharacterInput3d::new(Vec2::new(0., 0.), true)?,
        &mut frame,
        options(),
    )?;
    assert_eq!(walker.support(), None);
    Ok(())
}

#[test]
fn riders_follow_real_angular_motion_and_never_teleports() -> Check {
    let mut scene = isolated();
    let deck = scene.insert_dynamic_cuboid([0., -0.1, 0.], [2., 0.1, 2.])?;
    let mut walker = actor(Vec3::new(1.25, 0.301, 0.), 0.5);
    let idle = CharacterInput3d::idle();
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    walker.step_continuous(idle, &mut frame, options())?;
    let point = walker.controller().position();
    scene.apply_impulse_at_point(deck, Vec3::new(0., 2., 6.), Vec3::new(1.5, -0.1, 0.))?;
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let (a, b) = frame
        .poses(deck, yuyib_physics::queries3d::Filter::default())?
        .unwrap();
    assert_ne!(a.rotation_xyzw, b.rotation_xyzw);
    let expected = a.point_motion(b, point)?.displacement_at(1.);
    let report = walker.step_continuous(idle, &mut frame, options())?;
    assert_eq!(walker.support(), Some(deck), "{report:?}");
    assert!((expected - report.result.motion.carried).length_squared() < 1e-10);
    assert!((point + expected - walker.controller().position()).length_squared() < 1e-6);
    let here = walker.controller().position();
    scene.set_translation(deck, [100., 0., 0.])?;
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let report = walker.step_continuous(idle, &mut frame, options())?;
    assert_eq!(walker.support(), None);
    assert_eq!(report.result.motion.carried, Vec3::ZERO);
    assert_eq!(walker.controller().position().x, here.x);
    Ok(())
}

#[test]
fn rising_dynamic_deck_lands_once_then_supplies_vertical_motion() -> Check {
    let mut scene = isolated();
    let deck = scene.insert_dynamic_cuboid([0., -1., 0.], [2., 0.1, 2.])?;
    scene.set_linear_velocity(deck, [0., 90., 0.])?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    let idle = CharacterInput3d::idle();
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let report = walker.step_continuous(idle, &mut frame, options())?;
    assert_eq!(report.impacts.len(), 1);
    assert_eq!(report.result.exchanges.len(), 1);
    assert!(walker.controller().is_grounded(), "{report:?}");
    assert_eq!(walker.support(), Some(deck));
    assert_eq!(walker.controller().velocity().y, 0.);
    let vy = frame.world().dynamic_motion(deck)?.linear_velocity.y;
    assert!((0.0..90.).contains(&vy));
    let before = walker.controller().position().y;
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let second = walker.step_continuous(idle, &mut frame, options())?;
    assert!(second.impacts.is_empty(), "{second:?}");
    assert!((walker.controller().position().y - before - vy / 60.).abs() < 1e-4);
    Ok(())
}

#[test]
fn simultaneous_contacts_are_atomic_and_retry_the_same_poses() -> Check {
    use RapierCharacterError3d as Fault;
    let mut scene = isolated();
    let idle = CharacterInput3d::idle();
    scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 4.])?;
    let a = scene.insert_dynamic_sphere([-2., 0.501, 0.], 0.2)?;
    let b = scene.insert_dynamic_sphere([-2., 1.101, 0.], 0.2)?;
    for body in [a, b] {
        scene.set_linear_velocity(body, [240., 0., 0.])?;
    }
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    walker.step(idle, &scene)?;
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let initial = walker.clone();
    let av = frame.world().dynamic_motion(a)?;
    let bv = frame.world().dynamic_motion(b)?;
    let mut limited = options();
    limited.max_contacts = 1;
    assert!(matches!(
        walker.step_continuous(idle, &mut frame, limited),
        Err(Fault::ContactLimit { limit: 1, .. })
    ));
    limited = options();
    limited.impulse.max_impulse = 0.;
    assert!(matches!(
        walker.step_continuous(idle, &mut frame, limited),
        Err(Fault::ImpulseLimit { .. })
    ));
    walker.set_cast_limit(4)?;
    assert!(matches!(
        walker.step_continuous(idle, &mut frame, options()),
        Err(Fault::CastLimit(4))
    ));
    walker.set_cast_limit(RapierCharacterConfig3d::MAX_CASTS)?;
    assert_eq!(walker, initial);
    assert_eq!(frame.world().dynamic_motion(a)?, av);
    assert_eq!(frame.world().dynamic_motion(b)?, bv);
    let result = walker.step_continuous(idle, &mut frame, options())?;
    assert_eq!(result.impacts.len(), 2);
    assert_eq!(result.impacts[0].hit.body, a);
    assert_eq!(result.impacts[1].hit.body, b);
    assert_eq!(result.result.exchanges.len(), 2);
    assert!(frame.world().dynamic_motion(a)?.linear_velocity.x < 20.);
    assert!(frame.world().dynamic_motion(b)?.linear_velocity.x < 20.);
    Ok(())
}

#[test]
fn crossing_kinematic_wall_cannot_push_through_fixed_wall() -> Check {
    let mut scene = isolated();
    let barrier = scene.insert_fixed_cuboid([1., 1., 0.], [0.02, 2., 2.])?;
    let wall = scene.insert_kinematic_position_cuboid([-2., 1., 0.], [0.04, 2., 2.])?;
    scene.set_collision_groups(wall, CollisionGroups3d::new(2, 2))?;
    scene.set_next_kinematic_translation(wall, [2., 1., 0.])?;
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let mut walker = actor(Vec3::new(0., 0.3, 0.), 0.5);
    let before = walker.clone();
    let idle = CharacterInput3d::idle();
    let error = walker
        .step_continuous(idle, &mut frame, options())
        .unwrap_err();
    assert!(
        matches!(error,RapierCharacterError3d::ReactionBlocked(hit) if hit.body==barrier),
        "{error:?}"
    );
    assert_eq!(walker, before);
    for mut config in [
        RapierCharacterConfig3d {
            include_kinematics: false,
            ..Default::default()
        },
        RapierCharacterConfig3d {
            groups: CollisionGroups3d::new(1, 1),
            ..Default::default()
        },
        RapierCharacterConfig3d {
            exclude: Some(wall),
            ..Default::default()
        },
    ] {
        config.half_height = 0.5;
        let mut other = RapierCharacter3d::new(motor(walker.controller().position()), config)?;
        let result = other.step_continuous(idle, &mut frame, options())?;
        assert!(result.impacts.is_empty(), "{result:?}");
        assert_eq!(other.controller().position().x, 0.);
    }
    let mut wrong = scene.step_with_motion(Some(1. / 30.), Limits::default())?;
    assert!(matches!(
        walker.step_continuous(idle, &mut wrong, options()),
        Err(RapierCharacterError3d::InvalidConfig("fixed_delta_seconds"))
    ));
    assert_eq!(walker, before);
    Ok(())
}

#[test]
fn rotating_bar_keeps_the_capsule_on_the_contact_side() -> Check {
    let mut scene = isolated();
    let bar = scene.insert_kinematic_position_cuboid([0., 0.8, 0.], [2., 0.2, 0.06])?;
    scene.set_next_kinematic_pose(
        bar,
        yuyib_physics::queries3d::KinematicPose {
            translation: Vec3::new(0., 0.8, 0.),
            yaw_radians: std::f32::consts::FRAC_PI_2,
        },
    )?;
    let mut walker = actor(Vec3::new(1., 0.3, -1.), 0.5);
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let hit = walker.step_continuous(CharacterInput3d::idle(), &mut frame, options())?;
    assert_eq!(hit.impacts.len(), 1);
    assert!(hit.result.exchanges.is_empty(), "{hit:?}");
    let pos = walker.controller().position();
    assert!(pos.x <= -0.36, "capsule crossed the bar, end {pos:?}");
    Ok(())
}

#[test]
fn passenger_hit_mid_ascent_keeps_the_rest_of_the_lift_motion() -> Check {
    let mut scene = isolated();
    let deck = scene.insert_dynamic_cuboid([0., -0.1, 0.], [5., 0.1, 2.])?;
    let idle = CharacterInput3d::idle();
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    walker.step_continuous(idle, &mut frame, options())?;
    scene.set_linear_velocity(deck, [0., 6., 0.])?;
    let ball = scene.insert_dynamic_sphere([-2., 0.801, 0.], 0.2)?;
    scene.set_linear_velocity(ball, [240., 0., 0.])?;
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let response = walker.step_continuous(idle, &mut frame, options())?;
    assert!(response.result.exchanges[0].friction_impulse().y.abs() > 0.);
    assert_eq!(response.impacts.len(), 1);
    assert_eq!(response.impacts[0].hit.body, ball);
    assert_eq!(walker.support(), Some(deck));
    let end = walker.controller().position();
    assert!(
        (end.x - 2.501).abs() < 0.0001 && (end.y - 0.401).abs() < 0.0001,
        "{end:?}"
    );
    Ok(())
}

#[test]
fn same_motion_and_contacts_at_different_presentation_rates() -> Check {
    use yuyib_physics::DynamicsFixedStepper3d;
    type Sample = (RapierCharacter3d, RapierContinuousStep3d);
    fn replay(hz: u16) -> Result<Vec<Sample>, Box<dyn Error>> {
        let mut scene = isolated();
        let deck = scene.insert_dynamic_cuboid([0., -0.1, 0.], [8., 0.1, 2.])?;
        let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
        let mut steps = Vec::new();
        let mut clock = DynamicsFixedStepper3d::hz60();
        for _ in 0..=hz {
            let count = clock.drain_steps(1. / f32::from(hz));
            for _ in 0..count {
                if steps.len() == 60 {
                    break;
                }
                if steps.len() == 1 {
                    scene.set_linear_velocity(deck, [1., 0.5, 0.])?;
                }
                if steps.len() == 30 {
                    let p = walker.controller().position();
                    let ball = scene.insert_dynamic_sphere([p.x - 2., p.y + 0.5, p.z], 0.2)?;
                    scene.set_linear_velocity(ball, [240., 0., 0.])?;
                }
                let mut frame = scene.step_with_motion(None, Limits::default())?;
                let report =
                    walker.step_continuous(CharacterInput3d::idle(), &mut frame, options())?;
                steps.push((walker.clone(), report));
            }
        }
        assert_eq!(steps.len(), 60);
        assert_eq!(steps[30].1.result.exchanges.len(), 1);
        assert_eq!(steps[59].0.support(), Some(deck));
        Ok(steps)
    }
    let reference = replay(60)?;
    for hz in [30, 144, 240] {
        assert_eq!(replay(hz)?, reference);
    }
    Ok(())
}

#[test]
fn fast_sphere_cannot_pass_through_an_idle_capsule() -> Check {
    let mut scene = isolated();
    scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 4.])?;
    let id = scene.insert_dynamic_sphere([-2., 0.801, 0.], 0.2)?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    walker.step(CharacterInput3d::idle(), &scene)?;
    scene.set_linear_velocity(id, [240., 0., 0.])?;
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let report = walker.step_continuous(CharacterInput3d::idle(), &mut frame, options())?;
    assert_eq!(report.impacts.len(), 1);
    assert!((report.impacts[0].fraction - 0.37475).abs() < 0.0001);
    assert!(walker.controller().position().x > 2.5, "{report:?}");
    assert!(frame.world().dynamic_motion(id)?.linear_velocity.x < 10.);
    Ok(())
}
