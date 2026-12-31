use super::{Query, Segment, cell_bounds, squared_limit};
use crate::{TileCollision2d, TileNavGrid2d};

#[test]
fn all_step_directions_match_full_sweeps_including_the_mask_size_boundary() {
    let size = [14, 13];
    let mask = TileCollision2d::new(size, vec![false; 182]).unwrap();
    let mut nav = TileNavGrid2d::from_collision(size, &mask).unwrap();
    let start = [6, 6];
    for wall in (0..13).flat_map(|y| (0..14).map(move |x| [x, y])) {
        nav.set_obstacle(17, wall).unwrap();
        for r in [
            0.0,
            0.49,
            0.5,
            0.6,
            0.71,
            1.0,
            1.42,
            1.5,
            2.45,
            2.5,
            3.2,
            3.5_f32.next_down(),
            3.5,
            4.5,
            5.51,
        ] {
            let mut left = 10_000;
            let mut query = Query::new(&nav, r, &mut left).unwrap();
            if !query.clear(start, start).unwrap() {
                continue;
            }
            let mut step = query.steps();
            for to in (5..=7).flat_map(|y| (5..=7).map(move |x| [x, y])) {
                if start != to {
                    let actual = step(start, to, nav.index(to).unwrap()).unwrap();
                    assert_eq!(
                        actual,
                        nav.is_segment_clear(start, to, r, &mut 182).unwrap(),
                        "{to:?} {r} {wall:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn cell_bounds_match_floors_at_quarter_cell_transitions() {
    for r in [0.25_f32, 0.5, 0.75, 1.5, 3.25, 3.5, 2048.75, 8_388_608.0] {
        for radius in [r.next_down(), r, r.next_up()] {
            let (pad, band) = cell_bounds(radius);
            let exact = f64::from(radius);
            assert!((0.0..1.0).contains(&(exact + 0.5 - f64::from(pad))));
            assert!((0.0..1.0).contains(&(2.0 * exact + 1.5 - f64::from(band))));
        }
    }
    let limit = 2_147_483_648_f32;
    assert_eq!(
        cell_bounds(limit.next_down()),
        (2_147_483_520, 4_294_967_041)
    );
    assert_eq!(cell_bounds(limit), (u32::MAX, u32::MAX));
    assert_eq!(cell_bounds(f32::MAX), (u32::MAX, u32::MAX));
}

#[test]
fn far_coordinates_keep_half_cell_precision_and_near_tangent_distances() {
    let n = 1 << 29;
    let end = [4 * n, 3 * n];
    // Ближайшая вершина смещена на 1/2 по нормали к прямой.
    let cell = [end[0] - 6, end[1] - 3];
    assert!(Segment::new([0, 0], end, 0.5).touches(cell));
    assert!(!Segment::new([0, 0], end, 0.5_f32.next_down()).touches(cell));
    let end = [u32::MAX - 1, 2];
    let cell = [u32::MAX - 2, 3];
    assert!(Segment::new([0, 2], end, 0.5).touches(cell));
    assert!(!Segment::new([0, 2], end, 0.5_f32.next_down()).touches(cell));
    assert_eq!(squared_limit(8_388_608.0, 9), 9 << 48);
    assert_eq!(squared_limit(f32::MIN_POSITIVE, 1 << 65), 0);
}
