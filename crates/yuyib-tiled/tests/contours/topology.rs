use super::{Contour2d, IDENTITY, LAYER, TILE, WALL, cooked, line, objects, polygon};
use std::collections::BTreeSet;

type Point = [f32; 2];

fn signed([a, b, c]: [Point; 3]) -> f64 {
    let edge = |from: Point, to: Point| {
        f64::from(from[0]) * f64::from(to[1]) - f64::from(from[1]) * f64::from(to[0])
    };
    (edge(a, b) + edge(b, c) + edge(c, a)) / 2.
}

fn covered(shape: &Contour2d, point: Point) -> bool {
    shape.triangles().any(|[a, b, c]| {
        signed([a, b, point]) >= 0. && signed([b, c, point]) >= 0. && signed([c, a, point]) >= 0.
    })
}

// Каждое внешнее ребро встречается ровно один раз. Внутренние диагонали
// должны иметь ровно одну противоположно направленную пару.
fn verify_partition(shape: &Contour2d) {
    let mut edges = BTreeSet::new();
    let n = u32::try_from(shape.vertices().len()).unwrap();
    assert_eq!(shape.triangles().len(), shape.vertices().len() - 2);
    for (&[a, b, c], triangle) in shape.triangle_indices().iter().zip(shape.triangles()) {
        assert!(signed(triangle) > 0.);
        for pair in [(a, b), (b, c), (c, a)] {
            assert!(edges.insert(pair), "duplicate edge {pair:?}");
        }
    }
    for i in 0..n {
        assert!(edges.remove(&(i, (i + 1) % n)));
    }
    assert!(edges.iter().all(|&(i, j)| edges.contains(&(j, i))));
}

#[test]
fn the_inside_corner_stays_empty_in_both_windings_and_every_cyclic_order() {
    let mut points = WALL;
    let mut shapes = Vec::new();
    for _ in 0..WALL.len() {
        for _ in 0..2 {
            shapes.push(polygon(&points));
            points[1..].reverse();
        }
        points.rotate_left(1);
    }
    let contours = objects(shapes).physics_contours(LAYER, IDENTITY).unwrap();
    assert_eq!(contours.len(), 2 * WALL.len());
    for pair in contours.as_chunks::<2>().0 {
        assert_eq!(pair[0].vertices(), pair[1].vertices());
        assert_eq!(pair[0].triangle_indices(), pair[1].triangle_indices());
        for contour in pair {
            verify_partition(contour);
            assert!((contour.area() - 20.).abs() < f64::EPSILON);
            assert!(!covered(contour, [0., 1.]));
            for y in -4_i16..4 {
                for x in -5_i16..3 {
                    let sample = [f32::from(x) + 0.5, f32::from(y) + 0.5];
                    let inside = (-4..2).contains(&x) && (-3..3).contains(&y) && (x < -2 || y < -1);
                    assert_eq!(covered(contour, sample), inside, "sample {sample:?}");
                }
            }
        }
    }
}

#[test]
fn sixty_four_vertices_include_bit_63_and_keep_straight_boundary_points() {
    let mut points: Vec<_> = (0_i16..32)
        .map(|x| [f32::from(x), f32::from(x % 2) * 2.])
        .collect();
    points.extend((0_i16..32).rev().map(|x| [f32::from(x), 8.]));
    let mut samples = Vec::new();
    for _ in 0..64 {
        samples.push(polygon(&points));
        points.rotate_left(1);
    }
    let contours = objects(samples).physics_contours(LAYER, IDENTITY).unwrap();
    assert_eq!(contours.len(), 64);
    for shape in &contours {
        verify_partition(shape);
        assert_eq!(shape.vertices().len(), 64);
        assert_eq!(shape.triangles().len(), 62);
        assert!((shape.area() - 31. * 7.).abs() < f64::EPSILON);
        for x in 0_i16..31 {
            assert!(!covered(shape, [f32::from(x) + 0.5, 0.5]));
            assert!(covered(shape, [f32::from(x) + 0.5, 1.5]));
        }
    }
}

#[test]
fn flat_and_minimal_open_paths_keep_the_authored_direction() {
    let paths = objects(vec![
        line(&[[3., 1.], [1., 1.], [-1., 1.]]),
        line(&[[0., -3.], [0., 0.]]),
    ])
    .physics_contours(LAYER, IDENTITY)
    .unwrap();
    assert_eq!(
        paths[0].segments().collect::<Vec<_>>(),
        [[[3., 1.], [1., 1.]], [[1., 1.], [-1., 1.]]]
    );
    assert_eq!(
        paths[1].segments().collect::<Vec<_>>(),
        [[[0., -3.], [0., 0.]]]
    );
    assert!(paths.iter().all(|p| p.triangles().len() == 0));
}

#[test]
fn tiny_shapes_use_local_precision_instead_of_a_global_epsilon() {
    let tiny = [TILE[0] / 65536., TILE[1] / 65536.];
    let contours = cooked().physics_contours(LAYER, tiny).unwrap();
    verify_partition(&contours[0]);
    assert!((contours[0].area() * 65536. * 65536. - 20.).abs() < f64::EPSILON);
    let triangle = objects(vec![polygon(&[[-3., -2.], [0., 5.], [1., -2.]])])
        .physics_contours(LAYER, IDENTITY)
        .unwrap();
    verify_partition(&triangle[0]);
    assert_eq!(triangle[0].triangles().len(), 1);
}

#[test]
fn every_supported_polygon_size_preserves_all_edges_and_area_of_a_concave_strip() {
    // Две цепочки по возрастающему X с непересекающимися диапазонами Y.
    let mut samples = Vec::new();
    let mut areas = Vec::new();
    for n in 3_i16..=64 {
        let mut points = (0..(n + 1) / 2)
            .map(|x| [f32::from(x), f32::from((x * 7 + n * 3) % 13)])
            .collect::<Vec<_>>();
        points.extend(
            (0..n / 2)
                .rev()
                .map(|x| [f32::from(x), f32::from(24 + (x * 5 + n) % 11)]),
        );
        let mut area = 0.;
        for i in 0..points.len() {
            area += signed([[0.; 2], points[i], points[(i + 1) % points.len()]]);
        }
        areas.push(area.abs());
        points.rotate_left(2);
        if n % 2 == 0 {
            points.reverse();
        }
        samples.push(polygon(&points));
    }
    let shapes = objects(samples).physics_contours(LAYER, IDENTITY).unwrap();
    assert_eq!(shapes.len(), areas.len());
    for (shape, area) in shapes.iter().zip(areas) {
        verify_partition(shape);
        assert!((shape.area() - area).abs() < f64::EPSILON);
    }
}
