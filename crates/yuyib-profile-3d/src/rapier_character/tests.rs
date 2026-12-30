use super::*;
mod continuous;
mod fixed_tick;
mod impulses;
mod limits;
mod surfaces;
mod tick;
mod tilt;
mod turntable;
use yuyib_character_3d::{
    CharacterControllerConfig3d, CharacterControllerEvent3d, CharacterInput3d,
};
use yuyib_physics::{
    DynamicsBackend3d, DynamicsWorldConfig3d, RapierDynamicsWorld3d, TriangleMesh3d, Vec2,
    queries3d::Limits,
};

fn world() -> RapierDynamicsWorld3d {
    RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz()).unwrap()
}

fn motor(position: Vec3) -> CharacterController3d {
    CharacterController3d::new(
        CharacterControllerConfig3d {
            move_speed: 6.,
            fixed_delta_seconds: 1. / 60.,
            gravity_y: -20.,
            radius: 0.3,
            max_walkable_slope_radians: std::f32::consts::FRAC_PI_4,
            ..Default::default()
        },
        position,
    )
    .unwrap()
}

fn actor(position: Vec3, half_height: f32) -> RapierCharacter3d {
    RapierCharacter3d::new(
        motor(position),
        RapierCharacterConfig3d {
            half_height,
            ..Default::default()
        },
    )
    .unwrap()
}

type Check = Result<(), Box<dyn Error>>;

fn strip(profile: &[(f32, f32)]) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    let mut points = Vec::new();
    let mut faces = Vec::new();
    for &(x, y) in profile {
        let i = points.len() as u32;
        points.extend([[x, y, -2.], [x, y, 2.]]);
        if i != 0 {
            faces.extend([[i - 2, i + 1, i], [i - 2, i - 1, i + 1]]);
        }
    }
    (points, faces)
}

fn forward() -> CharacterInput3d {
    CharacterInput3d::new(Vec2::new(1., 0.), false).unwrap()
}

fn floor_wall_and_jump(half: f32) -> Check {
    let (vertices, faces) = strip(&[(-6., 0.), (2., 0.), (2., 4.)]);
    let mut scene = world();
    let mesh = scene.insert_fixed_trimesh(&vertices, &faces)?;
    let q = scene.queries(Limits::default())?;
    let mut walker = actor(Vec3::new(-1., 2., 0.), half);
    let reference = TriangleMesh3d::from_indexed(
        &vertices
            .into_iter()
            .map(|[x, y, z]| Vec3::new(x, y, z))
            .collect::<Vec<_>>(),
        faces.as_flattened(),
    )?;
    let mut original = *walker.controller();
    for tick in 0..120 {
        let input = if tick < 60 {
            CharacterInput3d::idle()
        } else {
            forward()
        };
        walker.step_with_queries(input, &q)?;
        original.step_on_triangle_mesh(input, &reference)?;
        if tick == 59 {
            assert_eq!(walker.support(), Some(mesh));
        }
    }
    let at = walker.controller().position();
    assert!(walker.controller().is_grounded() && original.is_grounded());
    assert!(
        (at.x - 1.7).abs() <= 0.002 && (at.y - 0.3).abs() <= 0.002,
        "{at:?}"
    );
    assert!((at - original.position()).length_squared().sqrt() <= 0.002);
    walker.step_with_queries(CharacterInput3d::new(Vec2::ZERO, true)?, &q)?;
    assert!(walker.controller().position().y > at.y && walker.support().is_none());
    for _ in 0..90 {
        walker.step_with_queries(CharacterInput3d::idle(), &q)?;
    }
    assert!(walker.controller().is_grounded());
    let saved = *walker.controller();
    let limited = scene.queries(Limits {
        tests: 0,
        ..Default::default()
    })?;
    let error = walker.step_with_queries(forward(), &limited).unwrap_err();
    assert!(matches!(
        error,
        RapierCharacterError3d::Query(QueryError::TestLimit(0))
    ));
    assert_eq!(saved, *walker.controller());
    assert_eq!(walker.support(), Some(mesh));
    Ok(())
}

fn climb(half: f32, rise: f32, ramp: bool, ceiling: bool, pass: bool) -> Check {
    let mut scene = world();
    let profile = if ramp {
        vec![(-5., 0.), (0., 0.), (4., 4. * rise)]
    } else {
        vec![(-5., 0.), (0., 0.), (0., rise), (4., rise)]
    };
    let (vertices, faces) = strip(&profile);
    scene.insert_fixed_trimesh(&vertices, &faces)?;
    if ceiling {
        let (vertices, faces) = strip(&[(-3., 1.7), (3., 1.7)]);
        scene.insert_fixed_trimesh(&vertices, &faces)?;
    }
    scene.step(None)?;
    let q = scene.queries(Limits::default())?;
    let mut walker = actor(Vec3::new(-1., 0.35, 0.), half);
    for _ in 0..15 {
        walker.step_with_queries(CharacterInput3d::idle(), &q)?;
    }
    for _ in 0..30 {
        walker.step_with_queries(forward(), &q)?;
    }
    let at = walker.controller().position();
    assert!(walker.controller().is_grounded(), "ground lost at {at:?}");
    if pass {
        let expected = if ramp {
            at.x * rise + 0.3 * (1. + rise * rise).sqrt()
        } else {
            rise + 0.3
        };
        assert!(
            at.x > 1.5 && (at.y - expected).abs() < 0.002,
            "rise {rise}, at {at:?}"
        );
    } else {
        assert!(at.x < 0. && at.y < 0.303, "climbed {rise} at {at:?}");
    }
    Ok(())
}

fn ride_lift(half: f32) -> Check {
    let mut scene = world();
    let lift = scene.insert_kinematic_position_cuboid([0., -0.125, 0.], [1., 0.125, 1.])?;
    let mut walker = actor(Vec3::new(0., 1., 0.), half);
    let idle = CharacterInput3d::idle();
    let q = scene.queries(Limits::default())?;
    for _ in 0..40 {
        walker.step_with_queries(idle, &q)?;
    }
    assert_eq!(walker.support(), Some(lift));
    for tick in 1..=60 {
        let k = tick as f32 / 60.;
        scene.set_next_kinematic_translation(lift, [2. * k, k - 0.125, 0.])?;
        scene.step(None)?;
        let frame = walker.step(idle, &scene)?;
        assert!((frame.carried.x - 2. / 60.).abs() < 1.0e-5);
        assert_eq!(walker.support(), Some(lift));
        let at = walker.controller().position();
        assert!(
            (at.x - 2. * k).abs() < 0.002 && (at.y - k - 0.3).abs() < 0.002,
            "{tick} {at:?}"
        );
    }
    // Опора продолжает движение под стеной. Нельзя перенести сквозь неё
    // персонажа или частично обновить состояние контроллера.
    let (vertices, faces) = strip(&[(2.4, 1.), (2.4, 4.)]);
    scene.insert_fixed_trimesh(&vertices, &faces)?;
    let saved = *walker.controller();
    let [x, y, z] = scene.translation(lift).unwrap();
    scene.set_next_kinematic_translation(lift, [x + 0.5, y, z])?;
    scene.step(None)?;
    let blocked = walker.step(idle, &scene).unwrap_err();
    assert!(matches!(blocked, RapierCharacterError3d::CarryBlocked(_)));
    assert_eq!(*walker.controller(), saved);
    assert_eq!(walker.support(), Some(lift));
    Ok(())
}

#[test]
fn floor_wall_jump_and_budget() -> Check {
    for h in [0., 0.5] {
        floor_wall_and_jump(h)?;
    }
    Ok(())
}

#[test]
fn ramps_steps_and_headroom() -> Check {
    for h in [0., 0.5] {
        climb(h, 0.5, true, false, true)?;
        climb(h, 2., true, false, false)?;
        climb(h, 0.2, false, false, true)?;
        climb(h, 0.4, false, false, false)?;
    }
    climb(0.5, 0.2, false, true, false)
}

#[test]
fn translating_support_and_obstructed_carry() -> Check {
    for h in [0., 0.5] {
        ride_lift(h)?;
    }
    Ok(())
}

#[test]
fn tiny_input_still_supplies_a_unit_ray() -> Check {
    let mut scene = world();
    let (points, faces) = strip(&[(-2., 0.), (2., 0.)]);
    scene.insert_fixed_trimesh(&points, &faces)?;
    let q = scene.queries(Limits::default())?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    walker.step_with_queries(CharacterInput3d::new(Vec2::new(0.001, 0.), false)?, &q)?;
    assert!(walker.controller().position().x > 0.);
    assert!(walker.controller().is_grounded());
    Ok(())
}

#[test]
fn descending_lift_does_not_cancel_jump() -> Check {
    let mut scene = world();
    let lift = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [1., 0.1, 1.])?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    walker.step(CharacterInput3d::idle(), &scene)?;
    assert_eq!(walker.support(), Some(lift));
    scene.set_next_kinematic_translation(lift, [0., -0.3, 0.])?;
    scene.step(None)?;
    let result = walker.step(CharacterInput3d::new(Vec2::ZERO, true)?, &scene)?;
    assert!(
        result
            .step
            .events()
            .contains(&CharacterControllerEvent3d::Jumped)
    );
    assert!((result.carried.y + 0.2).abs() < 1.0e-5);
    assert!(walker.controller().velocity().y > 5. && walker.support().is_none());
    let last = walker.controller().position().y;
    assert_eq!(
        walker.step(CharacterInput3d::idle(), &scene)?.carried,
        Vec3::ZERO
    );
    assert!(walker.controller().position().y > last);
    Ok(())
}
