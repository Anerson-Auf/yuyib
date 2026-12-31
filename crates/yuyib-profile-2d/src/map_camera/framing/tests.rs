use super::*;
use crate::WorldBounds2d;

fn navigation(min: [f32; 2], max: [f32; 2], fill: f32) -> MapCamera2d {
    MapCamera2d::new(WorldBounds2d::new(min, max).unwrap(), fill, 16.0).unwrap()
}

fn screen(map: MapCamera2d, view: RenderViewport, point: [f32; 2]) -> [f32; 2] {
    map.camera(view)
        .world_to_screen(point, [view.width(), view.height()])
        .unwrap()
}

fn inside(map: MapCamera2d, view: RenderViewport, point: [f32; 2], padding: [f32; 4]) {
    let [x, y] = screen(map, view, point).map(f64::from);
    let [left, top, right, bottom] = padding.map(f64::from);
    assert!((left..=f64::from(view.width()) - right).contains(&x), "{x}");
    assert!(
        (top..=f64::from(view.height()) - bottom).contains(&y),
        "{y}"
    );
}

#[test]
fn frames_the_actor_and_every_turn_in_a_physical_sub_view_without_drift() {
    let view = RenderViewport::new(107, 53, 480, 320).unwrap();
    let mut map = navigation([-120.0, -80.0], [120.0, 80.0], 0.5);
    let hero = [-27.5, 1.25];
    let turns = [[-17.5, -12.0], [21.5, 14.0], [22.5, -4.0], [14.0, 2.0]];
    let padding = [56.0, 20.0, 24.0, 28.0];
    let route = || std::iter::once(hero).chain(turns);

    assert!(map.focus_at(view, [100.0, 70.0], 12.0));
    assert!(map.frame_points(view, route(), padding).unwrap());
    assert!((map.zoom() - 8.0).abs() < f32::EPSILON);
    assert_eq!(map.world_at(view, [163.0, 211.0]), Some(hero));
    for point in route() {
        inside(map, view, point, padding);
    }

    let framed = map;
    for _ in 0..16 {
        assert!(map.frame_points(view, route().rev(), padding).unwrap());
        assert_eq!(map, framed);
    }
}

#[test]
fn single_point_uses_maximum_zoom_and_an_asymmetric_safe_area() {
    let mut map = navigation([0.0; 2], [200.0, 100.0], 1.0);
    let view = RenderViewport::new(13, 0, 400, 200).unwrap();
    let point = [75.0, 50.0];
    let padding = [240.0, 20.0, 16.0, 4.0];
    assert!(map.frame_points(view, [point], padding).unwrap());
    assert!((map.zoom() - 16.0).abs() < f32::EPSILON);
    assert_eq!(map.world_at(view, [325.0, 108.0]), Some(point));
    let single = map;
    assert!(map.frame_points(view, [point; 3], padding).unwrap());
    assert_eq!(map, single);
}

#[test]
fn zero_padding_keeps_both_endpoints_inside_the_pickable_view() {
    let mut map = navigation([0.0; 2], [200.0, 100.0], 1.0);
    let view = RenderViewport::new(13, 19, 400, 200).unwrap();
    let points = [[50.0, 25.0], [150.0, 75.0]];
    assert!(map.frame_points(view, points, [0.0; 4]).unwrap());
    assert!((map.zoom() - 2.0).abs() < 0.0001);
    for point in points {
        let [x, y] = screen(map, view, point).map(f64::from);
        assert!(view.local_position(x + 13.0, y + 19.0).is_some());
    }
}

#[test]
fn impossible_padding_at_min_zoom_or_a_hard_edge_is_reported() {
    let mut map = navigation([0.0; 2], [200.0, 100.0], 1.0);
    let overview = map;
    let view = RenderViewport::new(0, 0, 400, 200).unwrap();
    assert!(map.focus_at(view, [50.0; 2], 4.0));
    let route = [[1.0; 2], [199.0, 99.0]];
    assert!(!map.frame_points(view, route, [16.0; 4]).unwrap());
    assert_eq!(map, overview);
    for point in route {
        inside(map, view, point, [0.0; 4]);
    }

    let corner = [[0.0; 2]];
    assert!(!map.frame_points(view, corner, [12.0; 4]).unwrap());
    assert!((map.zoom() - 16.0).abs() < f32::EPSILON);
    assert_eq!(map.world_at(view, [0.0; 2]), Some(corner[0]));
    let clamped = map;
    assert!(map.frame_points(view, corner, [0.0; 4]).unwrap());
    assert_eq!(map, clamped);
}

#[test]
fn a_vertical_route_can_clear_the_left_margin_only_when_zoomed_in() {
    let view = RenderViewport::new(0, 0, 101, 809).unwrap();
    let mut map = navigation([-64.0; 2], [64.0; 2], 1.0);
    let points = [[-63.5, -50.0], [-63.5, 40.0]];
    let padding = [3.0, 44.0, 2.0, 45.0];
    assert!(screen(map, view, points[0])[0] < padding[0]);
    assert!(map.frame_points(view, points, padding).unwrap());
    assert!((map.camera(view).pixels_per_unit - 8.0).abs() < 0.0001);
    for point in points {
        inside(map, view, point, padding);
    }
}

#[test]
fn centred_map_gutters_can_satisfy_edge_padding_after_zooming_out() {
    let mut map = navigation([0.0; 2], [100.0; 2], 1.0);
    for (width, height, point, padding) in [
        (100, 1000, [50.0, 0.0], [5.0, 100.0, 5.0, 20.0]),
        (1000, 100, [99.0, 50.0], [5.0, 10.0, 108.0, 5.0]),
    ] {
        let view = RenderViewport::new(3, 5, width, height).unwrap();
        assert!(map.frame_points(view, [point], padding).unwrap());
        assert!((map.zoom() - 8.0).abs() < f32::EPSILON);
        inside(map, view, point, padding);
    }

    // The top edge first limits scale to 0.9. Only then does the left
    // edge require further zooming out, to 0.75 pixels per world unit.
    let mut map = navigation([0.0; 2], [100.0; 2], 0.5);
    let view = RenderViewport::new(0, 0, 100, 100).unwrap();
    let point = [10.0, 0.0];
    let padding = [20.0, 5.0, 0.0, 0.0];
    // The analytical limit rounds the projected X just below 20 pixels.
    // Its immediate f32 predecessor is the tightest usable zoom.
    assert!(map.focus_at(view, [50.0; 2], 1.5));
    assert!(screen(map, view, point)[0] < padding[0]);
    assert!(map.frame_points(view, [point], padding).unwrap());
    assert_eq!(map.zoom().to_bits(), 1.5_f32.next_down().to_bits());
    inside(map, view, point, padding);
}

#[test]
fn large_world_offsets_and_one_pixel_views_use_the_rendered_projection() {
    let origin = [-1.0e9_f32, 1.0e9];
    let mut map = navigation(origin, origin.map(|x| x + 8192.0), 1.0);
    let points = [origin.map(|x| x + 2048.0), origin.map(|x| x + 4096.0)];
    for (width, height, padding) in [
        (512, 512, [64.0; 4]),
        (1, 1501, [0.125; 4]),
        (1501, 1, [0.125; 4]),
    ] {
        let view = RenderViewport::new(0, 0, width, height).unwrap();
        assert!(map.frame_points(view, points, padding).unwrap());
        for point in points {
            inside(map, view, point, padding);
        }
        let framed = map;
        assert!(map.frame_points(view, points, padding).unwrap());
        assert_eq!(map, framed);
    }
}

#[test]
fn invalid_input_including_a_late_bad_point_never_changes_the_camera() {
    let view = RenderViewport::new(0, 0, 300, 200).unwrap();
    let mut map = navigation([0.0; 2], [100.0; 2], 1.0);
    let valid = [22.0, 30.0];
    assert!(map.focus_at(view, valid, 4.0));
    let before = map;
    assert!(map.frame_points(view, [], [0.0; 4]).is_err());
    assert_eq!(map, before);
    for invalid in [
        [100.0, 20.0],
        [0.0, 100.0],
        [-1.0, 0.0],
        [f32::NAN, 1.0],
        [1.0, f32::INFINITY],
        [f32::NEG_INFINITY, 1.0],
    ] {
        assert!(map.frame_points(view, [valid, invalid], [0.0; 4]).is_err());
        assert_eq!(map, before);
    }
    for padding in [
        [0.0, -0.5, 0.0, 0.0],
        [0.0, 0.0, f32::NAN, 0.0],
        [f32::INFINITY, 0.0, 0.0, 0.0],
        [175.0, 0.0, 125.0, 0.0],
        [0.0, 199.5, 0.0, 1.0],
    ] {
        assert!(map.frame_points(view, [valid], padding).is_err());
        assert_eq!(map, before);
    }
}
