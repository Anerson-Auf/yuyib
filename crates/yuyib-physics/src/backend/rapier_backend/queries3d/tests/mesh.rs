use super::*;

#[test]
fn cylindrical_side_hits_a_thin_strip_and_keeps_the_inclusive_endpoint() {
    let mut scene = world();
    scene
        .insert_fixed_trimesh(
            &[[1., 0.4, -1.], [1., 0.6, -1.], [1., 0.6, 1.], [1., 0.4, 1.]],
            &FACES,
        )
        .unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let p = ray([0.; 3], RIGHT);
    let f = Filter::default();
    assert!(q.raycast(p, 3., f).unwrap().hit.is_none());
    assert!(q.sweep_ball(p, 0.25, 3., f).unwrap().hit.is_none());
    assert!(
        q.sweep_capsule_y(p, 1., 0.25, 0.7499, f)
            .unwrap()
            .hit
            .is_none()
    );
    let hit = q
        .sweep_capsule_y(p, 1., 0.25, 0.75, f)
        .unwrap()
        .hit
        .unwrap();
    close(hit.distance, 0.75);
    near(hit.normal, RIGHT * -1.);
    assert!((0.4..=0.6).contains(&hit.position.y));
}

#[test]
fn empty_half_of_a_triangle_box_and_rounded_edge() {
    let mut scene = world();
    scene
        .insert_fixed_trimesh(&[[0., 0., 0.], [2., 0., 0.], [0., 0., 2.]], &[[0, 2, 1]])
        .unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let p = ray([1.8, 2., 1.8], DOWN);
    let f = Filter::default();
    for miss in [
        q.raycast(p, 4., f),
        q.sweep_ball(p, 0.25, 4., f),
        q.sweep_capsule_y(p, 0.7, 0.25, 4., f),
    ] {
        let result = miss.unwrap();
        assert_eq!(result.stats.triangles, 1);
        assert!(result.hit.is_none());
    }
    let p = ray([0.75, 2., -0.3], DOWN);
    let hit = q.sweep_ball(p, 0.5, 3., f).unwrap().hit.unwrap();
    close(hit.distance, 1.6);
    near(hit.position, Vec3::new(0.75, 0., 0.));
    near(hit.normal, Vec3::new(0., 0.8, -0.6));
    let graze = ray([0.75, 2., -0.5], DOWN);
    let tangent = q.sweep_ball(graze, 0.5, 3., f).unwrap().hit.unwrap();
    close(tangent.distance, 2.);
    assert!(q.sweep_ball(graze, 0.5, 1.9999, f).unwrap().hit.is_none());
}

#[test]
fn deep_start_and_ignored_initial_face_keep_later_surface_of_same_mesh() {
    let mut scene = world();
    let mut vertices = FLOOR.to_vec();
    vertices.extend(FLOOR.map(|[x, _, z]| [x, -2., z]));
    scene
        .insert_fixed_trimesh(&vertices, &[[0, 2, 1], [4, 6, 5]])
        .unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let p = ray([2., 0.125, -2.], DOWN);
    let f = Filter::default();
    let start = q.sweep_capsule_y(p, 0.5, 0.25, 0., f).unwrap().hit.unwrap();
    close(start.distance, 0.);
    close(start.penetration, 0.625);
    near(start.normal, DOWN * -1.);
    let later = q
        .sweep_capsule_y(
            p,
            0.5,
            0.25,
            3.,
            Filter {
                initial: InitialContact::Ignore,
                ..f
            },
        )
        .unwrap()
        .hit
        .unwrap();
    assert_eq!(later.triangle, Some(1));
    close(later.distance, 1.375);
    near(later.position, Vec3::new(2., -2., -2.));
}

#[test]
fn slope_matches_static_sphere_resolution_and_long_oblique_rays() {
    let vertices = FLOOR.map(|[x, _, z]| [x, x * 0.5 - z * 0.25, z]);
    let reference = TriangleMesh3d::from_indexed(
        &vertices.map(|[x, y, z]| Vec3::new(x, y, z)),
        FACES.as_flattened(),
    )
    .unwrap();
    let mut scene = world();
    scene.insert_fixed_trimesh(&vertices, &FACES).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let f = Filter::default();
    for x in -3..=3 {
        for z in -3..=3 {
            let at = Vec3::new(x as f32 + 0.25, 0., z as f32 - 0.25);
            let surface = at - DOWN * (at.x * 0.5 - at.z * 0.25);
            let direction = Vec3::new(0.5, -1., -0.25);
            let path = Ray3d::new(surface - direction * 100., direction).unwrap();
            let expected = reference.raycast(path, 200.).unwrap().unwrap();
            let hit = q.raycast(path, 200., f).unwrap().hit.unwrap();
            near(hit.position, expected.position);
            near(hit.normal, expected.normal);
            close(hit.distance, expected.distance);
            let sphere = q.sweep_ball(path, 0.25, 200., f).unwrap().hit.unwrap();
            close(sphere.distance, expected.distance - 0.25);
            near(sphere.position, surface);
            let start = surface + sphere.normal * 0.125;
            let resolved = reference.resolve_sphere(start, 0.25, 4).unwrap();
            let initial = q
                .sweep_ball(Ray3d::new(start, DOWN).unwrap(), 0.25, 0., f)
                .unwrap()
                .hit
                .unwrap();
            // Статический resolve_sphere добавляет зазор 0,5 мм после коррекции.
            close(initial.penetration, 0.125);
            near(
                resolved.position,
                start + initial.normal * (initial.penetration + 0.0005),
            );
            assert!(resolved.ground_contact);
        }
    }
}

#[test]
fn nominal_tangent_at_f32_sum_is_an_initial_contact() {
    let mut scene = world();
    scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let r = 0.4;
    let h = 0.7;
    let p = ray([0.75, h + r, -1.], DOWN);
    let touch = q
        .sweep_capsule_y(p, h, r, 0., Filter::default())
        .unwrap()
        .hit
        .unwrap();
    close(touch.distance, 0.);
    close(touch.penetration, 0.);
    let f = Filter {
        initial: InitialContact::Ignore,
        ..Default::default()
    };
    assert!(q.sweep_capsule_y(p, h, r, 0.1, f).unwrap().hit.is_none());
}

#[test]
fn reported_distance_can_be_reused_as_the_inclusive_limit() {
    let mut scene = world();
    scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let f = Filter::default();
    for i in 1..16 {
        let p = ray([-1., 3., 1.], Vec3::new(i as f32 * 0.05, -1., -0.375));
        let paths = |d| {
            [
                q.raycast(p, d, f).unwrap().hit,
                q.sweep_ball(p, 0.3, d, f).unwrap().hit,
                q.sweep_capsule_y(p, 0.6, 0.3, d, f).unwrap().hit,
            ]
        };
        for (index, hit) in paths(10.).into_iter().enumerate() {
            let hit = hit.unwrap();
            assert!(
                paths(hit.distance)[index].is_some(),
                "{index} {p:?} {hit:?}"
            );
            assert!(paths(hit.distance.next_down())[index].is_none());
        }
    }
}

#[test]
fn penetration_along_reported_normal_clears_the_shared_floor_edge() {
    let mut scene = world();
    scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    for sign in [-1., 1.] {
        let start = Vec3::new(0., 0.125 * sign, 0.);
        let report = |at| {
            q.sweep_capsule_y(
                Ray3d::new(at, DOWN * sign).unwrap(),
                0.5,
                0.25,
                0.,
                Filter::default(),
            )
            .unwrap()
            .hit
            .unwrap()
        };
        let hit = report(start);
        near(hit.normal, DOWN * -sign);
        close(hit.penetration, 0.625);
        close(report(start + hit.normal * hit.penetration).penetration, 0.);
    }
}
