use super::*;
use yuyib_physics::DynamicsFixedStepper3d;

#[derive(Debug, PartialEq)]
struct Sample {
    actor: RapierCharacter3d,
    step: RapierCharacterStep3d,
    lift: [f32; 3],
}

fn replay(hz: u32, rotating: bool) -> Result<Vec<Sample>, Box<dyn Error>> {
    let mut scene = world();
    let lift = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [15., 0.1, 5.])?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    let mut clock = DynamicsFixedStepper3d::hz60();
    let mut samples = Vec::new();
    let mut frozen = 0;
    let mut frames = 0;
    while samples.len() < 120 {
        let steps = clock.drain_steps(1. / hz as f32);
        if steps == 0 {
            frozen += 1;
        }
        for _ in 0..steps {
            let tick = samples.len();
            let t = tick as f32 / 60.;
            if rotating {
                scene.set_next_kinematic_pose(
                    lift,
                    yuyib_physics::queries3d::KinematicPose {
                        translation: Vec3::new(t, t * 0.5 - 0.1, 0.),
                        yaw_radians: t * 0.35,
                    },
                )?;
            } else {
                scene.set_next_kinematic_translation(lift, [t, t * 0.5 - 0.1, 0.])?;
            }
            scene.step(Some(clock.fixed_dt()))?;
            let input = CharacterInput3d::new(Vec2::new(0.5, 0.), tick == 30)?;
            let step = walker.step(input, &scene)?;
            samples.push(Sample {
                actor: walker.clone(),
                step,
                lift: scene.translation(lift).unwrap(),
            });
        }
        let before = walker.clone();
        let lift_before = scene.translation(lift);
        let _visible = (walker.controller().position(), walker.support());
        assert_eq!(clock.drain_steps(0.), 0);
        assert_eq!(walker, before);
        assert_eq!(scene.translation(lift), lift_before);
        frames += 1;
        assert!(frames <= 2 * hz + 1);
    }
    assert_eq!(samples.len(), 120);
    assert_eq!(frozen > 0, hz > 60);
    assert_eq!(samples[0].step.support, Some(lift));
    assert!(
        samples[30]
            .step
            .step
            .events()
            .contains(&CharacterControllerEvent3d::Jumped)
    );
    assert_eq!(samples[119].step.support, Some(lift));
    println!(
        "{hz} Hz, {frames} frames, {frozen} without FixedUpdate, {} fixed ticks",
        samples.len()
    );
    Ok(samples)
}

#[test]
fn presentation_cadence_preserves_every_tick() -> Check {
    for rotating in [false, true] {
        let reference = replay(60, rotating)?;
        for hz in [30, 90, 120, 144, 240] {
            let replayed = replay(hz, rotating)?;
            for (tick, (left, right)) in reference.iter().zip(replayed.iter()).enumerate() {
                assert_eq!(left, right, "{hz} Hz, tick {tick}");
            }
        }
    }
    Ok(())
}

#[test]
fn presentation_cannot_apply_a_pending_platform_target() -> Check {
    let mut scene = world();
    let lift = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [1., 0.1, 1.])?;
    let falling = scene.insert_dynamic_sphere([10., 10., 0.], 0.5)?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    let idle = CharacterInput3d::idle();
    walker.step(idle, &scene)?;
    scene.set_next_kinematic_translation(lift, [1., 0.4, 0.])?;
    let saved = walker.clone();
    for _ in 0..240 {
        let queries = scene.queries(Limits::default())?;
        assert_eq!(
            queries.kinematic_translation(lift, Default::default())?,
            Some(Vec3::new(0., -0.1, 0.))
        );
        assert_eq!(
            walker.controller().position(),
            saved.controller().position()
        );
    }
    assert_eq!(walker, saved);
    assert_eq!(scene.translation(falling), Some([10., 10., 0.]));
    scene.step(None)?;
    let after_step = scene.translation(falling);
    let result = walker.step(idle, &scene)?;
    assert_eq!(result.carried, Vec3::new(1., 0.5, 0.));
    assert_eq!(walker.step(idle, &scene)?.carried, Vec3::ZERO);
    assert_eq!(scene.translation(falling), after_step);
    Ok(())
}

#[test]
fn landing_and_wall_match_the_static_reference_on_the_same_input() -> Check {
    let (vertices, faces) = strip(&[(-8., 0.), (2., 0.), (2., 5.)]);
    let mut scene = world();
    scene.insert_fixed_trimesh(&vertices, &faces)?;
    let reference = TriangleMesh3d::from_indexed(
        &vertices
            .into_iter()
            .map(|[x, y, z]| Vec3::new(x, y, z))
            .collect::<Vec<_>>(),
        faces.as_flattened(),
    )?;
    let mut walker = actor(Vec3::new(-4., 2., 0.), 0.);
    let mut original = *walker.controller();
    let mut max_error = 0.0_f32;
    let mut contact_differences = 0;
    for tick in 0..180 {
        let input =
            CharacterInput3d::new(Vec2::new(if tick >= 50 { 1. } else { 0. }, 0.), tick == 45)?;
        scene.step(None)?;
        walker.step(input, &scene)?;
        original.step_on_triangle_mesh(input, &reference)?;
        let error = (walker.controller().position() - original.position())
            .length_squared()
            .sqrt();
        max_error = max_error.max(error);
        if walker.controller().is_grounded() != original.is_grounded() {
            println!(
                "tick {tick}, actor {:?} {:?}, mesh {:?} {:?}",
                walker.controller().position(),
                walker.controller().velocity(),
                original.position(),
                original.velocity()
            );
            contact_differences += 1;
        }
    }
    println!(
        "180 ticks vs triangle mesh, max distance {max_error:.7} m, different grounded {contact_differences}"
    );
    assert!(max_error < 0.002 && contact_differences == 0);
    Ok(())
}
