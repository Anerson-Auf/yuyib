use super::*;
mod multiple;

fn isolated() -> RapierDynamicsWorld3d {
    RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        ..DynamicsWorldConfig3d::earth_60hz()
    })
    .unwrap()
}

fn setup(x: f32) -> (RapierDynamicsWorld3d, BodyId3d, RapierCharacter3d) {
    let mut scene = isolated();
    let floor = scene
        .insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 2.])
        .unwrap();
    let prop = scene
        .insert_dynamic_cuboid([x, 0.801, 0.], [0.5; 3])
        .unwrap();
    scene.step(None).unwrap();
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    assert_eq!(
        walker
            .step(CharacterInput3d::idle(), &scene)
            .unwrap()
            .support,
        Some(floor)
    );
    (scene, prop, walker)
}

fn equal() -> RapierImpulseConfig3d {
    RapierImpulseConfig3d {
        mass: 1.,
        ..Default::default()
    }
}

#[test]
fn transfer_in_both_directions_on_a_live_world() -> Check {
    for restitution in [0., 1.] {
        let options = RapierImpulseConfig3d {
            restitution,
            ..equal()
        };
        let (mut scene, prop, mut walker) = setup(0.85);
        let floor = walker.support();
        let report = walker.step_with_impulses(forward(), &mut scene, options)?;
        let hit = report.exchange.unwrap();
        let speed = 3. * (1. + restitution);
        let motion = scene.dynamic_motion(prop)?;
        assert_eq!(hit.hit.body, prop);
        assert!(
            (motion.linear_velocity.x - speed).abs() < 0.001,
            "{report:?} {motion:?}"
        );
        assert!((walker.controller().velocity().x + motion.linear_velocity.x - 6.).abs() < 0.001);
        assert_eq!(walker.support(), floor, "{report:?}");
        assert!((walker.controller().position().x - 0.049).abs() < 0.001);
        assert!(
            report
                .motion
                .step
                .events()
                .contains(&CharacterControllerEvent3d::Collided)
        );
        assert_eq!(scene.translation(prop).unwrap()[0], 0.85);
        scene.step(None)?;
        assert!((scene.translation(prop).unwrap()[0] - 0.85 - speed / 60.).abs() < 0.001);

        let (mut scene, prop, mut walker) = setup(0.88);
        scene.set_linear_velocity(prop, [-6., 0., 0.])?;
        scene.step(None)?;
        let frame = walker.step_with_impulses(CharacterInput3d::idle(), &mut scene, options)?;
        let left = scene.dynamic_motion(prop)?.linear_velocity.x;
        assert!(
            (walker.controller().velocity().x + speed).abs() < 0.001,
            "{frame:?}"
        );
        assert!((left + 6. - speed).abs() < 0.001);
        assert!((walker.controller().position().x + 0.021 + speed / 60.).abs() < 0.001);
        let again = walker.step_with_impulses(CharacterInput3d::idle(), &mut scene, options)?;
        assert!(again.exchange.is_none());
    }
    Ok(())
}

#[test]
fn failed_after_contact_keeps_both_sides_and_can_retry() -> Check {
    let (mut scene, prop, mut walker) = setup(0.85);
    let motion = scene.dynamic_motion(prop)?;
    let before = walker.clone();
    let limited = RapierImpulseConfig3d {
        max_impulse: 2.,
        ..equal()
    };
    assert!(matches!(
        walker.step_with_impulses(forward(), &mut scene, limited),
        Err(RapierCharacterError3d::ImpulseLimit { .. })
    ));
    assert_eq!(walker, before);
    assert_eq!(scene.dynamic_motion(prop)?, motion);
    walker.set_cast_limit(4)?;
    let before = walker.clone();
    assert!(matches!(
        walker.step_with_impulses(forward(), &mut scene, equal()),
        Err(RapierCharacterError3d::CastLimit(4))
    ));
    assert_eq!(walker, before);
    assert_eq!(scene.dynamic_motion(prop)?, motion);
    walker.set_cast_limit(12)?;
    let hit = walker
        .step_with_impulses(forward(), &mut scene, equal())?
        .exchange
        .unwrap();
    assert_eq!(hit.hit.body, prop);
    assert!((scene.dynamic_motion(prop)?.linear_velocity.x - 3.).abs() < 0.001);
    Ok(())
}

#[test]
fn reaction_cannot_cross_a_wall_or_another_dynamic_body() -> Check {
    for wall in [false, true] {
        let (mut scene, prop, mut walker) = setup(0.78);
        scene.set_linear_velocity(prop, [-6., 0., 0.])?;
        let blocker = if wall {
            scene.insert_fixed_cuboid([-0.38, 0.8, 0.], [0.05, 0.8, 1.])?
        } else {
            scene.insert_dynamic_cuboid([-0.85, 0.8, 0.], [0.5; 3])?
        };
        let before = walker.clone();
        let motion = scene.dynamic_motion(prop)?;
        let result = walker.step_with_impulses(CharacterInput3d::idle(), &mut scene, equal());
        assert!(
            matches!(result,Err(RapierCharacterError3d::ReactionBlocked(hit)) if hit.body==blocker),
            "{result:?}"
        );
        assert_eq!(walker, before);
        assert_eq!(scene.dynamic_motion(prop)?, motion);
        if !wall {
            assert_eq!(scene.dynamic_motion(blocker)?.linear_velocity, Vec3::ZERO);
        }
    }
    Ok(())
}

#[test]
fn free_fall_meets_a_rising_body_and_keeps_vertical_rebound() -> Check {
    let mut scene = isolated();
    let prop = scene.insert_dynamic_cuboid([0., -0.52, 0.], [0.5; 3])?;
    scene.set_linear_velocity(prop, [0., 3., 0.])?;
    scene.step(None)?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
    let response = walker.step_with_impulses(CharacterInput3d::idle(), &mut scene, equal())?;
    let transfer = response.exchange.unwrap();
    let upward = (3. - 20. / 60.) * 0.5;
    assert!(
        (walker.controller().velocity().y - upward).abs() < 0.0001,
        "{transfer:?}"
    );
    assert!((scene.dynamic_motion(prop)?.linear_velocity.y - upward).abs() < 0.0001);
    let at = walker.controller().position();
    assert!(at.y > 0.35 && walker.support().is_none());
    walker.step(CharacterInput3d::idle(), &scene)?;
    assert!(walker.controller().position().y > at.y);
    Ok(())
}

#[test]
fn high_speed_uses_the_swept_path_and_never_hits_through_the_wall() -> Check {
    for blocked in [false, true] {
        let (mut scene, prop, _) = setup(2.);
        let mut walker = RapierCharacter3d::new(
            CharacterController3d::new(
                CharacterControllerConfig3d {
                    move_speed: 240.,
                    radius: 0.3,
                    ..Default::default()
                },
                Vec3::new(0., 0.301, 0.),
            )?,
            RapierCharacterConfig3d::default(),
        )?;
        if blocked {
            scene.insert_fixed_cuboid([0.6, 1., 0.], [0.02, 1., 2.])?;
        }
        walker.step(CharacterInput3d::idle(), &scene)?;
        let frame = walker.step_with_impulses(
            forward(),
            &mut scene,
            RapierImpulseConfig3d {
                max_impulse: 500.,
                ..equal()
            },
        )?;
        let speed = scene.dynamic_motion(prop)?.linear_velocity.x;
        if blocked {
            assert!(frame.exchange.is_none());
            assert!(walker.controller().position().x < 0.3);
            assert_eq!(speed, 0.);
        } else {
            assert_eq!(frame.exchange.unwrap().hit.body, prop);
            assert!(walker.controller().position().x < 1.25);
            // Удар на полметра ниже центра. Обратная инерция единичного куба равна 6.
            let impulse = 240. / (1. + 1. + 6. * 0.5 * 0.5);
            assert!((speed - impulse).abs() < 0.001, "{frame:?} {speed}");
            let spin = scene.dynamic_motion(prop)?.angular_velocity;
            assert!(
                spin.y.abs() < 0.001 && (spin.z - 3. * impulse).abs() < 0.001,
                "{spin:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn filters_and_probes_leave_unselected_props_alone() -> Check {
    let (mut scene, prop, mut walker) = setup(0.85);
    let proxy = scene.insert_dynamic_sphere([0., 0.8, 0.], 0.2)?;
    let hidden = scene.insert_dynamic_cuboid([0., -0.10, 0.], [1., 0.08, 1.])?;
    scene.insert_trigger_cuboid([0.1, 0.8, 0.], [0.1; 3])?;
    walker.config.groups = CollisionGroups3d::new(1, 2);
    walker.config.exclude = Some(proxy);
    let initial = walker.clone();
    for groups in [CollisionGroups3d::new(4, 1), CollisionGroups3d::new(2, 8)] {
        scene.set_collision_groups(prop, groups)?;
        let mut trial = initial.clone();
        let step = trial.step_with_impulses(forward(), &mut scene, equal())?;
        assert!(step.exchange.is_none());
        assert!((trial.controller().position().x - 0.1).abs() < 1e-5);
    }
    scene.set_collision_groups(prop, CollisionGroups3d::new(2, 1))?;
    let mut old = initial.clone();
    old.step(forward(), &scene)?;
    assert!((old.controller().position().x - 0.1).abs() < 1e-5);
    assert_eq!(scene.dynamic_motion(prop)?.linear_velocity, Vec3::ZERO);
    let step = walker.step_with_impulses(forward(), &mut scene, equal())?;
    assert_eq!(step.exchange.unwrap().hit.body, prop);
    for id in [proxy, hidden] {
        assert_eq!(scene.dynamic_motion(id)?.linear_velocity, Vec3::ZERO);
    }
    Ok(())
}

#[test]
fn impulse_settings_query_limits_and_deep_overlap_are_atomic() -> Check {
    let (mut scene, prop, mut walker) = setup(0.6);
    let state = scene.dynamic_motion(prop)?;
    let before = walker.clone();
    for options in [
        RapierImpulseConfig3d {
            mass: f32::NAN,
            ..equal()
        },
        RapierImpulseConfig3d {
            mass: -1.,
            ..equal()
        },
        RapierImpulseConfig3d {
            restitution: 1.1,
            ..equal()
        },
        RapierImpulseConfig3d {
            max_penetration: -0.01,
            ..equal()
        },
        RapierImpulseConfig3d {
            max_impulse: f32::INFINITY,
            ..equal()
        },
    ] {
        assert!(matches!(
            walker.step_with_impulses(forward(), &mut scene, options),
            Err(RapierCharacterError3d::InvalidConfig(_))
        ));
    }
    let constrained = RapierImpulseConfig3d {
        limits: Limits {
            colliders: 1,
            ..Default::default()
        },
        ..equal()
    };
    assert!(matches!(
        walker.step_with_impulses(forward(), &mut scene, constrained),
        Err(RapierCharacterError3d::Query(
            QueryError::ColliderLimit { .. }
        ))
    ));
    assert!(
        matches!(walker.step_with_impulses(forward(),&mut scene,equal()),Err(RapierCharacterError3d::InitialPenetration(h)) if h.body==prop)
    );
    assert_eq!(walker, before);
    assert_eq!(scene.dynamic_motion(prop)?, state);
    Ok(())
}

#[test]
fn grounded_sphere_can_be_pushed_without_driving_the_actor_into_the_floor() -> Check {
    let mut scene = isolated();
    let floor = scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 2.])?;
    let ball = scene.insert_dynamic_sphere([0.82, 0.501, 0.], 0.5)?;
    let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.);
    walker.step(CharacterInput3d::idle(), &scene)?;
    let result = walker.step_with_impulses(forward(), &mut scene, equal())?;
    assert_eq!(result.motion.support, Some(floor));
    assert_eq!(result.motion.ceiling, None);
    assert_eq!(result.exchange.unwrap().hit.body, ball);
    assert!(walker.controller().position().y >= 0.3);
    assert!(scene.dynamic_motion(ball)?.linear_velocity.x > 0.);
    Ok(())
}

#[test]
fn presentation_rate_does_not_repeat_impulses() -> Check {
    use yuyib_physics::{DynamicsFixedStepper3d, queries3d::DynamicMotion};
    #[derive(Debug, PartialEq)]
    struct Sample {
        actor: RapierCharacter3d,
        step: RapierImpulseStep3d,
        center: [f32; 3],
        prop: DynamicMotion,
    }
    fn replay(hz: u16) -> Result<Vec<Sample>, Box<dyn Error>> {
        let (mut scene, prop, mut walker) = setup(0.85);
        let mut samples = Vec::new();
        let mut clock = DynamicsFixedStepper3d::hz60();
        for _ in 0..=hz {
            for _ in 0..clock.drain_steps(1. / f32::from(hz)) {
                if samples.len() == 60 {
                    break;
                }
                scene.step(None)?;
                let input = if samples.len() < 30 {
                    forward()
                } else {
                    CharacterInput3d::idle()
                };
                let step = walker.step_with_impulses(input, &mut scene, equal())?;
                samples.push(Sample {
                    actor: walker.clone(),
                    step,
                    center: scene.translation(prop).unwrap(),
                    prop: scene.dynamic_motion(prop)?,
                });
            }
        }
        assert_eq!(samples.len(), 60);
        assert!(samples[0].step.exchange.is_some());
        assert!(samples[59].center[0] > 6.);
        Ok(samples)
    }
    let reference = replay(60)?;
    for hz in [30, 90, 120, 144, 240] {
        let samples = replay(hz)?;
        for (i, (a, b)) in reference.iter().zip(samples.iter()).enumerate() {
            assert_eq!(a, b, "{hz} Hz, tick {i}");
        }
    }
    Ok(())
}

#[test]
fn blocked_tilt_does_not_push_a_prop_along_a_speculative_arc() -> Check {
    use yuyib_physics::queries3d::KinematicTransform;
    let mut scene = isolated();
    let deck = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [3., 0.1, 2.])?;
    let prop = scene.insert_dynamic_cuboid([1.5, 2., 0.], [1., 0.05, 1.])?;
    let mut walker = actor(Vec3::new(1.5, 0.301, 0.), 0.5);
    let idle = CharacterInput3d::idle();
    walker.step_with_impulses(idle, &mut scene, equal())?;
    let (s, c) = 0.25_f32.sin_cos();
    scene.set_next_kinematic_transform(
        deck,
        KinematicTransform {
            translation: Vec3::new(0., -0.1, 0.),
            rotation_xyzw: [0., 0., s, c],
        },
    )?;
    scene.step(None)?;
    let before = walker.clone();
    let motion = scene.dynamic_motion(prop)?;
    let result = walker.step_with_impulses(idle, &mut scene, equal());
    assert!(matches!(result,Err(RapierCharacterError3d::CarryBlocked(h)) if h.body==prop));
    assert_eq!(walker, before);
    assert_eq!(scene.dynamic_motion(prop)?, motion);
    scene.set_translation(prop, [0., 5., 0.])?;
    let retry = walker.step_with_impulses(idle, &mut scene, equal())?;
    assert_eq!(retry.motion.support, Some(deck));
    assert!(retry.exchange.is_none());
    Ok(())
}

#[test]
fn short_step_with_a_dynamic_ceiling_never_consumes_the_full_lift_probe() -> Check {
    let mut scene = isolated();
    let (vertices, faces) = strip(&[(-5., 0.), (0., 0.), (0., 0.08), (3., 0.08)]);
    let level = scene.insert_fixed_trimesh(&vertices, &faces)?;
    let roof = scene.insert_dynamic_cuboid([0., 1.82, 0.], [3., 0.05, 1.])?;
    let mut walker = actor(Vec3::new(-0.45, 0.301, 0.), 0.5);
    walker.step(CharacterInput3d::idle(), &scene)?;
    for tick in 0..10 {
        let frame = walker.step_with_impulses(forward(), &mut scene, equal())?;
        assert_eq!(frame.motion.support, Some(level), "tick {tick}, {frame:?}");
        assert!(frame.exchange.is_none(), "tick {tick}, {frame:?}");
    }
    assert!(walker.controller().position().x > 0.5);
    assert_eq!(scene.dynamic_motion(roof)?.linear_velocity, Vec3::ZERO);
    Ok(())
}
