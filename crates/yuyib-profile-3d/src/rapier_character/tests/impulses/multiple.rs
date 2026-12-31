use super::*;

fn options(friction: f32) -> RapierContactConfig3d {
    RapierContactConfig3d {
        impulse: equal(),
        friction,
        ..Default::default()
    }
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.0001, "{a} != {b}");
}

#[test]
fn moving_prop_pushes_idle_capsule_into_a_second_prop_and_retries_atomically() -> Check {
    let (mut scene, right, mut walker) = setup(0.85);
    let left = scene.insert_dynamic_cuboid([-0.78, 0.801, 0.], [0.5; 3])?;
    scene.set_linear_velocity(left, [6., 0., 0.])?;
    let original = walker.clone();
    let a = scene.dynamic_motion(left)?;
    let b = scene.dynamic_motion(right)?;
    let idle = CharacterInput3d::idle();
    let limited = RapierContactConfig3d {
        max_contacts: 1,
        ..options(0.3)
    };
    assert!(
        matches!(walker.step_with_contacts(idle,&mut scene,limited),Err(RapierCharacterError3d::ContactLimit{limit:1,next}) if next.body==right)
    );
    let limited = RapierContactConfig3d {
        impulse: RapierImpulseConfig3d {
            max_impulse: 4.,
            ..equal()
        },
        ..options(0.3)
    };
    let result = walker.step_with_contacts(idle, &mut scene, limited);
    assert!(
        matches!(result,Err(RapierCharacterError3d::ImpulseLimit{required,..}) if (required-4.5).abs()<0.0001),
        "{result:?}"
    );
    walker.set_cast_limit(6)?;
    assert!(matches!(
        walker.step_with_contacts(idle, &mut scene, options(0.3)),
        Err(RapierCharacterError3d::CastLimit(6))
    ));
    walker.set_cast_limit(12)?;
    assert_eq!(walker, original);
    assert_eq!(scene.dynamic_motion(left)?, a);
    assert_eq!(scene.dynamic_motion(right)?, b);
    let result = walker.step_with_contacts(idle, &mut scene, options(0.3))?;
    assert_eq!(result.exchanges.len(), 2);
    assert_eq!(result.exchanges[0].hit.body, left);
    assert_eq!(result.exchanges[1].hit.body, right);
    assert_eq!(
        result.exchanges[0].velocity_after,
        result.exchanges[1].velocity_before
    );
    close(result.total_impulse(), 4.5);
    close(scene.dynamic_motion(left)?.linear_velocity.x, 3.);
    close(scene.dynamic_motion(right)?.linear_velocity.x, 1.5);
    close(walker.controller().velocity().x, 1.5);
    close(walker.controller().position().x, 0.049);
    assert_eq!(scene.translation(left), Some([-0.78, 0.801, 0.]));
    scene.step(None)?;
    close(scene.translation(right).unwrap()[0], 0.875);
    Ok(())
}

#[test]
fn glancing_hit_changes_slide_and_spin_with_a_bounded_tangent() -> Check {
    for friction in [0., 0.25, 1.] {
        let mut scene = isolated();
        scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 2.])?;
        let prop = scene.insert_dynamic_cuboid([0.85, 0.801, 0.03675], [0.5; 3])?;
        let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
        walker.step(CharacterInput3d::idle(), &scene)?;
        let input = CharacterInput3d::new(Vec2::new(0.8, 0.6), false)?;
        let report = walker.step_with_contacts(input, &mut scene, options(friction))?;
        let hit = report.exchanges[0];
        let motion = scene.dynamic_motion(prop)?;
        let tangential = (friction * 2.4).min(3.6 / 3.5);
        close(hit.normal_impulse(), 2.4);
        close(hit.friction_impulse().z, tangential);
        close(motion.angular_velocity.y, 3. * tangential);
        close(walker.controller().velocity().z, 3.6 - tangential);
        close(
            walker.controller().position().z,
            0.03675 + (3.6 - tangential) * (1. / 60. - 0.049 / 4.8),
        );
        close(
            walker.controller().velocity().z + motion.linear_velocity.z,
            3.6,
        );
    }
    Ok(())
}

#[test]
fn simultaneous_parallel_hits_share_one_response_and_reject_a_fifth_body() -> Check {
    for count in [4_u16, 5] {
        let mut scene = isolated();
        scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 2.])?;
        let mut ids = Vec::new();
        for i in 0..count {
            ids.push(
                scene.insert_dynamic_cuboid([0.85, 0.85 + f32::from(i) * 1.05, 0.], [0.5; 3])?,
            );
        }
        let mut walker = actor(Vec3::new(0., 0.301, 0.), 2.5);
        walker.step(CharacterInput3d::idle(), &scene)?;
        let before = walker.clone();
        let result = walker.step_with_contacts(forward(), &mut scene, options(0.5));
        if count == 5 {
            assert!(
                matches!(
                    result,
                    Err(RapierCharacterError3d::ContactLimit { limit: 4, .. })
                ),
                "{result:?}"
            );
            assert_eq!(walker, before);
            for id in ids {
                assert_eq!(scene.dynamic_motion(id)?.linear_velocity, Vec3::ZERO);
            }
            continue;
        }
        let report = result?;
        assert_eq!(report.exchanges.len(), 4, "{report:?}");
        close(walker.controller().velocity().x, 1.2);
        for (c, id) in report.exchanges.iter().zip(ids) {
            assert_eq!(c.hit.body, id);
            close(c.normal_impulse(), 1.2);
            let motion = scene.dynamic_motion(id)?;
            close(motion.linear_velocity.x, 1.2);
            close(motion.angular_velocity.length_squared(), 0.);
        }
    }
    Ok(())
}

#[test]
fn corner_with_friction_is_symmetric_and_keeps_masks_and_proxy_exclusion() -> Check {
    for reverse in [false, true] {
        let mut scene = isolated();
        let floor = scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 8.])?;
        let proxy = scene.insert_dynamic_sphere([0., 0.8, 0.], 0.2)?;
        let hidden = scene.insert_dynamic_cuboid([0.85, 0.801, 0.], [0.5; 3])?;
        scene.set_collision_groups(hidden, CollisionGroups3d::new(4, 1))?;
        scene.insert_trigger_cuboid([0.1, 0.8, 0.], [0.1; 3])?;
        let mut obstacles = [
            ([1.15, 0.801, 0.049], [0.8, 0.625, 0.25]),
            ([0.049, 0.801, 1.15], [0.25, 0.625, 0.8]),
        ];
        if reverse {
            obstacles.reverse();
        }
        let [a, b] = obstacles.map(|(at, size)| scene.insert_dynamic_cuboid(at, size).unwrap());
        let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
        walker.config.groups = CollisionGroups3d::new(1, 2);
        walker.config.exclude = Some(proxy);
        walker.step(CharacterInput3d::idle(), &scene)?;
        let input = CharacterInput3d::new(Vec2::new(0.7, 0.7), false)?;
        let result = walker.step_with_contacts(input, &mut scene, options(0.1))?;
        assert_eq!(result.motion.support, Some(floor));
        assert_eq!(result.exchanges.len(), 2);
        let [first, second] = [result.exchanges[0], result.exchanges[1]];
        assert_eq!((first.hit.body, second.hit.body), (a, b));
        let velocity = walker.controller().velocity();
        // Обе грани скользят, поэтому Jt = 0.1 Jn. Обе массы равны единице.
        close(velocity.x, 2.);
        close(velocity.z, 2.);
        for contact in result.exchanges {
            close(contact.normal_impulse(), 2.);
            close(contact.friction_impulse().length_squared().sqrt(), 0.2);
        }
        let total = velocity
            + scene.dynamic_motion(a)?.linear_velocity
            + scene.dynamic_motion(b)?.linear_velocity;
        close(total.x, 4.2);
        close(total.z, 4.2);
        for id in [proxy, hidden] {
            assert_eq!(scene.dynamic_motion(id)?.linear_velocity, Vec3::ZERO);
        }
    }
    Ok(())
}

#[test]
fn symmetric_pair_of_spheres_does_not_deflect_the_capsule_sideways() -> Check {
    for sign in [-1., 1.] {
        let mut scene = isolated();
        let floor = scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 2.])?;
        let front = 0.04 + (0.501_f32.powi(2) - 0.23_f32.powi(2)).sqrt();
        let [a, b] = [sign * 0.23, -sign * 0.23]
            .map(|z| scene.insert_dynamic_sphere([front, 0.801, z], 0.2).unwrap());
        let mut walker = actor(Vec3::new(0., 0.301, 0.), 0.5);
        walker.step(CharacterInput3d::idle(), &scene)?;
        let result = walker.step_with_contacts(forward(), &mut scene, options(0.25))?;
        assert_eq!(result.exchanges.len(), 2, "{result:?}");
        assert_eq!(
            result.motion.support,
            Some(floor),
            "{result:?} {:?}",
            walker.controller().position()
        );
        close(walker.controller().velocity().z, 0.);
        let x = scene.dynamic_motion(a)?.linear_velocity;
        let y = scene.dynamic_motion(b)?.linear_velocity;
        close(x.x, y.x);
        close(x.z, -y.z);
        close(walker.controller().position().z, 0.);
        close(walker.controller().position().x, 0.04);
    }
    Ok(())
}

#[test]
fn pinched_capsule_cannot_commit_opposing_corrections() -> Check {
    let (mut scene, right, mut walker) = setup(0.78);
    let left = scene.insert_dynamic_cuboid([-0.78, 0.801, 0.], [0.5; 3])?;
    scene.set_linear_velocity(left, [6., 0., 0.])?;
    scene.set_linear_velocity(right, [-6., 0., 0.])?;
    let before = walker.clone();
    let result = walker.step_with_contacts(CharacterInput3d::idle(), &mut scene, options(0.5));
    assert!(
        matches!(result, Err(RapierCharacterError3d::ReactionBlocked(_))),
        "{result:?}"
    );
    assert_eq!(walker, before);
    close(scene.dynamic_motion(left)?.linear_velocity.x, 6.);
    close(scene.dynamic_motion(right)?.linear_velocity.x, -6.);
    Ok(())
}

#[test]
fn repeated_sliding_contacts_follow_fixed_ticks_only() -> Check {
    use yuyib_physics::{DynamicsFixedStepper3d, queries3d::DynamicMotion};
    #[derive(Debug, PartialEq)]
    struct Sample {
        actor: RapierCharacter3d,
        contacts: RapierContactStep3d,
        bodies: [([f32; 3], DynamicMotion); 2],
    }
    fn replay(hz: u16) -> Result<Vec<Sample>, Box<dyn Error>> {
        let mut scene = isolated();
        scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 4.])?;
        let ids = [0.85, 1.9].map(|y| {
            scene
                .insert_dynamic_cuboid([0.85, y, 0.], [0.5; 3])
                .unwrap()
        });
        let mut walker = actor(Vec3::new(0., 0.301, 0.), 1.5);
        walker.step(CharacterInput3d::idle(), &scene)?;
        for id in ids {
            scene.set_linear_velocity(id, [0., 0., 1.])?;
        }
        let mut clock = DynamicsFixedStepper3d::hz60();
        let mut samples = Vec::new();
        for _ in 0..=hz {
            for _ in 0..clock.drain_steps(1. / f32::from(hz)) {
                if samples.len() == 60 {
                    break;
                }
                scene.step(None)?;
                let contacts = walker.step_with_contacts(forward(), &mut scene, options(0.2))?;
                samples.push(Sample {
                    actor: walker.clone(),
                    contacts,
                    bodies: ids.map(|id| {
                        (
                            scene.translation(id).unwrap(),
                            scene.dynamic_motion(id).unwrap(),
                        )
                    }),
                });
            }
        }
        assert_eq!(samples.len(), 60);
        assert_eq!(samples[0].contacts.exchanges.len(), 2);
        assert!(
            samples[0]
                .contacts
                .exchanges
                .iter()
                .all(|c| c.friction_impulse().z < 0.)
        );
        assert!(samples[1..].iter().any(|s| s.contacts.exchanges.len() == 2));
        Ok(samples)
    }
    let baseline = replay(60)?;
    for hz in [30, 144, 240] {
        for (tick, (a, b)) in baseline.iter().zip(replay(hz)?).enumerate() {
            assert_eq!(a, &b, "tick {tick}, {hz} Hz");
        }
    }
    Ok(())
}

#[test]
fn invalid_options_never_move_the_actor_or_props() -> Check {
    let (mut scene, prop, mut walker) = setup(0.85);
    let before = walker.clone();
    let motion = scene.dynamic_motion(prop)?;
    for invalid in [
        options(-0.1),
        options(f32::NAN),
        options(f32::INFINITY),
        RapierContactConfig3d {
            max_contacts: 0,
            ..options(0.)
        },
        RapierContactConfig3d {
            max_contacts: 5,
            ..options(0.)
        },
    ] {
        assert!(matches!(
            walker.step_with_contacts(forward(), &mut scene, invalid),
            Err(RapierCharacterError3d::InvalidConfig(_))
        ));
        assert_eq!(walker, before);
        assert_eq!(scene.dynamic_motion(prop)?, motion);
    }
    Ok(())
}
