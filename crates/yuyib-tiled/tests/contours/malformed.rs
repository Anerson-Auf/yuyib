use super::{
    ContourError as Error, ContourLimits as Limits, ContourProblem as Problem, IDENTITY, LAYER,
    Layer, Object, Shape, TILE, assemble, cooked, line, objects, polygon, rect,
};
use yuyib_tiled::{
    MAX_TILED_LAYER_OBJECTS,
    contours::{MAX_PARTS, MAX_VERTICES},
};

fn reject(last: Object, problem: Problem) {
    let map = objects(vec![rect(), last]);
    let original = map.clone();
    let failure = map.physics_contours(LAYER, IDENTITY).unwrap_err();
    assert_eq!(
        failure,
        Error::Object {
            layer: 0,
            object: 1,
            problem
        }
    );
    assert!(failure.to_string().contains("object layer 0, object 1"));
    assert_eq!(map, original);
}

#[test]
fn rejects_empty_edges_backtracking_touching_and_crossing_before_triangulation() {
    reject(line(&[[0., -0.], [0., 0.]]), Problem::ZeroEdge(0));
    reject(
        polygon(&[[1., 2.], [5., 0.], [4., 7.], [1., 2.]]),
        Problem::ZeroEdge(3),
    );
    reject(
        polygon(&[[1., 2.], [5., 0.], [5., 0.], [1., 7.]]),
        Problem::ZeroEdge(1),
    );
    reject(polygon(&[[1., 1.], [2., 2.], [3., 3.]]), Problem::ZeroArea);
    reject(line(&[[0., 0.], [3., 0.], [1., 0.]]), Problem::Backtrack(1));
    reject(
        polygon(&[[0., 0.], [4., 0.], [2., 0.], [0., 2.]]),
        Problem::Backtrack(1),
    );
    let crossing = [[0., 0.], [4., 4.], [0., 4.], [4., 0.]];
    reject(polygon(&crossing), Problem::Intersection([0, 2]));
    reject(line(&crossing), Problem::Intersection([0, 2]));
    let touch = [[0., 0.], [8., 0.], [8., 8.], [4., 0.], [0., 8.]];
    reject(polygon(&touch), Problem::Intersection([0, 2]));
    reject(
        line(&[[0., 0.], [2., 0.], [1., 1.], [0., 0.]]),
        Problem::Intersection([0, 2]),
    );
}

#[test]
fn public_assembly_cannot_bypass_shape_and_coordinate_limits() {
    for (count, min) in [(0, 2), (1, 2), (2, 3), (65, 2), (65, 3)] {
        let path = vec![[1., 0.]; count];
        reject(
            if min == 2 {
                line(&path)
            } else {
                polygon(&path)
            },
            Problem::VertexCount {
                actual: count,
                min,
                max: 64,
            },
        );
    }
    reject(
        rect().with_shape(Shape::Ellipse),
        Problem::Unsupported("ellipse"),
    );
    reject(
        rect().with_shape(Shape::Point),
        Problem::Unsupported("point"),
    );
    for width in [0., -1., f32::INFINITY] {
        reject(
            Object::new("", "", [0.; 2], [width, 1.], vec![]),
            Problem::RectangleSize(0),
        );
    }
    reject(
        line(&[[0., 1.], [f32::INFINITY, 0.]]),
        Problem::Coordinate { vertex: 1, axis: 0 },
    );
    let bad = objects(vec![line(&[[0., 1.], [f32::NAN, 1.]])]);
    assert!(matches!(
        bad.physics_contours(LAYER, IDENTITY),
        Err(Error::Object {
            problem: Problem::Coordinate { vertex: 1, axis: 0 },
            ..
        })
    ));
    reject(
        Object::new("", "", [16_777_216., 0.], [1.; 2], vec![]),
        Problem::CollapsedEdge(0),
    );
    reject(
        Object::new("", "", [0., 2_097_152.], [0.; 2], vec![]).with_shape(Shape::Polyline {
            points_px: vec![[0., 0.], [1., 1.], [2., 2.1]],
        }),
        Problem::LostTurn(1),
    );
}

#[test]
fn selects_one_object_layer_and_rejects_bad_names_and_scales() {
    let map = cooked();
    for name in ["", " ", "name\n", &"x".repeat(257), &"я".repeat(129)] {
        assert_eq!(
            map.physics_contours(name, TILE).unwrap_err(),
            Error::InvalidName
        );
    }
    assert_eq!(
        map.physics_contours("ground", TILE).unwrap_err(),
        Error::MissingLayer("ground".into())
    );
    let duplicate = assemble(vec![
        Layer::new(LAYER, vec![rect()]),
        Layer::new("other", vec![]),
        Layer::new("BARRIERS", vec![]),
    ]);
    assert_eq!(
        duplicate.physics_contours(LAYER, TILE).unwrap_err(),
        Error::DuplicateLayer([0, 2])
    );
    for scale in [0., -2., f32::NAN, f32::INFINITY] {
        assert_eq!(
            map.physics_contours(LAYER, [1., scale]).unwrap_err(),
            Error::InvalidScale(1)
        );
    }
    assert!(matches!(
        map.physics_contours(LAYER, [f32::MAX; 2]),
        Err(Error::Object {
            problem: Problem::Coordinate { .. },
            ..
        })
    ));
    assert!(matches!(
        map.physics_contours(LAYER, [f32::from_bits(1); 2]),
        Err(Error::Object {
            problem: Problem::Coordinate { .. },
            ..
        })
    ));
}

#[test]
fn counts_vertices_and_physical_parts_before_allocating_the_output() {
    let map = cooked();
    let exact = Limits {
        max_objects: 3,
        max_vertices: 13,
        max_parts: 8,
    };
    let expected = map.physics_contours(LAYER, TILE).unwrap();
    assert_eq!(
        map.physics_contours_with_limits(LAYER, TILE, exact)
            .unwrap(),
        expected
    );
    for (limit, resource, actual) in [
        (
            Limits {
                max_objects: 2,
                ..exact
            },
            "objects",
            3,
        ),
        (
            Limits {
                max_vertices: 12,
                ..exact
            },
            "vertices",
            13,
        ),
        (
            Limits {
                max_parts: 7,
                ..exact
            },
            "parts",
            8,
        ),
    ] {
        assert_eq!(
            map.physics_contours_with_limits(LAYER, TILE, limit)
                .unwrap_err(),
            Error::Limit {
                resource,
                actual,
                limit: actual - 1
            },
        );
    }
    assert_eq!(map.physics_contours(LAYER, TILE).unwrap(), expected);
}

#[test]
fn even_unlimited_caller_budgets_cannot_raise_the_caps() {
    let unlimited = Limits {
        max_objects: usize::MAX,
        max_vertices: usize::MAX,
        max_parts: usize::MAX,
    };
    let extract = |items| objects(items).physics_contours_with_limits(LAYER, IDENTITY, unlimited);
    let at_limit = extract(vec![rect(); MAX_TILED_LAYER_OBJECTS]).unwrap();
    assert_eq!(at_limit.len(), MAX_TILED_LAYER_OBJECTS);
    assert_eq!(
        at_limit
            .iter()
            .map(|shape| shape.vertices().len())
            .sum::<usize>(),
        MAX_VERTICES
    );
    assert_eq!(
        at_limit
            .iter()
            .map(|shape| shape.triangles().len())
            .sum::<usize>(),
        MAX_PARTS
    );
    assert!(matches!(
        extract(vec![rect(); MAX_TILED_LAYER_OBJECTS + 1]),
        Err(Error::Limit {
            resource: "objects",
            limit: MAX_TILED_LAYER_OBJECTS,
            ..
        })
    ));
    assert!(matches!(
        extract(vec![line(&[[0.; 2]; 64]); MAX_VERTICES / 64 + 1]),
        Err(Error::Limit {
            resource: "vertices",
            limit: MAX_VERTICES,
            ..
        })
    ));
    assert!(matches!(
        extract(vec![line(&[[0.; 2]; 4]); MAX_PARTS / 3 + 1]),
        Err(Error::Limit {
            resource: "parts",
            limit: MAX_PARTS,
            ..
        })
    ));
    let too_many = assemble(vec![Layer::new("empty", vec![]); 1025]);
    assert!(matches!(
        too_many.physics_contours(LAYER, TILE),
        Err(Error::Limit {
            resource: "object layers",
            actual: 1025,
            limit: 1024
        })
    ));
}

#[test]
fn rejects_distinct_endpoints_when_the_world_squared_length_is_not_representable() {
    for length in [1.0e-25, 1.0e20] {
        reject(line(&[[0., 0.], [length, 0.]]), Problem::EdgeRange(0));
    }
    reject(
        Object::new("", "", [0.; 2], [1.5e19; 2], vec![]),
        Problem::TriangleRange(0),
    );
    reject(
        polygon(&[[0., 0.], [1.0e-10, 0.], [2.0e-10, 1.0e-39]]),
        Problem::TriangleRange(0),
    );
}
