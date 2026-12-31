//! Профиль читает тот же мир, который приложение продвигает в FixedUpdate.

use super::{
    CharacterController3d, CharacterControllerConfig3d, CharacterInput3d, DynamicsBackend3d,
    DynamicsWorldConfig3d, Error, RapierDynamicsWorld3d, Vec3,
};
use yuyib::{
    physics::{
        Vec2,
        queries3d::{KinematicPose, Limits},
    },
    profile_3d::{
        RapierCharacter3d, RapierCharacterConfig3d, RapierContactConfig3d, RapierImpulseConfig3d,
    },
};

type Check = Result<(), Box<dyn Error>>;

pub(super) fn character(at: Vec3, half_height: f32) -> Result<RapierCharacter3d, Box<dyn Error>> {
    let motor = CharacterController3d::new(
        CharacterControllerConfig3d {
            radius: 0.3,
            move_speed: 6.,
            ..Default::default()
        },
        at,
    )?;
    Ok(RapierCharacter3d::new(
        motor,
        RapierCharacterConfig3d {
            half_height,
            ..Default::default()
        },
    )?)
}

fn passage() -> Check {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
    let mut vertices = Vec::new();
    let mut faces = Vec::new();
    for (x, y) in [
        (-3., 0.),
        (0., 0.),
        (1., 0.5),
        (1., 0.7),
        (3., 0.7),
        (3., 4.),
    ] {
        let i = vertices.len() as u32;
        vertices.extend([[x, y, -2.], [x, y, 2.]]);
        if i != 0 {
            faces.extend([[i - 2, i + 1, i], [i - 2, i - 1, i + 1]]);
        }
    }
    let level = scene.insert_fixed_trimesh(&vertices, &faces)?;
    let mut actors = [
        character(Vec3::new(-1., 0.301, -0.5), 0.)?,
        character(Vec3::new(-1., 0.301, 0.5), 0.5)?,
    ];
    let forward = CharacterInput3d::new(Vec2::new(1., 0.), false)?;
    for tick in 0..60 {
        scene.step(None)?;
        let q = scene.queries(Limits::default())?;
        let input = if tick == 0 {
            CharacterInput3d::idle()
        } else {
            forward
        };
        for actor in &mut actors {
            let frame = actor.step_with_queries(input, &q)?;
            assert_eq!(frame.support, Some(level));
        }
    }
    for actor in actors {
        let p = actor.controller().position();
        assert!(
            (p.x - 2.7).abs() < 0.002 && (p.y - 1.).abs() < 0.002,
            "{p:?}"
        );
    }
    Ok(())
}

fn platform(turn: f32) -> Check {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
    let lift = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [1., 0.1, 1.])?;
    let mut actor = character(Vec3::new(0.75, 0.301, 0.), 0.5)?;
    for tick in 0_u16..=60 {
        let t = f32::from(tick) / 60.;
        let yaw = turn * t;
        scene.set_next_kinematic_pose(
            lift,
            KinematicPose {
                translation: Vec3::new(t, t - 0.1, 0.),
                yaw_radians: yaw,
            },
        )?;
        scene.step(None)?;
        let frame = actor.step(CharacterInput3d::idle(), &scene)?;
        assert_eq!(frame.support, Some(lift));
        let expected = Vec3::new(t + 0.75 * yaw.cos(), t + 0.301, -0.75 * yaw.sin());
        assert!((actor.controller().position() - expected).length_squared() < 1e-6);
    }
    Ok(())
}

fn exchange() -> Check {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        ..DynamicsWorldConfig3d::earth_60hz()
    })?;
    let floor = scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 8.])?;
    let prop = scene.insert_dynamic_cuboid([0.85, 0.801, 0.], [0.5; 3])?;
    let mut actor = character(Vec3::new(0., 0.301, 0.), 0.5)?;
    let options = RapierImpulseConfig3d {
        mass: 1.,
        ..Default::default()
    };
    let idle = CharacterInput3d::idle();
    scene.step(None)?;
    assert_eq!(actor.step(idle, &scene)?.support, Some(floor));
    let push = CharacterInput3d::new(Vec2::new(1., 0.), false)?;
    let first = actor.step_with_impulses(push, &mut scene, options)?;
    let contact = first.exchange.ok_or("expected a direct hit")?;
    assert_eq!(contact.hit.body, prop);
    let v = scene.dynamic_motion(prop)?.linear_velocity.x;
    assert!((v - 3.).abs() < 1e-4 && (contact.velocity_after.x - v).abs() < 1e-4);
    scene.step(None)?;
    assert!((scene.translation(prop).unwrap()[0] - 0.9).abs() < 1e-4);
    scene.set_linear_velocity(prop, [-6., 0., 0.])?;
    scene.step(None)?;
    let back = actor.step_with_impulses(idle, &mut scene, options)?;
    let hit = back.exchange.ok_or("expected the returning cube")?;
    let after = scene.dynamic_motion(prop)?.linear_velocity.x;
    assert!((after + 3.).abs() < 1e-4 && (actor.controller().velocity().x - after).abs() < 1e-4);
    assert_eq!(actor.support(), Some(floor));
    println!(
        "impulses on cube {:+.3} and {:+.3} N s, character after return {after:.3} m/s",
        contact.body_impulse.x, hit.body_impulse.x
    );
    Ok(())
}

// Четыре куба в каждой полосе скользят поперёк движения капсулы.
pub(super) fn contact_sample(lanes: u16) -> Result<(std::time::Duration, u8), Box<dyn Error>> {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        ..DynamicsWorldConfig3d::earth_60hz()
    })?;
    let floor = scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, f32::from(lanes) + 2.])?;
    let mut groups = Vec::new();
    for i in 0..lanes {
        let z = 2. * f32::from(i) + 1. - f32::from(lanes);
        let actor = character(Vec3::new(0., 0.301, z), 2.15)?;
        let mut cubes = Vec::new();
        for y in [0.85, 1.9, 2.95, 4.] {
            cubes.push(scene.insert_dynamic_cuboid([0.85, y, z], [0.5; 3])?);
        }
        groups.push((actor, cubes));
    }
    scene.step(None)?;
    for (actor, cubes) in &mut groups {
        assert_eq!(
            actor.step(CharacterInput3d::idle(), &scene)?.support,
            Some(floor)
        );
        for &id in cubes.iter() {
            scene.set_linear_velocity(id, [0., 0., 2.])?;
        }
    }
    let options = RapierContactConfig3d {
        impulse: RapierImpulseConfig3d {
            mass: 1.,
            ..Default::default()
        },
        friction: 0.2,
        max_contacts: 4,
    };
    let push = CharacterInput3d::new(Vec2::new(1., 0.), false)?;
    let mut peak = 0;
    let start = std::time::Instant::now();
    for (actor, cubes) in &mut groups {
        let report = actor.step_with_contacts(push, &mut scene, options)?;
        peak = peak.max(report.motion.casts);
        assert_eq!(report.motion.support, Some(floor));
        assert_eq!(report.exchanges.len(), 4);
        for (c, &id) in report.exchanges.iter().zip(cubes.iter()) {
            assert_eq!(c.hit.body, id);
            assert!((c.normal_impulse() - 1.2).abs() < 1e-4);
            assert!((c.friction_impulse().z + 0.24).abs() < 1e-4);
            let body = scene.dynamic_motion(id)?;
            assert!((body.angular_velocity.y + 0.72).abs() < 1e-4);
            assert!((body.linear_velocity.z - 1.76).abs() < 1e-4);
        }
        let v = actor.controller().velocity();
        assert!((v.x - 1.2).abs() < 1e-4 && (v.z - 0.96).abs() < 1e-4);
        if lanes == 1 {
            println!(
                "4 contacts, friction {}, impulse sum {:.3} N s, character ({:.3}, {:.3}) m/s in XZ",
                options.friction,
                report.total_impulse(),
                v.x,
                v.z
            );
        }
    }
    scene.step(None)?;
    Ok((start.elapsed(), peak))
}

fn dynamic_platform() -> Check {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        ..DynamicsWorldConfig3d::earth_60hz()
    })?;
    let deck = scene.insert_dynamic_cuboid([0., -0.1, 0.], [2., 0.1, 2.])?;
    let mut rider = character(Vec3::new(1., 0.301, 0.), 0.5)?;
    let idle = CharacterInput3d::idle();
    let options = RapierContactConfig3d::default();
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    rider.step_continuous(idle, &mut frame, options)?;
    assert_eq!(rider.support(), Some(deck));
    scene.apply_impulse_at_point(deck, Vec3::new(0., 2., 6.), Vec3::new(1.5, -0.1, 0.))?;
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    let result = rider.step_continuous(idle, &mut frame, options)?;
    let delta = result.result.motion.carried;
    assert!(delta.y > 0. && delta.z > 0.);
    assert_eq!(rider.support(), Some(deck));
    assert!(result.impacts.is_empty(), "{result:?}");
    println!("dynamic support after off-center impulse, carry {delta:?} m");
    Ok(())
}

pub(super) fn ccd_sample(lanes: u16) -> Result<(std::time::Duration, u8), Box<dyn Error>> {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        ..DynamicsWorldConfig3d::earth_60hz()
    })?;
    let floor = scene.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, f32::from(lanes) + 2.])?;
    let mut pairs = Vec::new();
    let idle = CharacterInput3d::idle();
    for i in 0..lanes {
        let z = 2. * f32::from(i) + 1. - f32::from(lanes);
        let actor = character(Vec3::new(0., 0.301, z), 0.5)?;
        let ball = scene.insert_dynamic_sphere([-2., 0.801, z], 0.2)?;
        pairs.push((actor, ball));
    }
    scene.step(None)?;
    for (actor, ball) in &mut pairs {
        assert_eq!(actor.step(idle, &scene)?.support, Some(floor));
        scene.set_linear_velocity(*ball, [240., 0., 0.])?;
    }
    let options = RapierContactConfig3d {
        impulse: RapierImpulseConfig3d {
            mass: 1.,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut peak = 0;
    let start = std::time::Instant::now();
    let mut frame = scene.step_with_motion(None, Limits::default())?;
    for (actor, ball) in &mut pairs {
        let report = actor.step_continuous(idle, &mut frame, options)?;
        peak = peak.max(report.result.motion.casts);
        assert_eq!(report.result.motion.support, Some(floor));
        assert_eq!(report.impacts.len(), 1);
        let hit = report.impacts[0];
        assert_eq!(hit.hit.body, *ball);
        assert!((hit.fraction - 0.37475).abs() < 0.0001);
        assert_eq!(report.result.exchanges.len(), 1);
        let end = actor.controller().position().x;
        assert!((end - 2.501).abs() < 0.0001);
        let speed = frame.world().dynamic_motion(*ball)?.linear_velocity.x;
        assert!((0.0..10.).contains(&speed));
        if lanes == 1 {
            println!(
                "CCD, ball 240 m/s, hit at {:.5} of tick, capsule x {end:.3} m, ball {speed:.3} m/s",
                hit.fraction
            );
        }
    }
    Ok((start.elapsed(), peak))
}

fn repeated_contacts() -> Check {
    use yuyib::physics::queries3d::{KinematicLeg3d, KinematicTrack3d, MotionTick3d};
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0., -5000., 0.],
        ..DynamicsWorldConfig3d::earth_60hz()
    })?;
    let ball = scene.insert_dynamic_sphere([0., 1.822, 0.], 0.2)?;
    scene.set_linear_velocity(ball, [0., -6., 0.])?;
    let deck = scene.insert_kinematic_position_cuboid([10., -0.1, 0.], [2., 0.1, 2.])?;
    let legs = [KinematicLeg3d {
        translation: Vec3::new(10., -0.1, 0.),
        turn: Vec3::new(0., std::f32::consts::TAU, 0.),
    }];
    let tracks = [KinematicTrack3d {
        body: deck,
        legs: &legs,
    }];
    let tick = MotionTick3d {
        substeps: 32,
        tracks: &tracks,
        ..Default::default()
    };
    let idle = CharacterInput3d::idle();
    let mut actors = [
        character(Vec3::new(0., 0.301, 0.), 0.5)?,
        character(Vec3::new(11., 0.301, 0.), 0.5)?,
    ];
    actors[1].step(idle, &scene)?;
    let mut options = RapierContactConfig3d::default();
    options.impulse.restitution = 1.;
    let start = std::time::Instant::now();
    let reports =
        RapierCharacter3d::step_ccd_batch(&mut actors, &[idle; 2], &mut scene, tick, options)?;
    let times = reports[0]
        .impacts()
        .filter(|h| h.hit.body == ball)
        .map(|h| h.fraction)
        .collect::<Vec<_>>();
    assert!(times.len() >= 2 && times.windows(2).all(|p| p[0] < p[1]));
    let quarter = reports[1].steps()[..8]
        .iter()
        .fold(Vec3::ZERO, |p, s| p + s.result.motion.carried);
    assert!((quarter - Vec3::new(-1., 0., -1.)).length_squared() < 1e-7);
    assert!((actors[1].controller().position().x - 11.).abs() < 0.0001);
    println!(
        "CCD tick 32 substeps, repeated hits {times:?}, impulse {:.4} N s, turn 360 deg, {:?}",
        reports[0].total_impulse(),
        start.elapsed()
    );
    Ok(())
}

pub(super) fn demo() -> Check {
    repeated_contacts()?;
    passage()?;
    platform(0.)?;
    platform(std::f32::consts::FRAC_PI_2)?;
    exchange()?;
    contact_sample(1)?;
    dynamic_platform()?;
    ccd_sample(1)?;
    println!(
        "RapierCharacter3d OK, shared world, ball and capsule, slope, step, wall, moving and rotating lift"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_turn_and_rebound_share_one_tick() -> Check {
        repeated_contacts()
    }
    #[test]
    fn dynamic_support_carries_the_capsule() -> Check {
        dynamic_platform()
    }
    #[test]
    fn moving_spheres_hit_stationary_capsules() -> Check {
        ccd_sample(8)?;
        Ok(())
    }
    #[test]
    fn two_shapes_share_the_level() -> Check {
        passage()
    }
    #[test]
    fn platform_motion_comes_from_the_world() -> Check {
        platform(0.)
    }
    #[test]
    fn lift_turns_while_rising() -> Check {
        platform(std::f32::consts::FRAC_PI_2)
    }
    #[test]
    fn cube_and_character_exchange_momentum() -> Check {
        exchange()
    }

    #[test]
    fn four_sliding_boxes_transfer_friction_in_one_tick() -> Check {
        contact_sample(1)?;
        Ok(())
    }
}
