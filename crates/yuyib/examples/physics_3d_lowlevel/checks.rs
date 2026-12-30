use super::*;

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
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
    let mesh = scene.insert_fixed_trimesh(&vertices, &faces)?;
    let q = scene.queries(Limits::default())?;
    let mut walker = Walker::new(Vec3::new(-1., 2., 0.), half)?;
    let reference = TriangleMesh3d::from_indexed(
        &vertices
            .into_iter()
            .map(|[x, y, z]| Vec3::new(x, y, z))
            .collect::<Vec<_>>(),
        faces.as_flattened(),
    )?;
    let mut original = walker.controller;
    for tick in 0..120 {
        let input = if tick < 60 {
            CharacterInput3d::idle()
        } else {
            forward()
        };
        walker.step(&q, input, None)?;
        original.step_on_triangle_mesh(input, &reference)?;
        if tick == 59 {
            assert_eq!(walker.support, Some(mesh));
        }
    }
    let at = walker.controller.position();
    assert!(walker.controller.is_grounded() && original.is_grounded());
    assert!(
        (at.x - 1.7).abs() <= 0.002 && (at.y - 0.3).abs() <= 0.002,
        "{at:?}"
    );
    assert!((at - original.position()).length_squared().sqrt() <= 0.002);
    walker.step(&q, CharacterInput3d::new(Vec2::ZERO, true)?, None)?;
    assert!(walker.controller.position().y > at.y && walker.support.is_none());
    for _ in 0..90 {
        walker.step(&q, CharacterInput3d::idle(), None)?;
    }
    assert!(walker.controller.is_grounded());
    let saved = walker.controller;
    let limited = scene.queries(Limits {
        tests: 0,
        ..Default::default()
    })?;
    let error = walker.step(&limited, forward(), None).unwrap_err();
    assert!(error.to_string().contains("narrow-phase"));
    assert_eq!(saved, walker.controller);
    assert_eq!(walker.support, Some(mesh));
    Ok(())
}

fn climb(half: f32, rise: f32, ramp: bool, ceiling: bool, pass: bool) -> Check {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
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
    let mut walker = Walker::new(Vec3::new(-1., 0.35, 0.), half)?;
    for _ in 0..15 {
        walker.step(&q, CharacterInput3d::idle(), None)?;
    }
    for _ in 0..30 {
        walker.step(&q, forward(), None)?;
    }
    let at = walker.controller.position();
    assert!(walker.controller.is_grounded(), "ground lost at {at:?}");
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
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
    let lift = scene.insert_kinematic_position_cuboid([0., -0.125, 0.], [1., 0.125, 1.])?;
    let mut walker = Walker::new(Vec3::new(0., 1., 0.), half)?;
    let idle = CharacterInput3d::idle();
    let q = scene.queries(Limits::default())?;
    for _ in 0..40 {
        walker.step(&q, idle, None)?;
    }
    assert_eq!(walker.support, Some(lift));
    for tick in 1..=60 {
        let [x, y, z] = scene.translation(lift).unwrap();
        let k = tick as f32 / 60.;
        scene.set_next_kinematic_translation(lift, [2. * k, k - 0.125, 0.])?;
        scene.step(None)?;
        let [xx, yy, zz] = scene.translation(lift).unwrap();
        let delta = Vec3::new(xx - x, yy - y, zz - z);
        walker.step(
            &scene.queries(Limits::default())?,
            idle,
            Some((lift, delta)),
        )?;
        assert_eq!(walker.support, Some(lift));
        let at = walker.controller.position();
        assert!(
            (at.x - 2. * k).abs() < 0.002 && (at.y - k - 0.3).abs() < 0.002,
            "{tick} {at:?}"
        );
    }
    // Опора продолжает движение под стеной. Нельзя перенести сквозь неё
    // персонажа или частично обновить состояние контроллера.
    let (vertices, faces) = strip(&[(2.4, 1.), (2.4, 4.)]);
    scene.insert_fixed_trimesh(&vertices, &faces)?;
    let saved = walker.controller;
    let [x, y, z] = scene.translation(lift).unwrap();
    scene.set_next_kinematic_translation(lift, [x + 0.5, y, z])?;
    scene.step(None)?;
    let delta = Vec3::new(scene.translation(lift).unwrap()[0] - x, 0., 0.);
    let blocked = walker
        .step(
            &scene.queries(Limits::default())?,
            idle,
            Some((lift, delta)),
        )
        .unwrap_err();
    assert!(blocked.to_string().contains("blocked platform carry"));
    assert_eq!(walker.controller, saved);
    assert_eq!(walker.support, Some(lift));
    Ok(())
}

pub(crate) fn demo() -> Check {
    for h in [0., 0.5] {
        floor_wall_and_jump(h)?;
        climb(h, 0.5, true, false, true)?;
        climb(h, 2., true, false, false)?;
        climb(h, 0.2, false, false, true)?;
        climb(h, 0.4, false, false, false)?;
        ride_lift(h)?;
    }
    climb(0.5, 0.2, false, true, false)?;
    println!(
        "Rapier 3D OK, sphere and capsule, wall, jump, ramps, steps, headroom, lift, rollback"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_with_collision_uses_backend_geometry() {
        demo().unwrap();
    }

    #[test]
    fn tiny_input_still_supplies_a_unit_ray() -> Check {
        let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
        let (points, faces) = strip(&[(-2., 0.), (2., 0.)]);
        scene.insert_fixed_trimesh(&points, &faces)?;
        let q = scene.queries(Limits::default())?;
        let mut walker = Walker::new(Vec3::new(0., 0.301, 0.), 0.5)?;
        walker.step(
            &q,
            CharacterInput3d::new(Vec2::new(0.001, 0.), false)?,
            None,
        )?;
        assert!(walker.controller.position().x > 0.);
        assert!(walker.controller.is_grounded());
        Ok(())
    }
}
