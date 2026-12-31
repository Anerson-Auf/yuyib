use super::*;

fn target(scene: &mut RapierDynamicsWorld3d, z: f32) -> Hit {
    let body = scene.insert_dynamic_cuboid([1., 0., z], [0.5; 3]).unwrap();
    let hit = scene
        .queries(Limits::default())
        .unwrap()
        .raycast(ray([0., 0., z], RIGHT), 2., Filter::default())
        .unwrap()
        .hit
        .unwrap();
    assert_eq!(hit.body, body);
    hit
}

#[test]
fn friction_sticks_or_slides_in_both_tangent_axes_and_applies_torque() {
    for mu in [0., 0.2, 1.] {
        let mut scene = world();
        let h = target(&mut scene, 0.);
        let q = scene.queries(Limits::default()).unwrap();
        let velocity = Vec3::new(6., 3., 4.);
        let impulses = q.contact_impulses(&[h], velocity, 1., 0., mu).unwrap();
        let c = impulses[0];
        let shear = (mu * 3.).min(5. / 3.5);
        close(c.normal_impulse(), 3.);
        near(
            c.friction_impulse(),
            Vec3::new(0., shear * 0.6, shear * 0.8),
        );
        if mu == 0. {
            assert_eq!(c, q.contact_impulse(h, velocity, 1., 0.).unwrap());
        }
        scene.apply_contact_impulses(&impulses).unwrap();
        let motion = scene.dynamic_motion(h.body).unwrap();
        near(motion.linear_velocity + c.velocity_after, velocity);
        near(
            motion.angular_velocity,
            Vec3::new(0., shear * 2.4, -shear * 1.8),
        );
        if mu * 3. >= 5. / 3.5 {
            let at = motion.linear_velocity
                + Vec3::new(
                    0.,
                    -motion.angular_velocity.z * 0.5,
                    motion.angular_velocity.y * 0.5,
                );
            near(at, c.velocity_after);
        }
    }
}

#[test]
fn parallel_contacts_split_momentum_and_are_permutation_invariant() {
    let mut scene = world();
    let mut hits = [0., 2., 4., 6.].map(|z| target(&mut scene, z));
    let q = scene.queries(Limits::default()).unwrap();
    let together = q.contact_impulses(&hits, RIGHT * 6., 1., 0., 0.5).unwrap();
    hits.reverse();
    assert_eq!(
        together,
        q.contact_impulses(&hits, RIGHT * 6., 1., 0., 0.5).unwrap()
    );
    near(together.last().unwrap().velocity_after, RIGHT * 1.2);
    scene.apply_contact_impulses(&together).unwrap();
    for h in hits {
        let m = scene.dynamic_motion(h.body).unwrap();
        near(m.linear_velocity, RIGHT * 1.2);
        near(m.angular_velocity, Vec3::ZERO);
    }
}

#[test]
fn no_friction_without_load_and_no_energy_gain_from_a_sliding_contact() {
    let mut scene = world();
    let h = target(&mut scene, 0.);
    let q = scene.queries(Limits::default()).unwrap();
    for x in [-2., 0.] {
        let c = q
            .contact_impulses(&[h], Vec3::new(x, 0., 5.), 1., 0.9, 5.)
            .unwrap()[0];
        assert_eq!(c.body_impulse, Vec3::ZERO);
    }
    let h = Hit {
        position: Vec3::new(0.5, 0.2, -0.1),
        ..h
    };
    let velocity = Vec3::new(6., 3., 4.);
    let contacts = q.contact_impulses(&[h], velocity, 1., 0.35, 0.45).unwrap();
    let c = contacts[0];
    assert!(c.friction_impulse().length_squared().sqrt() <= 0.45 * c.normal_impulse() + 1e-5);
    scene.apply_contact_impulses(&contacts).unwrap();
    let motion = scene.dynamic_motion(h.body).unwrap();
    near(motion.linear_velocity + c.velocity_after, velocity);
    let energy = motion.linear_velocity.length_squared()
        + c.velocity_after.length_squared()
        + motion.angular_velocity.length_squared() / 6.;
    assert!(energy < velocity.length_squared());
}

#[test]
fn sphere_contact_uses_the_side_or_the_nearest_capsule_end() {
    let mut scene = world();
    let id = scene.insert_dynamic_sphere([0.; 3], 0.25).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let sweep = |at, dir, limit| {
        q.sweep_capsule_y(ray(at, dir), 0.5, 0.25, limit, Filter::default())
            .unwrap()
            .hit
    };
    for (from, dir, t, normal) in [
        ([-2., 0.25, 0.], RIGHT, 1.5, RIGHT * (-1.)),
        ([-2., 0.5, 0.], RIGHT, 1.5, RIGHT * (-1.)),
        ([0., 2., 0.], DOWN, 1., DOWN * (-1.)),
        ([0., -2., 0.], DOWN * (-1.), 1., DOWN),
        ([-2., 0.8, 0.], RIGHT, 1.6, Vec3::new(-0.8, 0.6, 0.)),
        (
            [-2., 0.3, 0.],
            Vec3::new(1., -0.2, 0.),
            1.5 * 1.04_f32.sqrt(),
            RIGHT * (-1.),
        ),
    ] {
        assert!(sweep(from, dir, t - 0.001).is_none());
        let hit = sweep(from, dir, t + 0.001).unwrap();
        assert_eq!(hit.body, id);
        close(hit.distance, t);
        near(hit.normal, normal);
        near(hit.position, normal * 0.25);
    }
    let overlap = sweep([-0.4, 0., 0.], RIGHT, 0.).unwrap();
    close(overlap.penetration, 0.1);
    assert!(sweep([-2., 1.01, 0.], RIGHT, 4.).is_none());
}

#[test]
fn sliding_capsule_after_a_shallow_landing_clears_the_floor() {
    let mut scene = world();
    scene
        .insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 4.])
        .unwrap();
    scene.step(None).unwrap();
    let origin = [0.319_524_47, 1.5 + 0.300_030_44, -0.001_209_305_5];
    let q = scene.queries(Limits::default()).unwrap();
    let f = Filter {
        initial: InitialContact::IgnoreSeparating,
        ..Filter::default()
    };
    let adjacent = q
        .sweep_capsule_y(ray(origin, RIGHT), 1.5, 0.3, 0.037_616_56, f)
        .unwrap();
    assert!(adjacent.hit.is_none(), "{adjacent:?}");
    let below = q
        .sweep_capsule_y(ray(origin, DOWN), 1.5, 0.3, 0.001, f)
        .unwrap();
    assert!(below.hit.unwrap().distance < 0.00004);
}

#[test]
fn limited_iterations_and_stale_exclusions_have_explicit_errors() {
    let mut scene = world();
    let a = target(&mut scene, 0.);
    let b = target(&mut scene, 2.);
    let q = scene.queries(Limits::default()).unwrap();
    let stale = BodyId3d::from_raw_parts(b.body.index(), b.body.generation() + 1);
    assert_eq!(
        q.sweep_upright_excluding(
            ray([0.; 3], RIGHT),
            0.,
            0.2,
            3.,
            Filter::default(),
            &[a.body, stale]
        ),
        Err(QueryError::UnknownBody(stale))
    );
    // У слишком лёгкого персонажа параллельные ограничения почти зависимы.
    assert_eq!(
        q.contact_impulses(&[a, b], RIGHT * 6., 0.001, 0., 0.),
        Err(ImpulseError::UnresolvedContacts)
    );
    assert_eq!(q.contact_impulses(&[], RIGHT, 1., 0., 0.5), Ok(Vec::new()));
    for id in [a.body, b.body] {
        assert_eq!(
            scene.dynamic_motion(id).unwrap().linear_velocity,
            Vec3::ZERO
        );
    }
}

#[test]
fn bad_last_body_duplicates_and_limits_never_publish_the_first_impulse() {
    let mut scene = world();
    let a = target(&mut scene, 0.);
    let b = target(&mut scene, 2.);
    let q = scene.queries(Limits::default()).unwrap();
    for bad in [f32::NAN, f32::INFINITY, -0.1] {
        assert_eq!(
            q.contact_impulses(&[a], RIGHT, 1., 0., bad),
            Err(ImpulseError::InvalidFriction)
        );
    }
    assert_eq!(
        q.contact_impulses(&[a, a], RIGHT, 1., 0., 0.),
        Err(ImpulseError::DuplicateBody(a.body))
    );
    assert_eq!(
        q.contact_impulses(&[a; 5], RIGHT, 1., 0., 0.),
        Err(ImpulseError::ContactLimit)
    );
    assert_eq!(
        q.sweep_upright_excluding(
            ray([0.; 3], RIGHT),
            0.,
            0.2,
            3.,
            Filter::default(),
            &[a.body; 5]
        ),
        Err(QueryError::ExclusionLimit(4))
    );
    let mut contacts = q
        .contact_impulses(&[b, a], RIGHT * 6., 1., 0., 0.25)
        .unwrap();
    assert_eq!(
        scene.apply_contact_impulses(&[contacts[0]; 5]),
        Err(ImpulseError::ContactLimit)
    );
    assert_eq!(
        scene.apply_contact_impulses(&[contacts[0]; 2]),
        Err(ImpulseError::DuplicateBody(a.body))
    );
    contacts[1].body_impulse = RIGHT * f32::INFINITY;
    assert_eq!(
        scene.apply_contact_impulses(&contacts),
        Err(ImpulseError::InvalidMotion)
    );
    let stale = BodyId3d::from_raw_parts(b.body.index(), b.body.generation() + 1);
    contacts[1].hit.body = stale;
    assert_eq!(
        scene.apply_contact_impulses(&contacts),
        Err(ImpulseError::UnknownBody(stale))
    );
    for body in [a.body, b.body] {
        assert_eq!(
            scene.dynamic_motion(body).unwrap().linear_velocity,
            Vec3::ZERO
        );
    }
}
