use super::*;
use crate::{
    DynamicsBackend3d, DynamicsBackendError3d, DynamicsWorldConfig3d, Ray3d, TriangleMesh3d,
};

mod friction;
mod impulses;
mod mesh;
mod motion;
mod platforms;
mod scene;

const DOWN: Vec3 = Vec3::new(0.0, -1.0, 0.0);
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);
const FLOOR: [[f32; 3]; 4] = [[-5., 0., -5.], [5., 0., -5.], [5., 0., 5.], [-5., 0., 5.]];
const FACES: [[u32; 3]; 2] = [[0, 2, 1], [0, 3, 2]];

fn world() -> RapierDynamicsWorld3d {
    RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz()).unwrap()
}

fn ray(at: [f32; 3], dir: Vec3) -> Ray3d {
    Ray3d::new(Vec3::new(at[0], at[1], at[2]), dir).unwrap()
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() <= 0.0002, "expected {b}, got {a}");
}

fn near(a: Vec3, b: Vec3) {
    close(a.x, b.x);
    close(a.y, b.y);
    close(a.z, b.z);
}

#[test]
fn floor_before_step_after_teleport_and_after_step() {
    let mut scene = world();
    let floor = scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    let path = ray([0.75, 4., -1.], DOWN * 4.);
    let static_mesh = TriangleMesh3d::from_indexed(
        &FLOOR.map(|[x, y, z]| Vec3::new(x, y, z)),
        &[0, 2, 1, 0, 3, 2],
    )
    .unwrap();
    let expected = static_mesh.raycast(path, 4.).unwrap().unwrap();
    for (phase, y) in [0., 0., 1., 1.].into_iter().enumerate() {
        match phase {
            1 | 3 => scene.step(None).unwrap(),
            2 => scene.set_translation(floor, [0., 1., 0.]).unwrap(),
            _ => {}
        }
        let q = scene.queries(Limits::default()).unwrap();
        assert_eq!(q.uses_simulation_index(), phase % 2 == 1);
        let filter = Filter::default();
        let hits = [
            q.raycast(path, 4., filter).unwrap(),
            q.sweep_ball(path, 0.5, 4., filter).unwrap(),
            q.sweep_capsule_y(path, 0.75, 0.5, 4., filter).unwrap(),
        ];
        for (result, bottom) in hits.into_iter().zip([0., 0.5, 1.25]) {
            let hit = result.hit.unwrap();
            assert_eq!(hit.body, floor);
            assert_eq!(hit.triangle, Some(expected.triangle as u32));
            close(hit.distance, expected.distance - y - bottom);
            near(hit.position, expected.position + Vec3::new(0., y, 0.));
            near(hit.normal, expected.normal);
            close(hit.penetration, 0.);
            assert_eq!(result.stats.triangles, 2);
        }
        assert!(
            q.raycast(path, 4. - y - 0.01, filter)
                .unwrap()
                .hit
                .is_none()
        );
        assert!(
            q.sweep_ball(path, 0.5, 3.5 - y - 0.01, filter)
                .unwrap()
                .hit
                .is_none()
        );
        assert!(
            q.sweep_capsule_y(path, 0.75, 0.5, 2.75 - y - 0.01, filter)
                .unwrap()
                .hit
                .is_none()
        );
    }
}

#[test]
fn sweeps_hit_a_wall_from_either_side_without_tunneling() {
    let mut scene = world();
    scene
        .insert_fixed_trimesh(
            &[[2., -3., -4.], [2., 4., -4.], [2., 4., 4.], [2., -3., 4.]],
            &FACES,
        )
        .unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    for sign in [-1., 1.] {
        let path = ray([2. - sign * 7., 1., 0.8], RIGHT * sign);
        for (result, radius) in [
            (q.raycast(path, 20., Filter::default()), 0.),
            (q.sweep_ball(path, 0.3, 20., Filter::default()), 0.3),
            (
                q.sweep_capsule_y(path, 0.7, 0.3, 20., Filter::default()),
                0.3,
            ),
        ] {
            let hit = result.unwrap().hit.unwrap();
            close(hit.distance, 7. - radius);
            near(hit.normal, RIGHT * -sign);
            close(hit.position.x, 2.);
            close(hit.position.z, 0.8);
        }
    }
}

#[test]
fn penetration_and_tangency_are_explicit() {
    let mut scene = world();
    scene.insert_fixed_trimesh(&FLOOR, &FACES).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let separating = Filter {
        initial: InitialContact::IgnoreSeparating,
        ..Default::default()
    };
    for (h, y) in [(0., 0.3), (0.5, 0.8), (0., 0.5), (0.5, 1.0)] {
        let cast = |direction, filter| {
            let path = ray([0.4, y, -1.], direction);
            if h == 0. {
                q.sweep_ball(path, 0.5, 2., filter).unwrap()
            } else {
                q.sweep_capsule_y(path, h, 0.5, 2., filter).unwrap()
            }
        };
        let hit = cast(DOWN, Filter::default()).hit.unwrap();
        close(hit.distance, 0.);
        close(hit.penetration, h + 0.5 - y);
        near(hit.normal, DOWN * -1.);
        assert!(cast(DOWN, separating).hit.is_some());
        assert!(cast(DOWN * -1., separating).hit.is_none());
        assert!(cast(RIGHT, separating).hit.is_none());
        assert!(
            cast(
                DOWN,
                Filter {
                    initial: InitialContact::Ignore,
                    ..separating
                }
            )
            .hit
            .is_none()
        );
    }
}

#[test]
fn malformed_mesh_does_not_insert_empty_or_undefined_geometry() {
    let mut scene = world();
    let points = [[0., 0., 0.], [1., 0., 1.], [2., 0., 2.], [2., 0., 0.]];
    for face in [[0, 0, 0], [0, 1, 2], [1, 2, 4]] {
        assert_eq!(
            scene.insert_fixed_trimesh(&points, &[face]),
            Err(DynamicsBackendError3d::TrimeshFailed)
        );
    }
    let mut invalid = points;
    invalid[1][1] = f32::NAN;
    assert_eq!(
        scene.insert_fixed_trimesh(&invalid, &[[0, 1, 3]]),
        Err(DynamicsBackendError3d::NonFiniteInput)
    );
    invalid[1][1] = f32::MAX;
    assert_eq!(
        scene.insert_fixed_trimesh(&invalid, &[[0, 1, 3]]),
        Err(DynamicsBackendError3d::TrimeshFailed)
    );
    scene
        .queries(Limits {
            colliders: 0,
            ..Default::default()
        })
        .unwrap();
    scene
        .insert_fixed_trimesh(&points, &[[0, 1, 2], [0, 2, 3]])
        .unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    let hit = q
        .raycast(ray([1., 1., 0.5], DOWN), 1., Filter::default())
        .unwrap()
        .hit
        .unwrap();
    assert_eq!(hit.triangle, Some(0));
}

#[test]
fn ray_starting_inside_closed_primitive_gets_an_outward_normal_and_depth() {
    let mut scene = world();
    scene.insert_dynamic_sphere([0., 0., 0.], 2.).unwrap();
    let q = scene.queries(Limits::default()).unwrap();
    for x in [0., 0.25, 2.] {
        let hit = q
            .raycast(ray([x, 0., 0.], RIGHT), 0., Filter::default())
            .unwrap()
            .hit
            .unwrap();
        near(hit.normal, RIGHT);
        near(hit.position, RIGHT * 2.);
        close(hit.penetration, 2. - x);
        close(hit.distance, 0.);
    }
}
