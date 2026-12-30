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
    profile_3d::{RapierCharacter3d, RapierCharacterConfig3d, RapierImpulseConfig3d},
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

pub(super) fn demo() -> Check {
    passage()?;
    platform(0.)?;
    platform(std::f32::consts::FRAC_PI_2)?;
    exchange()?;
    println!(
        "RapierCharacter3d OK, shared world, ball and capsule, slope, step, wall, moving and rotating lift"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
