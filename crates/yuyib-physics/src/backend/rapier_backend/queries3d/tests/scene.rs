use super::*;

#[test]
fn upright_sweep_ignores_actor_and_support_only_for_this_query() {
    let mut scene = world();
    let floor = scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    let lift = scene
        .insert_kinematic_position_cuboid([0., 2., 0.], [1., 0.2, 1.])
        .unwrap();
    let actor = scene
        .insert_kinematic_position_sphere([0., 4., 0.], 0.3)
        .unwrap();
    let stale = BodyId3d::from_raw_parts(lift.index(), lift.generation() + 1);
    let path = ray([0., 5., 0.], DOWN);
    let filter = Filter {
        exclude: Some(actor),
        ..Default::default()
    };
    for indexed in [false, true] {
        if indexed {
            scene.step(None).unwrap();
        }
        let q = scene.queries(Limits::default()).unwrap();
        assert_eq!(
            q.kinematic_translation(lift, filter),
            Ok(Some(Vec3::new(0., 2., 0.)))
        );
        assert_eq!(q.kinematic_translation(actor, filter), Ok(None));
        assert_eq!(q.kinematic_translation(floor, filter), Ok(None));
        assert_eq!(
            q.kinematic_translation(stale, filter),
            Err(QueryError::UnknownBody(stale))
        );
        for h in [0., 0.5] {
            let result = q
                .sweep_upright(path, h, 0.2, 6., filter, Some(lift))
                .unwrap();
            assert_eq!(result.hit.unwrap().body, floor);
            assert_eq!(result.stats.colliders, 1);
            let visible = q.sweep_upright(path, h, 0.2, 6., filter, None).unwrap();
            assert_eq!(visible.hit.unwrap().body, lift);
            assert_eq!(
                q.sweep_upright(path, h, 0.2, 6., filter, Some(stale)),
                Err(QueryError::UnknownBody(stale))
            );
        }
        assert_eq!(
            q.sweep_upright(path, -1., 0.2, 6., filter, None),
            Err(QueryError::InvalidHalfHeight)
        );
        assert_eq!(
            q.sweep_capsule_y(path, 0., 0.2, 6., filter),
            Err(QueryError::InvalidHalfHeight)
        );
    }
}

#[test]
fn filters_apply_to_all_casts_and_both_group_directions() {
    let mut scene = world();
    let floor = scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    let lift = scene
        .insert_kinematic_position_cuboid([0., 2., 0.], [1., 0.25, 1.])
        .unwrap();
    let actor = scene.insert_dynamic_sphere([0., 4., 0.], 0.5).unwrap();
    let trigger = scene
        .insert_trigger_cuboid([0., 6., 0.], [1., 0.25, 1.])
        .unwrap();
    scene
        .set_collision_groups(lift, CollisionGroups3d::new(2, 4))
        .unwrap();
    for ready in [false, true] {
        if ready {
            scene.step(None).unwrap();
        }
        let q = scene.queries(Limits::default()).unwrap();
        let p = ray([0., 8., 0.], DOWN);
        let all = Filter::default();
        let solid = Filter {
            bodies: Bodies::FixedAndKinematic,
            ..all
        };
        for (f, expected) in [
            (all, actor),
            (
                Filter {
                    include_sensors: true,
                    ..all
                },
                trigger,
            ),
            (
                Filter {
                    bodies: Bodies::Fixed,
                    ..all
                },
                floor,
            ),
            (
                Filter {
                    bodies: Bodies::Dynamic,
                    ..all
                },
                actor,
            ),
            (
                Filter {
                    bodies: Bodies::Kinematic,
                    ..all
                },
                lift,
            ),
            (
                Filter {
                    exclude: Some(actor),
                    ..all
                },
                lift,
            ),
            (
                Filter {
                    groups: CollisionGroups3d::new(4, 2),
                    ..solid
                },
                lift,
            ),
            (
                Filter {
                    groups: CollisionGroups3d::new(1, 2),
                    ..solid
                },
                floor,
            ),
            (
                Filter {
                    groups: CollisionGroups3d::new(4, 8),
                    ..solid
                },
                floor,
            ),
        ] {
            for result in [
                q.raycast(p, 8., f),
                q.sweep_ball(p, 0.25, 8., f),
                q.sweep_capsule_y(p, 0.5, 0.25, 8., f),
            ] {
                let hit = result.unwrap().hit.unwrap();
                assert_eq!(hit.body, expected, "{f:?}");
                assert_eq!(hit.sensor, expected == trigger);
                assert!(hit.normal.y > 0.999, "{hit:?}");
            }
        }
        let hidden = Filter {
            groups: CollisionGroups3d::new(0, 0),
            ..all
        };
        let miss = q.raycast(p, 8., hidden).unwrap();
        assert_eq!(miss.stats.tests, 0);
        assert!(miss.hit.is_none());
    }
}

#[test]
fn pose_changes_never_consume_trigger_events_or_expose_future_targets() {
    let mut scene = world();
    let trigger = scene.insert_trigger_sphere([0.; 3], 1.).unwrap();
    let sphere = scene.insert_dynamic_sphere([0.; 3], 0.2).unwrap();
    let p = ray([0., 6., 0.], DOWN);
    let probe = |scene: &RapierDynamicsWorld3d, indexed| {
        let q = scene.queries(Limits::default()).unwrap();
        assert_eq!(q.uses_simulation_index(), indexed);
        q.raycast(p, 10., Filter::default()).unwrap().hit.unwrap()
    };
    assert_eq!(probe(&scene, false).body, sphere);
    assert!(scene.collect_trigger_overlaps().is_empty());
    scene.step(None).unwrap();
    assert_eq!(probe(&scene, true).body, sphere);
    assert_eq!(scene.collect_trigger_overlaps(), [(trigger, sphere)]);
    let lift = scene
        .insert_kinematic_position_cuboid([0., 2., 0.], [1., 0.25, 1.])
        .unwrap();
    assert_eq!(probe(&scene, false).body, lift);
    scene
        .set_next_kinematic_translation(lift, [0., 3., 0.])
        .unwrap();
    close(probe(&scene, false).distance, 3.75);
    scene.step(None).unwrap();
    close(probe(&scene, true).distance, 2.75);
    scene
        .set_next_kinematic_translation(lift, [0., 4., 0.])
        .unwrap();
    close(probe(&scene, true).distance, 2.75);
    scene.set_translation(lift, [0., 1.5, 0.]).unwrap();
    scene.set_translation(sphere, [8., 0., 0.]).unwrap();
    close(probe(&scene, false).distance, 4.25);
    scene.step(None).unwrap();
    close(probe(&scene, true).distance, 4.25);
    assert!(scene.collect_trigger_overlaps().is_empty());
}

#[test]
fn deterministic_equal_distance_ties_and_closer_body_wins() {
    let mut scene = world();
    let first = scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    let second = scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    for k in 1..=64 {
        scene
            .insert_fixed_cuboid([k as f32 * 2., 0., 0.], [0.25; 3])
            .unwrap();
    }
    let p = ray([0., 4., 0.], DOWN);
    let f = Filter::default();
    for phase in 0..6 {
        if phase == 2 {
            scene.set_translation(second, [0., 0.0001, 0.]).unwrap();
        }
        if phase == 4 {
            scene.set_translation(second, [0.; 3]).unwrap();
        }
        if phase % 2 == 1 {
            scene.step(None).unwrap();
        }
        let q = scene.queries(Limits::default()).unwrap();
        let expected = if phase == 2 || phase == 3 {
            second
        } else {
            first
        };
        for _ in 0..16 {
            for result in [
                q.raycast(p, 4., f),
                q.sweep_ball(p, 0.25, 4., f),
                q.sweep_capsule_y(p, 0.5, 0.25, 4., f),
            ] {
                let hit = result.unwrap().hit.unwrap();
                assert_eq!(hit.body, expected);
                assert_eq!(hit.triangle, Some(0));
            }
        }
    }
}

#[test]
fn invalid_inputs_and_stale_handles_leave_state_unchanged() {
    let mut scene = world();
    let body = scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    let stale = BodyId3d::from_raw_parts(body.index(), body.generation() + 1);
    let p = ray([0., 2., 0.], DOWN);
    let f = Filter::default();
    assert_eq!(
        scene.set_translation(stale, [0.; 3]),
        Err(DynamicsBackendError3d::UnknownBody(stale))
    );
    assert_eq!(
        scene.set_translation(body, [f32::NAN; 3]),
        Err(DynamicsBackendError3d::NonFiniteInput)
    );
    assert_eq!(scene.translation(body), Some([0.; 3]));
    let q = scene.queries(Limits::default()).unwrap();
    assert_eq!(
        q.raycast(
            p,
            3.,
            Filter {
                exclude: Some(stale),
                ..f
            }
        ),
        Err(QueryError::UnknownBody(stale))
    );
    for bad in [f32::INFINITY, f32::NAN, -1.] {
        assert_eq!(q.raycast(p, bad, f), Err(QueryError::InvalidDistance));
    }
    for bad in [0., f32::INFINITY, f32::NAN, -1.] {
        assert_eq!(q.sweep_ball(p, bad, 3., f), Err(QueryError::InvalidRadius));
        assert_eq!(
            q.sweep_capsule_y(p, bad, 0.3, 3., f),
            Err(QueryError::InvalidHalfHeight)
        );
        assert_eq!(
            q.sweep_capsule_y(p, 0.4, bad, 3., f),
            Err(QueryError::InvalidRadius)
        );
    }
    assert_eq!(q.raycast(p, f32::MAX, f), Err(QueryError::InvalidBounds));
    assert_eq!(
        q.sweep_ball(p, f32::MAX, 1., f),
        Err(QueryError::InvalidBounds)
    );
    assert!(Ray3d::new(Vec3::ZERO, Vec3::ZERO).is_err());
    assert!(Ray3d::new(Vec3::new(f32::NAN, 1., 0.), DOWN).is_err());
}

#[test]
fn limits_are_inclusive_and_never_report_partial_hits() {
    let mut scene = world();
    let p = ray([0., 4., 0.], DOWN);
    let f = Filter::default();
    let empty = scene
        .queries(Limits {
            colliders: 0,
            nodes: 0,
            tests: 0,
        })
        .unwrap();
    assert_eq!(empty.raycast(p, 4., f), Ok(QueryResult::default()));
    scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    scene.insert_trigger_sphere([0., 1., 0.], 0.25).unwrap();
    let normal = Limits::default();
    assert!(matches!(
        scene.queries(Limits {
            colliders: 1,
            ..normal
        }),
        Err(QueryError::ColliderLimit { count: 2, limit: 1 })
    ));
    for after_step in [false, true] {
        if after_step {
            scene.step(None).unwrap();
        }
        let call = |limits| {
            scene
                .queries(limits)
                .unwrap()
                .sweep_capsule_y(p, 0.5, 0.25, 4., f)
        };
        let full = call(normal).unwrap();
        let nodes = full.stats.nodes;
        assert!(full.hit.is_some());
        assert_eq!(full.stats.tests, 2);
        assert_eq!(
            call(Limits {
                colliders: 2,
                nodes,
                tests: 2
            }),
            Ok(full)
        );
        for n in [0, nodes - 1] {
            assert_eq!(
                call(Limits { nodes: n, ..normal }),
                Err(QueryError::NodeLimit(n))
            );
        }
        for n in [0, 1] {
            assert_eq!(
                call(Limits { tests: n, ..normal }),
                Err(QueryError::TestLimit(n))
            );
        }
    }
}

#[test]
fn outward_rays_on_closed_surfaces_and_platform_tangents() {
    let mut scene = world();
    scene.insert_dynamic_capsule([0.; 3], 0.75, 0.5).unwrap();
    scene
        .insert_kinematic_position_cuboid([5., -0.5, 0.], [3., 0.5, 3.])
        .unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let f = Filter::default();
    let skip = Filter {
        initial: InitialContact::IgnoreSeparating,
        ..f
    };
    for (at, outward) in [([0.5, 0., 0.], RIGHT), ([5., 0., 0.], DOWN * -1.)] {
        let p = ray(at, outward);
        let hit = q.raycast(p, 1., f).unwrap().hit.unwrap();
        near(hit.normal, outward);
        assert!(q.raycast(p, 1., skip).unwrap().hit.is_none());
    }
    let p = ray([5.75, 1., 0.2], RIGHT);
    let touch = q.sweep_capsule_y(p, 0.5, 0.5, 1., f).unwrap().hit.unwrap();
    close(touch.distance, 0.);
    let fall = q
        .sweep_capsule_y(ray([5.75, 4., 0.2], DOWN), 0.5, 0.5, 3., f)
        .unwrap()
        .hit
        .unwrap();
    close(fall.distance, 3.);
    near(fall.position, Vec3::new(5.75, 0., 0.2));
    near(fall.normal, DOWN * -1.);
    near(touch.normal, DOWN * -1.);
    assert!(
        q.sweep_capsule_y(p, 0.5, 0.5, 1., skip)
            .unwrap()
            .hit
            .is_none()
    );
}

#[test]
fn dynamic_teleport_preserves_velocity_and_updates_both_indices() {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        default_dt: 1. / 60.,
    })
    .unwrap();
    let ball = scene.insert_dynamic_sphere([0.; 3], 0.25).unwrap();
    scene.set_linear_velocity(ball, [60., 0., 0.]).unwrap();
    for x in [0., 1., 40., 41.] {
        if x == 40. {
            scene.set_translation(ball, [x, 0., 0.]).unwrap();
        } else if x != 0. {
            scene.step(None).unwrap();
        }
        close(scene.translation(ball).unwrap()[0], x);
        let q = scene.queries(Limits::default()).unwrap();
        let find = |at| {
            q.raycast(ray([at, 2., 0.], DOWN), 2., Filter::default())
                .unwrap()
                .hit
        };
        let hit = find(x).unwrap();
        close(hit.distance, 1.75);
        assert!(find(x - 1.).is_none());
        if x >= 40. {
            assert!(find(1.).is_none());
        }
    }
}

#[test]
fn overflowing_bounds_reject_the_batch_before_bvh_construction() {
    let mut scene = world();
    scene
        .insert_fixed_cuboid([f32::MAX, 0., 0.], [1.; 3])
        .unwrap();
    assert!(matches!(
        scene.queries(Limits::default()),
        Err(QueryError::InvalidBounds)
    ));
}
