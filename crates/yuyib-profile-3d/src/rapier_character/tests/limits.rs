use super::*;
use RapierCharacterError3d as Fault;

#[test]
fn rejects_bad_settings_and_cannot_partially_teleport() -> Check {
    assert!(RapierCharacter3d::is_available());
    let start = Vec3::new(0., 0.301, 0.);
    let c = RapierCharacterConfig3d::default();
    for (field, invalid) in [
        (
            "half_height",
            RapierCharacterConfig3d {
                half_height: f32::NAN,
                ..c
            },
        ),
        (
            "half_height",
            RapierCharacterConfig3d {
                half_height: -1.,
                ..c
            },
        ),
        (
            "step_height",
            RapierCharacterConfig3d {
                step_height: f32::INFINITY,
                ..c
            },
        ),
        (
            "snap_distance",
            RapierCharacterConfig3d {
                snap_distance: -0.1,
                ..c
            },
        ),
        ("skin", RapierCharacterConfig3d { skin: 0., ..c }),
        ("skin", RapierCharacterConfig3d { skin: 0.3, ..c }),
        (
            "skin",
            RapierCharacterConfig3d {
                skin: f32::NAN,
                ..c
            },
        ),
        ("max_casts", RapierCharacterConfig3d { max_casts: 13, ..c }),
        (
            "bounds",
            RapierCharacterConfig3d {
                half_height: f32::MAX,
                ..c
            },
        ),
        (
            "bounds",
            RapierCharacterConfig3d {
                step_height: f32::MAX,
                snap_distance: f32::MAX,
                ..c
            },
        ),
    ] {
        assert!(
            matches!(RapierCharacter3d::new(motor(start),invalid), Err(Fault::InvalidConfig(key)) if key == field)
        );
    }
    let mut scene = world();
    let floor = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [1., 0.1, 1.])?;
    let mut walker = actor(start, 0.5);
    walker.step(CharacterInput3d::idle(), &scene)?;
    let saved = walker.clone();
    assert!(CharacterInput3d::new(Vec2::new(f32::NAN, 0.), false).is_err());
    assert!(matches!(
        walker.set_position(Vec3::new(f32::INFINITY, 0., 0.)),
        Err(Fault::Controller(_))
    ));
    assert_eq!(walker, saved);
    walker.set_position(Vec3::new(4., 4., 4.))?;
    assert_eq!(walker.support(), None);
    assert!(!walker.controller().is_grounded());
    scene.set_next_kinematic_translation(floor, [1., 0., 0.])?;
    scene.step(None)?;
    assert_eq!(walker.step(forward(), &scene)?.carried, Vec3::ZERO);
    let at = walker.controller().position();
    assert_eq!(at, walker.into_controller().position());
    Ok(())
}

#[test]
fn invalid_motion_initial_overlap_and_stale_proxy_do_not_advance() -> Check {
    let mut scene = world();
    scene.insert_fixed_cuboid([0., -0.5, 0.], [8., 0.5, 8.])?;
    let wall = scene.insert_fixed_cuboid([0.3, 1., 0.], [0.2, 1., 1.])?;
    let mut walker = actor(Vec3::new(0., 0.3, 0.), 0.5);
    let saved = walker.clone();
    assert!(
        matches!(walker.step(forward(), &scene), Err(Fault::InitialPenetration(h)) if h.body == wall && h.penetration > 0.19)
    );
    assert_eq!(walker, saved);

    let stale = BodyId3d::from_raw_parts(wall.index(), wall.generation() + 1);
    let mut walker = RapierCharacter3d::new(
        motor(Vec3::new(-1., 1., 0.)),
        RapierCharacterConfig3d {
            exclude: Some(stale),
            ..Default::default()
        },
    )?;
    let saved = walker.clone();
    assert!(
        matches!(walker.step(forward(), &scene), Err(Fault::Query(QueryError::UnknownBody(id))) if id==stale)
    );
    assert_eq!(walker, saved);

    let mut controller = motor(Vec3::new(-1., 1., 0.));
    controller.set_config(CharacterControllerConfig3d {
        move_speed: f32::MAX,
        ..controller.config()
    })?;
    let mut fast = RapierCharacter3d::new(controller, Default::default())?;
    let saved = fast.clone();
    assert!(matches!(
        fast.step(forward(), &scene),
        Err(Fault::InvalidMotion)
    ));
    assert_eq!(fast, saved);
    Ok(())
}

#[test]
fn budgets_stop_before_mutation_even_after_a_successful_carry() -> Check {
    let mut scene = world();
    let lift = scene.insert_kinematic_position_cuboid([0., -0.125, 0.], [2., 0.125, 2.])?;
    let start = Vec3::new(0., 0.301, 0.);
    let mut walker = RapierCharacter3d::new(
        motor(start),
        RapierCharacterConfig3d {
            max_casts: 3,
            ..Default::default()
        },
    )?;
    let idle = CharacterInput3d::idle();
    let first = walker.step(idle, &scene)?;
    assert_eq!(first.casts, 2);
    scene.set_next_kinematic_translation(lift, [0.25, -0.125, 0.])?;
    scene.step(None)?;
    let saved = walker.clone();
    assert!(matches!(
        walker.step(forward(), &scene),
        Err(Fault::CastLimit(3))
    ));
    assert_eq!(walker, saved);
    assert!(matches!(
        scene.queries(Limits {
            colliders: 0,
            ..Default::default()
        }),
        Err(QueryError::ColliderLimit { count: 1, limit: 0 })
    ));
    for (limit, error) in [
        (
            Limits {
                nodes: 0,
                ..Default::default()
            },
            QueryError::NodeLimit(0),
        ),
        (
            Limits {
                tests: 0,
                ..Default::default()
            },
            QueryError::TestLimit(0),
        ),
    ] {
        let q = scene.queries(limit)?;
        assert!(matches!(walker.step_with_queries(idle,&q), Err(Fault::Query(e)) if e==error));
        assert_eq!(walker, saved);
    }
    assert!(matches!(
        walker.set_cast_limit(13),
        Err(Fault::InvalidConfig("max_casts"))
    ));
    assert_eq!(walker, saved);
    walker.set_cast_limit(4)?;
    let report = walker.step(forward(), &scene)?;
    assert_eq!(report.casts, 4);
    assert_eq!(report.carried, Vec3::new(0.25, 0., 0.));
    assert_eq!(report.support, Some(lift));
    assert!(report.stats.nodes >= 4 && report.stats.tests > 0);
    assert!((walker.controller().position().x - 0.35).abs() < 0.001);
    let mut none = RapierCharacter3d::new(
        motor(start),
        RapierCharacterConfig3d {
            max_casts: 0,
            ..Default::default()
        },
    )?;
    assert!(matches!(none.step(idle, &scene), Err(Fault::CastLimit(0))));
    Ok(())
}
