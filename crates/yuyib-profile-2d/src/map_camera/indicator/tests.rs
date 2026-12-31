use super::*;
use crate::WorldBounds2d;

fn setup() -> (MapCamera2d, RenderViewport) {
    let view = RenderViewport::new(31, 13, 400, 200).unwrap();
    let bounds = WorldBounds2d::new([-200.0, -100.0], [200.0, 100.0]).unwrap();
    let mut map = MapCamera2d::new(bounds, 1.0, 16.0).unwrap();
    assert!(map.focus_at(view, [0.0; 2], 4.0));
    (map, view)
}

fn close(actual: [f64; 2], expected: [f64; 2]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 1.0e-9, "{actual:?} vs {expected:?}");
    }
}

fn local(view: RenderViewport, arrow: MapEdgeIndicator2d) -> [f64; 2] {
    let [x, y] = arrow.position;
    let [dx, dy] = arrow.direction;
    assert!((dx.hypot(dy) - 1.0).abs() < 1.0e-12);
    view.local_position(x, y).unwrap()
}

#[test]
fn visibility_uses_the_full_half_open_view_even_inside_padding() {
    let (map, view) = setup();
    let before = map;
    let padding = [12.0; 4];
    for point in [[-50.0, -25.0], [49.75, 24.75], [0.0; 2]] {
        assert!(map.edge_indicator(view, point, padding).unwrap().is_none());
    }
    for (target, position, direction) in [
        ([-50.25, 0.0], [12.0, 100.0], [-1.0, 0.0]),
        ([50.0, 0.0], [388.0, 100.0], [1.0, 0.0]),
        ([0.0, -25.25], [200.0, 12.0], [0.0, -1.0]),
        ([0.0, 25.0], [200.0, 188.0], [0.0, 1.0]),
    ] {
        let arrow = map.edge_indicator(view, target, padding).unwrap().unwrap();
        close(local(view, arrow), position);
        close(arrow.direction, direction);
    }
    assert_eq!(map, before);
}

#[test]
fn asymmetric_hud_moves_the_ray_origin_and_preserves_its_slope() {
    let (map, view) = setup();
    let padding = [260.0, 30.0, 20.0, 10.0];
    // The safe centre is (320, 110), beyond the viewport midpoint.
    // Halfway to the target (440, 200) the ray reaches the right inset.
    let arrow = map
        .edge_indicator(view, [60.0, 25.0], padding)
        .unwrap()
        .unwrap();
    close(arrow.position, [411.0, 168.0]);
    close(local(view, arrow), [380.0, 155.0]);
    close(arrow.direction, [0.8, 0.6]);
    assert!(
        map.edge_indicator(view, [-5.0, 2.5], padding)
            .unwrap()
            .is_none()
    );
}

#[test]
fn corner_rays_preserve_both_signs_and_the_screen_aspect() {
    let (map, view) = setup();
    for x in [-1.0_f32, 1.0] {
        for y in [-1.0_f32, 1.0] {
            let arrow = map
                .edge_indicator(view, [100.0 * x, 50.0 * y], [20.0, 10.0, 20.0, 10.0])
                .unwrap()
                .unwrap();
            let (x, y) = (f64::from(x), f64::from(y));
            close(local(view, arrow), [200.0 + 180.0 * x, 100.0 + 90.0 * y]);
            close(
                arrow.direction,
                [(2.0 * x) / 5.0_f64.sqrt(), y / 5.0_f64.sqrt()],
            );
        }
    }
}

#[test]
fn zero_padding_keeps_a_far_corner_pickable_at_a_large_absolute_origin() {
    let (map, _) = setup();
    let view = RenderViewport::new(u32::MAX - 400, u32::MAX - 200, 400, 200).unwrap();
    let arrow = map
        .edge_indicator(view, [50.0, 25.0], [0.0; 4])
        .unwrap()
        .unwrap();
    let [x, y] = local(view, arrow);
    assert!((399.999_999..400.0).contains(&x));
    assert!((199.999_999..200.0).contains(&y));
}

#[test]
fn zoom_and_pan_recompute_the_indicator_from_the_resolved_camera() {
    let (mut map, view) = setup();
    let target = [100.0, 0.0];
    let padding = [10.0; 4];
    map.reset();
    assert!(map.edge_indicator(view, target, padding).unwrap().is_none());
    assert!(map.zoom_at(view, [231.0, 113.0], 4.0));
    let arrow = map.edge_indicator(view, target, padding).unwrap().unwrap();
    close(local(view, arrow), [390.0, 100.0]);
    assert!(map.pan_by(view, [-400.0, 0.0]));
    assert!(map.edge_indicator(view, target, padding).unwrap().is_none());
}

#[test]
fn one_pixel_views_support_fractional_insets() {
    let bounds = WorldBounds2d::new([-128.0; 2], [128.0; 2]).unwrap();
    let mut map = MapCamera2d::new(bounds, 1.0, 16.0).unwrap();
    for (w, h, target, expected) in [
        (1, 1000, [16.0, 0.0], [0.75, 500.0]),
        (1000, 1, [0.0, -16.0], [500.0, 0.25]),
    ] {
        let view = RenderViewport::new(1, 2, w, h).unwrap();
        map.focus_at(view, [0.0; 2], 16.0);
        let arrow = map
            .edge_indicator(view, target, [0.25; 4])
            .unwrap()
            .unwrap();
        close(local(view, arrow), expected);
    }
}

#[test]
fn large_world_projection_normalizes_without_squaring_in_f32() {
    let bounds = WorldBounds2d::new([-1.0e20; 2], [1.0e20; 2]).unwrap();
    let mut map = MapCamera2d::new(bounds, 1.0, 1.0e20).unwrap();
    let view = RenderViewport::new(0, 0, 400, 200).unwrap();
    assert!(map.focus_at(view, [0.0; 2], 1.0e20));
    let arrow = map
        .edge_indicator(view, [6.0e19, 8.0e19], [20.0; 4])
        .unwrap()
        .unwrap();
    let [x, y] = local(view, arrow);
    assert!((x - 260.0).abs() < 0.0001 && (y - 180.0).abs() < 0.0001);
    assert!((arrow.direction[0] - 0.6).abs() < 1.0e-6);
    assert!((arrow.direction[1] - 0.8).abs() < 1.0e-6);
}

#[test]
fn rejects_invalid_targets_and_checks_insets_even_for_visible_targets() {
    let (map, view) = setup();
    for target in [
        [f32::NAN, 1.0],
        [1.0, f32::INFINITY],
        [-201.0, 1.0],
        [200.0, 0.0],
        [0.0, 100.0],
    ] {
        assert!(map.edge_indicator(view, target, [0.0; 4]).is_err());
    }
    for padding in [
        [-1.0, 0.0, 0.0, 0.0],
        [0.0, f32::NAN, 0.0, 0.0],
        [0.0, 0.0, f32::INFINITY, 0.0],
        [270.0, 0.0, 130.0, 0.0],
        [0.0, 120.0, 0.0, 81.0],
    ] {
        assert!(map.edge_indicator(view, [0.0; 2], padding).is_err());
    }
}
