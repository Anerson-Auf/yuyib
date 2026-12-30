use super::*;

fn cube() -> (RapierDynamicsWorld3d, BodyId3d) {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        ..DynamicsWorldConfig3d::earth_60hz()
    })
    .unwrap();
    let id = scene.insert_dynamic_cuboid([1., 0., 0.], [0.5; 3]).unwrap();
    (scene, id)
}

fn hit(q: &SceneQueries<'_>, height: f32) -> Hit {
    q.raycast(ray([0., height, 0.], RIGHT), 2., Filter::default())
        .unwrap()
        .hit
        .unwrap()
}

#[test]
fn head_on_transfer_is_equal_and_opposite_even_before_first_step() {
    for restitution in [0., 0.5, 1.] {
        let (mut scene, id) = cube();
        let before = scene.dynamic_motion(id).unwrap();
        close(before.mass, 1.);
        let q = scene.queries(Limits::default()).unwrap();
        let contact = hit(&q, 0.);
        let exchange = q
            .contact_impulse(contact, RIGHT * 6., 1., restitution)
            .unwrap();
        let speed = 3. * (1. + restitution);
        near(exchange.body_impulse, RIGHT * speed);
        near(exchange.velocity_after, RIGHT * (6. - speed));
        assert_eq!(scene.dynamic_motion(id).unwrap(), before);
        scene
            .apply_impulse_at_point(id, exchange.body_impulse, contact.position)
            .unwrap();
        let motion = scene.dynamic_motion(id).unwrap();
        near(motion.angular_velocity, Vec3::ZERO);
        near(
            motion.linear_velocity * motion.mass + exchange.velocity_after,
            RIGHT * 6.,
        );
        assert_eq!(scene.translation(id), Some([1., 0., 0.]));
        scene.step(None).unwrap();
        close(scene.translation(id).unwrap()[0], 1. + speed / 60.);
    }
}

#[test]
fn glancing_hit_uses_lever_arm_and_the_contact_point_velocity() {
    let (mut scene, id) = cube();
    scene.step(None).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let contact = hit(&q, 0.25);
    let tangent = Vec3::new(0., 2., -3.);
    let result = q
        .contact_impulse(contact, RIGHT * 5. + tangent, 2., 0.)
        .unwrap();
    // Единичный куб имеет момент инерции 1/6 относительно каждой оси.
    let j = 5. / (0.5 + 1. + 6. * 0.25 * 0.25);
    near(result.body_impulse, RIGHT * j);
    near(result.velocity_after, RIGHT * (5. - j / 2.) + tangent);
    scene
        .apply_impulse_at_point(id, result.body_impulse, contact.position)
        .unwrap();
    let m = scene.dynamic_motion(id).unwrap();
    near(m.angular_velocity, Vec3::new(0., 0., -1.5 * j));
    let q = scene.queries(Limits::default()).unwrap();
    let repeat = q
        .contact_impulse(contact, result.velocity_after, 2., 0.)
        .unwrap();
    near(repeat.body_impulse, Vec3::ZERO);
    let separating = q.contact_impulse(contact, RIGHT * -1., 2., 1.).unwrap();
    assert_eq!(separating.velocity_after, RIGHT * -1.);
}

#[test]
fn rejects_bad_contacts_and_overflow_without_partial_linear_change() {
    let (mut scene, id) = cube();
    let floor = scene
        .insert_fixed_cuboid([0., -1., 0.], [8., 0.2, 8.])
        .unwrap();
    let stale = BodyId3d::from_raw_parts(id.index(), id.generation() + 1);
    let before = scene.dynamic_motion(id).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let contact = hit(&q, 0.);
    for value in [f32::NAN, f32::INFINITY, -1., 0., f32::from_bits(1)] {
        assert_eq!(
            q.contact_impulse(contact, RIGHT, value, 0.),
            Err(ImpulseError::InvalidMass)
        );
    }
    for value in [f32::NAN, f32::INFINITY, -0.01, 1.1] {
        assert_eq!(
            q.contact_impulse(contact, RIGHT, 1., value),
            Err(ImpulseError::InvalidRestitution)
        );
    }
    for h in [
        Hit {
            sensor: true,
            ..contact
        },
        Hit {
            normal: RIGHT * 2.,
            ..contact
        },
        Hit {
            position: RIGHT * f32::NAN,
            ..contact
        },
    ] {
        assert_eq!(
            q.contact_impulse(h, RIGHT, 1., 0.),
            Err(ImpulseError::InvalidContact)
        );
    }
    assert_eq!(
        scene.apply_impulse_at_point(floor, RIGHT, Vec3::ZERO),
        Err(ImpulseError::NotDynamic(floor))
    );
    assert_eq!(
        scene.apply_impulse_at_point(stale, RIGHT, Vec3::ZERO),
        Err(ImpulseError::UnknownBody(stale))
    );
    assert_eq!(
        scene.apply_impulse_at_point(id, RIGHT * f32::NAN, Vec3::ZERO),
        Err(ImpulseError::InvalidMotion)
    );
    assert_eq!(
        scene.apply_impulse_at_point(id, RIGHT * 1.0e12, DOWN * 1.0e12),
        Err(ImpulseError::InvalidMotion)
    );
    assert_eq!(scene.dynamic_motion(id).unwrap(), before);
}
