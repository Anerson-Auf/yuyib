use super::*;

fn cast(center: Vec3, delta: Vec3) -> MotionSweep3d {
    MotionSweep3d {
        center,
        delta,
        half_height: 0.5,
        radius: 0.3,
        start: 0.,
        end: 1.,
    }
}

#[test]
fn rotating_bar_crosses_only_inside_the_interval() {
    let mut scene = world();
    let bar = scene
        .insert_kinematic_position_cuboid([0.; 3], [2., 0.2, 0.06])
        .unwrap();
    scene
        .set_next_kinematic_pose(
            bar,
            KinematicPose {
                translation: Vec3::ZERO,
                yaw_radians: std::f32::consts::FRAC_PI_2,
            },
        )
        .unwrap();
    let frame = scene.step_with_motion(None, Limits::default()).unwrap();
    let sweep = MotionSweep3d {
        radius: 0.14,
        ..cast(Vec3::new(1., 0., -1.), Vec3::ZERO)
    };
    let check = |start, end| {
        frame
            .sweep_upright(
                MotionSweep3d {
                    start,
                    end,
                    ..sweep
                },
                Filter::default(),
                &[],
                Limits::default(),
            )
            .unwrap()
            .impact
    };
    assert!(check(0., 0.1).is_none());
    assert!(check(0.9, 1.).is_none());
    let contact = check(0., 1.).unwrap();
    assert!(!contact.dynamic);
    assert_eq!(contact.hit.body, bar);
    let angle = std::f32::consts::FRAC_PI_4 - (0.2_f32 / 2_f32.sqrt()).asin();
    close(contact.fraction, angle / std::f32::consts::FRAC_PI_2);
    close(contact.hit.normal.length_squared(), 1.);
    assert!(
        contact.hit.normal.x < -0.5 && contact.hit.normal.z < -0.6,
        "{contact:?}"
    );
    close(contact.end_position.x, -0.06);
    near(contact.end_normal, RIGHT * (-1.));
    close(check(0.25, 0.75).unwrap().fraction, contact.fraction);
}

#[test]
fn filters_ties_and_absolute_fractions_share_the_same_frame() {
    let mut scene = world();
    let a = scene
        .insert_kinematic_position_sphere([-2., 0.4, 0.], 0.2)
        .unwrap();
    let b = scene
        .insert_kinematic_position_sphere([-2., -0.4, 0.], 0.2)
        .unwrap();
    scene
        .set_next_kinematic_translation(a, [2., 0.4, 0.])
        .unwrap();
    scene
        .set_next_kinematic_translation(b, [2., -0.4, 0.])
        .unwrap();
    scene
        .set_collision_groups(b, CollisionGroups3d::new(2, 2))
        .unwrap();
    let frame = scene.step_with_motion(None, Limits::default()).unwrap();
    let sweep = MotionSweep3d {
        start: 0.25,
        end: 0.75,
        ..cast(Vec3::ZERO, Vec3::ZERO)
    };
    let check = |filter, excluded: &[BodyId3d]| {
        frame
            .sweep_upright(sweep, filter, excluded, Limits::default())
            .unwrap()
            .impact
    };
    let all = Filter::default();
    let first = check(all, &[]).unwrap();
    assert_eq!(first.hit.body, a);
    close(first.fraction, 0.375);
    let only = Filter {
        bodies: Bodies::FixedAndSupport(b),
        ..all
    };
    assert_eq!(check(only, &[]).unwrap().hit.body, b);
    assert!(frame.poses(a, only).unwrap().is_none());
    assert!(
        frame
            .world()
            .queries(Limits::default())
            .unwrap()
            .kinematic_transform(a, only)
            .unwrap()
            .is_none()
    );
    assert!(frame.poses(b, only).unwrap().is_some());
    assert!(
        check(
            Filter {
                bodies: Bodies::FixedAndDynamic,
                ..all
            },
            &[]
        )
        .is_none()
    );
    assert!(
        check(
            Filter {
                groups: CollisionGroups3d::new(1, 1),
                ..all
            },
            &[a]
        )
        .is_none()
    );
    assert!(
        check(
            Filter {
                exclude: Some(b),
                ..all
            },
            &[a]
        )
        .is_none()
    );
    assert!(
        frame
            .sweep_upright(cast(Vec3::ZERO, RIGHT * 4.), all, &[], Limits::default())
            .unwrap()
            .impact
            .is_none()
    );
}

#[test]
fn invalid_step_and_sweep_limits_do_not_move_or_repeat_the_world() {
    let mut scene = world();
    let b = scene
        .insert_kinematic_position_sphere([-3., 0., 0.], 0.2)
        .unwrap();
    scene.set_translation(b, [2., 0., 0.]).unwrap();
    scene
        .set_next_kinematic_translation(b, [3., 0., 0.])
        .unwrap();
    let limits = Limits::default();
    for dt in [-1., 0., f32::NAN, f32::INFINITY] {
        assert!(matches!(
            scene.step_with_motion(Some(dt), limits),
            Err(QueryError::InvalidTime)
        ));
    }
    assert!(matches!(
        scene.step_with_motion(
            None,
            Limits {
                colliders: 0,
                ..limits
            }
        ),
        Err(QueryError::ColliderLimit { count: 1, limit: 0 })
    ));
    assert_eq!(scene.translation(b), Some([2., 0., 0.]));
    let frame = scene.step_with_motion(None, limits).unwrap();
    let filter = Filter::default();
    let path = cast(Vec3::ZERO, RIGHT * 4.);
    let check = |s, l| frame.sweep_upright(s, filter, &[], l);
    assert!(
        check(cast(Vec3::ZERO, Vec3::ZERO), limits)
            .unwrap()
            .impact
            .is_none()
    );
    assert_eq!(
        check(path, Limits { nodes: 0, ..limits }),
        Err(QueryError::NodeLimit(0))
    );
    assert_eq!(
        check(path, Limits { tests: 0, ..limits }),
        Err(QueryError::TestLimit(0))
    );
    for (start, end) in [
        (0.8, 0.7),
        (-1., 0.),
        (0., 1.1),
        (f32::NAN, 1.),
        (0., f32::INFINITY),
    ] {
        assert_eq!(
            check(MotionSweep3d { start, end, ..path }, limits),
            Err(QueryError::InvalidTime)
        );
    }
    assert_eq!(
        check(MotionSweep3d { radius: 0., ..path }, limits),
        Err(QueryError::InvalidRadius)
    );
    assert_eq!(
        check(
            MotionSweep3d {
                half_height: f32::NAN,
                ..path
            },
            limits
        ),
        Err(QueryError::InvalidHalfHeight)
    );
    assert_eq!(
        check(
            MotionSweep3d {
                center: RIGHT * f32::MAX,
                ..path
            },
            limits
        ),
        Err(QueryError::InvalidBounds)
    );
    let stale = BodyId3d::from_raw_parts(b.index(), b.generation() + 1);
    assert_eq!(
        frame.sweep_upright(path, filter, &[stale], limits),
        Err(QueryError::UnknownBody(stale))
    );
    assert_eq!(
        frame.sweep_upright(path, filter, &[b; 6], limits),
        Err(QueryError::ExclusionLimit(5))
    );
    close(check(path, limits).unwrap().impact.unwrap().fraction, 0.5);
    assert_eq!(frame.world().translation(b), Some([3., 0., 0.]));
}

#[test]
fn frame_bounds_apply_to_both_indexes_and_sphere_spin_keeps_the_normal() {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        ..DynamicsWorldConfig3d::earth_60hz()
    })
    .unwrap();
    let ball = scene.insert_dynamic_sphere([-2., 0., 0.], 0.2).unwrap();
    scene
        .insert_fixed_cuboid([0., -2., 0.], [4., 0.1, 4.])
        .unwrap();
    scene.step(None).unwrap();
    scene
        .apply_impulse_at_point(ball, RIGHT * 0.1, Vec3::new(-2., 0.1, 0.))
        .unwrap();
    scene.set_linear_velocity(ball, [240., 0., 0.]).unwrap();
    let limits = Limits::default();
    let frame = scene
        .step_with_motion(None, Limits { tests: 0, ..limits })
        .unwrap();
    assert_eq!(frame.moving_colliders(), 1);
    let sweep = cast(Vec3::ZERO, Vec3::ZERO);
    let filter = Filter::default();
    assert_eq!(
        frame.sweep_upright(sweep, filter, &[], limits),
        Err(QueryError::TestLimit(0))
    );
    assert_eq!(
        frame
            .queries(limits)
            .unwrap()
            .raycast(ray([0.; 3], DOWN), 4., filter),
        Err(QueryError::TestLimit(0))
    );
    scene.set_translation(ball, [-2., 0., 0.]).unwrap();
    let frame = scene.step_with_motion(None, limits).unwrap();
    let (a, b) = frame.poses(ball, filter).unwrap().unwrap();
    assert_ne!(a.rotation_xyzw, b.rotation_xyzw);
    let hit = frame
        .sweep_upright(sweep, filter, &[], limits)
        .unwrap()
        .impact
        .unwrap();
    near(hit.end_normal, RIGHT);
    near(hit.end_position, RIGHT * 2.2);
}

#[test]
fn crossing_body_is_visible_between_clear_endpoints() {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        ..DynamicsWorldConfig3d::earth_60hz()
    })
    .unwrap();
    let id = scene.insert_dynamic_sphere([-2., 0., 0.], 0.2).unwrap();
    scene.set_linear_velocity(id, [240., 0., 0.]).unwrap();
    let frame = scene.step_with_motion(None, Limits::default()).unwrap();
    let hit = frame
        .sweep_upright(
            cast(Vec3::ZERO, Vec3::ZERO),
            Filter::default(),
            &[],
            Limits::default(),
        )
        .unwrap()
        .impact
        .unwrap();
    assert_eq!(hit.hit.body, id);
    close(hit.fraction, 0.375);
    near(hit.hit.normal, RIGHT);
    near(hit.hit.position, RIGHT * (-0.3));
    near(hit.end_position, RIGHT * 2.2);
    near(hit.end_normal, RIGHT);
    assert!(
        frame
            .world()
            .queries(Limits::default())
            .unwrap()
            .sweep_capsule_y(ray([0.; 3], RIGHT), 0.5, 0.3, 0., Filter::default())
            .unwrap()
            .hit
            .is_none()
    );
}
