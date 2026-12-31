use super::*;

#[test]
fn malformed_quaternions_do_not_replace_the_pending_transform() {
    let mut scene = world();
    let deck = scene
        .insert_kinematic_position_cuboid([0.; 3], [3., 0.25, 2.])
        .unwrap();
    let (s, c) = 0.3_f32.sin_cos();
    let target = KinematicTransform {
        translation: Vec3::new(1., 2., 3.),
        rotation_xyzw: [s, 0., 0., c],
    };
    scene.set_next_kinematic_transform(deck, target).unwrap();
    for rotation_xyzw in [
        [0.; 4],
        [0., 0., 0., 1.1],
        [f32::NAN, 0., 0., 1.],
        [0., f32::INFINITY, 0., 0.],
    ] {
        assert_eq!(
            scene.set_next_kinematic_transform(
                deck,
                KinematicTransform {
                    rotation_xyzw,
                    ..target
                }
            ),
            Err(KinematicPoseError::InvalidPose)
        );
    }
    let pose = |w: &RapierDynamicsWorld3d| {
        w.queries(Limits::default())
            .unwrap()
            .kinematic_transform(deck, Filter::default())
            .unwrap()
            .unwrap()
    };
    assert_eq!(pose(&scene), KinematicTransform::default());
    scene.step(None).unwrap();
    near(pose(&scene).translation, target.translation);
    for (a, b) in pose(&scene)
        .rotation_xyzw
        .into_iter()
        .zip(target.rotation_xyzw)
    {
        close(a, b);
    }
    let q = scene.queries(Limits::default()).unwrap();
    let down = ray([1., 4., 3.], DOWN);
    let (sin, cos) = 0.6_f32.sin_cos();
    for half in [0., 0.5] {
        let hit = q
            .sweep_upright(down, half, 0.3, 4., Filter::default(), None)
            .unwrap()
            .hit
            .unwrap();
        near(hit.normal, Vec3::new(0., cos, sin));
        close(hit.distance, 2. - half - 0.55 / cos);
        near(
            hit.position,
            Vec3::new(1., 4. - hit.distance - half, 3.) - hit.normal * 0.3,
        );
    }
}

#[test]
fn equivalent_rotations_choose_the_same_half_turn() {
    let at = Vec3::new(0., 1., 0.);
    for sign in [1., -1.] {
        let pose = KinematicTransform {
            rotation_xyzw: [sign, 0., 0., 0.],
            ..KinematicTransform::default()
        };
        let path = KinematicTransform::default()
            .point_motion(pose, at)
            .unwrap();
        near(at + path.displacement_at(0.5), Vec3::new(0., 0., 1.));
        near(at + path.displacement_at(1.), Vec3::new(0., -1., 0.));
    }
}

#[test]
fn vertical_sweeps_find_submillimeter_gaps_above_a_rotating_deck() {
    let mut scene = world();
    let deck = scene
        .insert_kinematic_position_cuboid([0., -0.1, 0.], [8., 0.1, 8.])
        .unwrap();
    let yaw = std::f32::consts::TAU * 4. / 60.;
    scene
        .set_next_kinematic_pose(
            deck,
            KinematicPose {
                translation: Vec3::new(0., -0.1, 0.),
                yaw_radians: yaw,
            },
        )
        .unwrap();
    scene.step(None).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    for half in [0., 0.5] {
        let origin = [7.261_552, 0.300_978_3 + half, 2.787_449_4];
        let cast = |distance| {
            q.sweep_upright(
                ray(origin, DOWN),
                half,
                0.3,
                distance,
                Filter::default(),
                None,
            )
            .unwrap()
            .hit
        };
        let hit = cast(0.12).expect("missed top face");
        assert_eq!(hit.body, deck);
        near(hit.normal, DOWN * -1.);
        near(hit.position, Vec3::new(origin[0], 0., origin[2]));
        assert!((hit.distance - 0.000_978_3).abs() < 1e-6);
        assert_eq!(cast(hit.distance), Some(hit));
        assert_eq!(cast(hit.distance.next_down()), None);
    }
}

#[test]
fn vertical_sweeps_recover_rotated_edges_and_corners_from_both_sides() {
    let mut scene = world();
    let deck = scene
        .insert_kinematic_position_cuboid([0.; 3], [2., 0.25, 1.])
        .unwrap();
    let yaw = 0.65_f32;
    let (s, c) = yaw.sin_cos();
    let rotate = |x: f32, y, z: f32| Vec3::new(c * x + s * z, y, c * z - s * x);
    scene
        .set_next_kinematic_pose(
            deck,
            KinematicPose {
                translation: Vec3::ZERO,
                yaw_radians: yaw,
            },
        )
        .unwrap();
    scene.step(None).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    for sign in [-1., 1.] {
        for half in [0., 0.5] {
            let cast = |x, z| {
                let at = rotate(x, sign * (2. + half), z);
                let path = Ray3d::new(at, DOWN * sign).unwrap();
                q.sweep_upright(path, half, 0.5, 3., Filter::default(), None)
                    .unwrap()
                    .hit
            };
            for (dx, dz) in [(0.3, 0.), (0.18, 0.24)] {
                let hit = cast(2. + dx, 1. + dz).unwrap();
                close(hit.distance, 1.35);
                near(hit.normal, rotate(dx * 2., sign * 0.8, dz * 2.));
                near(hit.position, rotate(2., sign * 0.25, 1.));
            }
            assert_eq!(cast(2.4, 1.4), None);
        }
    }
}

#[test]
fn platform_pose_is_published_with_its_collider_on_the_next_step() {
    let mut scene = world();
    let deck = scene
        .insert_kinematic_position_cuboid([0.; 3], [3., 0.1, 0.3])
        .unwrap();
    let target = KinematicPose {
        translation: Vec3::new(1., 1., 0.),
        yaw_radians: std::f32::consts::FRAC_PI_2,
    };
    let filter = Filter::default();
    let cast = |scene: &RapierDynamicsWorld3d, x, z| {
        scene
            .queries(Limits::default())
            .unwrap()
            .raycast(ray([x, 4., z], DOWN), 8., filter)
            .unwrap()
            .hit
            .map(|hit| hit.body)
    };
    scene.set_next_kinematic_pose(deck, target).unwrap();
    assert_eq!(
        scene
            .queries(Limits::default())
            .unwrap()
            .kinematic_pose(deck, filter),
        Ok(Some(KinematicPose::default()))
    );
    assert_eq!(cast(&scene, 2., 0.), Some(deck));
    assert_eq!(cast(&scene, 1., 2.), None);
    scene.step(None).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let pose = q.kinematic_pose(deck, filter).unwrap().unwrap();
    near(pose.translation, target.translation);
    close(pose.yaw_radians, target.yaw_radians);
    assert_eq!(
        q.kinematic_pose(
            deck,
            Filter {
                exclude: Some(deck),
                ..filter
            }
        ),
        Ok(None)
    );
    assert_eq!(cast(&scene, 2., 0.), None);
    assert_eq!(cast(&scene, 1., 2.), Some(deck));
    scene
        .set_next_kinematic_pose(deck, KinematicPose::default())
        .unwrap();
    scene.set_translation(deck, [3., 2., 0.]).unwrap();
    assert_eq!(cast(&scene, 3., 2.), Some(deck));
    scene.step(None).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let pose = q.kinematic_pose(deck, filter).unwrap().unwrap();
    near(pose.translation, Vec3::new(3., 2., 0.));
    close(pose.yaw_radians, target.yaw_radians);
    assert_eq!(cast(&scene, 3., 2.), Some(deck));
}

#[test]
fn invalid_pose_does_not_replace_an_accepted_target() {
    let mut scene = world();
    let deck = scene
        .insert_kinematic_position_cuboid([0.; 3], [1.; 3])
        .unwrap();
    let target = KinematicPose {
        translation: Vec3::new(1., 2., 3.),
        yaw_radians: -0.5,
    };
    scene.set_next_kinematic_pose(deck, target).unwrap();
    for pose in [
        KinematicPose {
            translation: Vec3::new(f32::MAX, 1., 2.),
            ..target
        },
        KinematicPose {
            translation: Vec3::new(1., f32::NAN, 2.),
            ..target
        },
        KinematicPose {
            yaw_radians: f32::INFINITY,
            ..target
        },
        KinematicPose {
            yaw_radians: f32::NAN,
            ..target
        },
    ] {
        assert_eq!(
            scene.set_next_kinematic_pose(deck, pose),
            Err(KinematicPoseError::InvalidPose)
        );
    }
    let stale = BodyId3d::from_raw_parts(deck.index(), deck.generation() + 1);
    assert_eq!(
        scene.set_next_kinematic_pose(stale, target),
        Err(KinematicPoseError::UnknownBody(stale))
    );
    for other in [
        scene.insert_fixed_cuboid([10.; 3], [1.; 3]).unwrap(),
        scene.insert_dynamic_sphere([20.; 3], 1.).unwrap(),
        scene.insert_kinematic_cuboid([30.; 3], [1.; 3]).unwrap(),
    ] {
        assert_eq!(
            scene.set_next_kinematic_pose(other, target),
            Err(KinematicPoseError::NotPositionBased(other))
        );
    }
    scene.step(None).unwrap();
    let pose = scene
        .queries(Limits::default())
        .unwrap()
        .kinematic_pose(deck, Filter::default())
        .unwrap()
        .unwrap();
    near(pose.translation, target.translation);
    close(pose.yaw_radians, target.yaw_radians);
}
