use super::*;
use yuyib_physics::queries3d::KinematicTransform;

#[test]
fn tilted_turntable_keeps_contacts_across_the_whole_deck() -> Check {
    let mut scene = world();
    let deck = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [8., 0.1, 8.])?;
    let mut sample = Vec::new();
    let idle = CharacterInput3d::idle();
    let q = scene.queries(Limits::default())?;
    for i in 0_u16..256 {
        let x = f32::from(i % 16) - 7.5;
        let z = f32::from(i / 16) - 7.5;
        let mut a = actor(Vec3::new(x, 0.301, z), if i % 2 == 0 { 0.5 } else { 0. });
        assert_eq!(a.step_with_queries(idle, &q)?.support, Some(deck));
        sample.push((a, x, z));
    }
    for tick in 1_u16..=60 {
        let yaw = std::f32::consts::TAU * f32::from(tick) / 60.;
        let roll = yaw.sin() * 0.55;
        let (sy, cy) = (yaw * 0.5).sin_cos();
        let (sr, cr) = (roll * 0.5).sin_cos();
        let sign = if tick % 2 == 0 { 1. } else { -1. };
        let pose = KinematicTransform {
            translation: Vec3::new(0., -0.1, 0.),
            rotation_xyzw: [sy * sr, sy * cr, cy * sr, cy * cr].map(|v| v * sign),
        };
        scene.set_next_kinematic_transform(deck, pose)?;
        scene.step(None)?;
        let q = scene.queries(Limits::default())?;
        for (rider, x, z) in &mut sample {
            let frame = rider.step_with_queries(idle, &q)?;
            let p = rider.controller().position();
            let u = *x * roll.cos() - 0.401 * roll.sin();
            let expected = pose.translation
                + Vec3::new(
                    yaw.cos() * u + yaw.sin() * *z,
                    *x * roll.sin() + 0.401 * roll.cos(),
                    -yaw.sin() * u + yaw.cos() * *z,
                );
            let error = (p - expected).length_squared().sqrt();
            assert_eq!(
                frame.support,
                Some(deck),
                "tick {tick}, x {x}, z {z}, p {p:?}"
            );
            assert!(
                error < 0.001,
                "tick {tick}, x {x}, z {z}, error {error}, p {p:?}"
            );
        }
    }
    Ok(())
}

fn rolled(angle: f32, t: Vec3) -> KinematicTransform {
    let (s, c) = (0.5 * angle).sin_cos();
    KinematicTransform {
        translation: t,
        rotation_xyzw: [0., 0., s, c],
    }
}

#[test]
fn low_roof_blocks_the_tilt_before_commit_and_a_steep_deck_loses_support() -> Check {
    let mut scene = world();
    let deck = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [3., 0.1, 2.])?;
    let roof = scene.insert_fixed_cuboid([1., 2., 0.], [1., 0.05, 1.])?;
    let idle = CharacterInput3d::idle();
    let mut rider = actor(Vec3::new(1.5, 0.301, 0.), 0.5);
    assert_eq!(rider.step(idle, &scene)?.support, Some(deck));
    let before = rider.clone();
    let center = Vec3::new(0., -0.1, 0.);
    scene.set_next_kinematic_transform(deck, rolled(0.5, center))?;
    scene.step(None)?;
    assert!(
        matches!(rider.step(idle,&scene),Err(RapierCharacterError3d::CarryBlocked(hit)) if hit.body==roof)
    );
    assert_eq!(rider, before);
    scene.set_translation(roof, [0., 10., 0.])?;
    assert_eq!(rider.step(idle, &scene)?.support, Some(deck));
    scene.set_next_kinematic_transform(deck, rolled(0.95, center))?;
    scene.step(None)?;
    assert_eq!(rider.step(idle, &scene)?.support, None);
    let dropped = rider.controller().position();
    for _ in 0..15 {
        rider.step(idle, &scene)?;
    }
    assert!(rider.controller().position().y < dropped.y - 0.1);
    Ok(())
}

#[test]
fn walking_up_a_tilt_keeps_the_capsule_upright() -> Check {
    let mut scene = world();
    let deck = scene.insert_kinematic_position_cuboid([0.; 3], [5., 0.1, 2.])?;
    let angle = 0.4_f32;
    scene.set_next_kinematic_transform(deck, rolled(angle, Vec3::ZERO))?;
    scene.step(None)?;
    let mut rider = actor(Vec3::new(0., 0.401 / angle.cos(), 0.), 0.5);
    rider.step(CharacterInput3d::idle(), &scene)?;
    for _ in 0..25 {
        let report = rider.step(forward(), &scene)?;
        assert_eq!(report.support, Some(deck));
        let p = rider.controller().position();
        assert!(
            (p.y * angle.cos() - p.x * angle.sin() - 0.4).abs() < 0.002,
            "{p:?}"
        );
    }
    assert!((rider.controller().position().x - 2.5).abs() < 0.001);
    Ok(())
}

#[test]
fn tilting_deck_carries_the_lower_sphere_without_leaning_the_capsule() -> Check {
    let mut scene = world();
    let deck = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [3., 0.1, 1.])?;
    let mut riders = [0., 0.5].map(|h| actor(Vec3::new(1.5, 0.301, 0.), h));
    let idle = CharacterInput3d::idle();
    for rider in &mut riders {
        assert_eq!(rider.step(idle, &scene)?.support, Some(deck));
    }
    for tick in 1_u16..=240 {
        let t = f32::from(tick) / 60.;
        let angle = 0.6 * (t * std::f32::consts::FRAC_PI_2).sin();
        let center = Vec3::new(0.1 * t, -0.1 + t * 0.25, 0.05 * t);
        scene.set_next_kinematic_transform(deck, rolled(angle, center))?;
        scene.step(None)?;
        let q = scene.queries(Limits::default())?;
        let (s, c) = angle.sin_cos();
        let expected = center + Vec3::new(c * 1.5 - s * 0.401, s * 1.5 + c * 0.401, 0.);
        for rider in &mut riders {
            let step = rider.step_with_queries(idle, &q)?;
            let pos = rider.controller().position();
            assert_eq!(step.support, Some(deck), "tick {tick}, at {pos:?}");
            let error = (pos - expected).length_squared().sqrt();
            assert!(error < 0.001, "tick {tick}, error {error}, at {pos:?}");
        }
    }
    Ok(())
}
