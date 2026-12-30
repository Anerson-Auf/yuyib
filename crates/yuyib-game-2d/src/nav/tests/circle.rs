use super::{EMPTY, WALL, level, paint, selected};
use crate::{
    TileCollision2d, TileNavGrid2d, TileNavLimits2d,
    TileNavOutcome2d::{BudgetExhausted, Found, Unreachable},
    TileNavUpdateError2d::{CheckLimit, InvalidRadius, OutOfBounds},
};

fn grid(size: [u32; 2], walls: &[[u32; 2]]) -> TileNavGrid2d {
    let mut mask = vec![false; size[0] as usize * size[1] as usize];
    for &[x, y] in walls {
        mask[(y * size[0] + x) as usize] = true;
    }
    TileNavGrid2d::from_collision(size, &TileCollision2d::new(size, mask).unwrap()).unwrap()
}

#[test]
fn rejects_bad_inputs_before_charging_and_handles_a_stationary_circle() {
    let nav = grid([3, 3], &[[2, 1]]);
    let mut left = 20;
    let a = [1, 1];
    for radius in [
        -1.0,
        -f32::MIN_POSITIVE,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        assert_eq!(
            nav.is_segment_clear(a, a, radius, &mut left),
            Err(InvalidRadius)
        );
        assert_eq!(
            nav.find_path_for_circle(a, a, radius, 0, &mut left),
            Err(InvalidRadius)
        );
    }
    for bad in [[3, 0], [1, 3], [u32::MAX; 2]] {
        assert_eq!(
            nav.is_segment_clear(a, bad, 0.0, &mut left),
            Err(OutOfBounds)
        );
        assert_eq!(
            nav.find_path_for_circle(bad, a, 0.0, 0, &mut left),
            Err(OutOfBounds)
        );
    }
    let empty = grid([0, 3], &[]);
    assert_eq!(
        empty.is_segment_clear(a, a, 0.0, &mut left),
        Err(OutOfBounds)
    );
    assert_eq!(left, 20);
    for radius in [-0.0, f32::from_bits(1), 0.5_f32.next_down()] {
        let path = nav
            .find_path_for_circle(a, a, radius, 0, &mut left)
            .unwrap();
        assert_eq!(path.outcome, Found(vec![a]));
        assert_eq!(path.stats.processed, 0);
    }
    assert_eq!(left, 17);
    for (point, radius) in [(a, 0.5), ([0, 0], 0.5), ([2, 1], 0.0), (a, f32::MAX)] {
        assert_eq!(
            nav.find_path_for_circle(point, point, radius, 100, &mut left)
                .unwrap()
                .outcome,
            Unreachable
        );
    }
}

#[test]
fn checks_endpoints_closed_corners_and_exact_oblique_tangency_in_both_directions() {
    let nav = grid([2, 2], &[[1, 0], [0, 1]]);
    for radius in [0.0, 0.25] {
        assert!(
            !nav.is_segment_clear([0, 0], [1, 1], radius, &mut 16)
                .unwrap()
        );
        assert_eq!(
            nav.find_path_for_circle([0, 0], [1, 1], radius, 10, &mut 64)
                .unwrap()
                .outcome,
            Unreachable
        );
    }
    let nav = grid([9, 8], &[[4, 5]]);
    for (a, b) in [([2, 2], [6, 5]), ([6, 5], [2, 2])] {
        // Расстояние до ближайшей вершины на отрезке с уклоном 3/4 равно 1/2.
        assert!(
            nav.is_segment_clear(a, b, 0.5_f32.next_down(), &mut 64)
                .unwrap()
        );
        assert!(!nav.is_segment_clear(a, b, 0.5, &mut 64).unwrap());
        assert!(
            !nav.is_segment_clear(a, b, 0.5_f32.next_up(), &mut 64)
                .unwrap()
        );
        assert!(!nav.is_segment_clear(a, [4, 5], 0.0, &mut 64).unwrap());
        assert!(!nav.is_segment_clear([4, 5], b, 0.0, &mut 64).unwrap());
    }
    let nav = grid([8, 8], &[[4, 2], [2, 4]]);
    let radius = std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        nav.is_segment_clear([1, 1], [6, 6], radius, &mut 64)
            .unwrap()
    );
    assert!(
        !nav.is_segment_clear([1, 1], [6, 6], radius.next_up(), &mut 64)
            .unwrap()
    );
    assert!(
        !nav.is_segment_clear([2, 2], [3, 2], radius, &mut 64)
            .unwrap()
    );
    assert_eq!(
        nav.find_path_for_circle([1, 1], [6, 6], radius, 0, &mut 128)
            .unwrap()
            .outcome,
        Found(vec![[1, 1], [6, 6]])
    );
}

fn two_passages() -> crate::TileLevels2d {
    let mut levels = selected([13, 11]);
    let mut edit = levels.edit().unwrap();
    for y in 0..11 {
        if !matches!(y, 3 | 6..=8) {
            edit.paint([6, y], WALL).unwrap();
        }
    }
    edit.commit().unwrap();
    levels
}

#[test]
fn reroutes_through_wide_gap_before_smoothing_and_tracks_live_edits() {
    let mut levels = two_passages();
    levels.insert(level("b", [13, 11])).unwrap();
    let mut nav = TileNavGrid2d::from_active(&levels, TileNavLimits2d::default()).unwrap();
    let a = [2, 3];
    let b = [10, 3];
    let route = |nav: &TileNavGrid2d, radius| {
        nav.find_path_for_circle(a, b, radius, 500, &mut 30_000)
            .unwrap()
            .outcome
    };
    let point_path = nav.find_path(a, b).unwrap();
    assert_eq!(point_path.len(), 9);
    assert_eq!(route(&nav, 0.0), Found(vec![a, b]));
    assert_eq!(route(&nav, 0.5_f32.next_down()), Found(vec![a, b]));
    let wide = route(&nav, 1.0);
    let Found(ref path) = wide else {
        panic!("wide passage blocked")
    };
    assert!(path.len() >= 3 && path.len() < point_path.len());
    assert!(path.iter().any(|p| p[1] >= 7));
    assert!(
        path.windows(2)
            .all(|p| nav.is_segment_clear(p[0], p[1], 1.0, &mut 256).unwrap())
    );
    assert_eq!(route(&nav, 1.5), Unreachable);
    for id in [21, 22] {
        nav.set_obstacle(id, [6, 7]).unwrap();
    }
    nav.remove_obstacle(21);
    assert_eq!(route(&nav, 1.0), Unreachable);
    nav.set_obstacle(22, [6, 3]).unwrap();
    assert_eq!(route(&nav, 1.0), wide);
    nav.remove_obstacle(22);
    nav.apply_changes(&paint(&mut levels, [6, 7], WALL))
        .unwrap();
    assert_eq!(route(&nav, 1.0), Unreachable);
    nav.apply_changes(&levels.undo().unwrap().unwrap()).unwrap();
    assert_eq!(route(&nav, 1.0), wide);
    levels.redo().unwrap();
    nav.sync_active(&levels).unwrap();
    assert_eq!(route(&nav, 1.0), Unreachable);
    levels.activate("b").unwrap();
    nav.sync_active(&levels).unwrap();
    assert_eq!(route(&nav, 1.0), Found(vec![a, b]));
    levels.activate("a").unwrap();
    nav.sync_active(&levels).unwrap();
    assert_eq!(route(&nav, 1.0), Unreachable);
    nav.apply_changes(&paint(&mut levels, [6, 7], EMPTY))
        .unwrap();
    assert_eq!(route(&nav, 1.0), wide);
    assert_eq!(nav.find_path(a, b).unwrap(), point_path);
}

#[cfg(feature = "rapier2d")]
#[test]
fn shortcuts_on_offset_tiles_match_rapier_before_and_after_closing_the_door() {
    use crate::TileRapier2d;
    use yuyib_physics::{
        CastShape2d, DynamicsWorldConfig2d, RapierDynamicsWorld2d, Ray2d, ShapeCastOptions2d, Vec2,
    };

    let mut levels = two_passages();
    let mut nav = TileNavGrid2d::from_active(&levels, TileNavLimits2d::default()).unwrap();
    let mut world = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz()).unwrap();
    let mut walls = TileRapier2d::default();
    walls.sync_active(&mut world, &levels).unwrap();
    let (a, b) = ([2, 3], [10, 3]);
    let Found(path) = nav
        .find_path_for_circle(a, b, 1.0, 500, &mut 10_000)
        .unwrap()
        .outcome
    else {
        panic!("no detour")
    };
    let level = levels.active().unwrap();
    let side = level.map.tile_size[0];
    let [x0, y0] = level.local_to_world([side * 0.5; 2]).unwrap();
    let blocked = |world: &RapierDynamicsWorld2d, from, to| {
        let center = |cell: [u32; 2]| {
            let [x, y] = cell.map(|n| f32::from(u16::try_from(n).unwrap()));
            Vec2::new(side * x + x0, side * y + y0)
        };
        let (p, q) = (center(from), center(to));
        let delta = Vec2::new(q.x - p.x, q.y - p.y);
        world
            .cast_shape(
                Ray2d::new(p, delta).unwrap(),
                CastShape2d::Circle { radius: side },
                delta.length_squared().sqrt(),
                ShapeCastOptions2d::default(),
            )
            .unwrap()
            .hit
            .is_some()
    };
    assert!(blocked(&world, a, b));
    for closed in [false, true, false] {
        if closed {
            paint(&mut levels, [6, 7], WALL);
        } else if !nav.is_walkable([6, 7]) {
            levels.undo().unwrap().unwrap();
        }
        nav.sync_active(&levels).unwrap();
        walls.sync_active(&mut world, &levels).unwrap();
        let mut hit = false;
        for pair in path.windows(2) {
            let contact = blocked(&world, pair[0], pair[1]);
            assert_eq!(
                contact,
                !nav.is_segment_clear(pair[0], pair[1], 1.0, &mut 256)
                    .unwrap()
            );
            hit |= contact;
        }
        assert_eq!(hit, closed);
    }
}

#[test]
fn farther_visible_turn_removes_a_redundant_waypoint() {
    // Из [0, 0] диагональ до [1, 3] цепляет угол, а до [1, 6] проходит.
    let nav = grid([2, 7], &[[1, 1]]);
    let path = nav
        .find_path_for_circle([1, 0], [1, 6], 0.13, 30, &mut 256)
        .unwrap();
    assert_eq!(path.outcome, Found(vec![[1, 0], [0, 0], [1, 6]]));
}

#[test]
fn narrow_corridors_and_radii_larger_than_a_step_mask() {
    for width in [3, 16_384] {
        let walls = (0..width)
            .flat_map(|x| [[x, 0], [x, 2]])
            .collect::<Vec<_>>();
        let nav = grid([width, 3], &walls);
        let (a, b) = ([1, 1], [width - 1, 1]);
        let mut left = width as usize + 1;
        assert_eq!(
            nav.find_path_for_circle(a, b, 0.49, 0, &mut left)
                .unwrap()
                .outcome,
            Found(vec![a, b])
        );
        assert_eq!(left, 0);
        assert_eq!(
            nav.find_path_for_circle(a, b, 0.5, 0, &mut 16)
                .unwrap()
                .outcome,
            Unreachable
        );
    }

    let walls = (0..31)
        .filter(|y| !matches!(y, 7 | 17..=25))
        .map(|y| [20, y])
        .collect::<Vec<_>>();
    let mut nav = grid([41, 31], &walls);
    let route = |nav: &TileNavGrid2d| {
        nav.find_path_for_circle([6, 7], [34, 7], 4.0, 10_000, &mut 2_000_000)
            .unwrap()
            .outcome
    };
    let Found(path) = route(&nav) else {
        panic!("no wide passage")
    };
    assert!(path.iter().any(|p| p[1] >= 21));
    for pair in path.windows(2) {
        assert!(
            nav.is_segment_clear(pair[0], pair[1], 4.0, &mut 2000)
                .unwrap()
        );
    }
    nav.set_obstacle(97, [20, 21]).unwrap();
    assert_eq!(route(&nav), Unreachable);
}

#[test]
fn stops_at_exact_node_and_cell_budgets_including_shortcuts() {
    let nav = grid([17, 7], &[[8, 3]]);
    let (a, b) = ([1, 3], [15, 3]);
    let mut checks = 10_000;
    let result = nav
        .find_path_for_circle(a, b, 0.25, 100, &mut checks)
        .unwrap();
    assert!(matches!(result.outcome, Found(ref p) if p.len() >= 3));
    let used = 10_000 - checks;
    let nodes = result.stats.processed;
    assert!(nodes > 0);
    assert_eq!(
        nav.find_path_for_circle(a, b, 0.25, nodes - 1, &mut 10_000)
            .unwrap()
            .outcome,
        BudgetExhausted
    );
    let mut one_short = used - 1;
    assert_eq!(
        nav.find_path_for_circle(a, b, 0.25, nodes, &mut one_short),
        Err(CheckLimit { maximum: used - 1 })
    );
    assert_eq!(one_short, 0);
    let mut exact = used;
    assert_eq!(
        nav.find_path_for_circle(a, b, 0.25, nodes, &mut exact)
            .unwrap(),
        result
    );
    assert_eq!(exact, 0);
    assert_eq!(
        nav.is_segment_clear(a, a, 0.0, &mut 0),
        Err(CheckLimit { maximum: 0 })
    );
    let mut left = 17;
    assert!(
        nav.is_segment_clear([0, 0], [16, 0], 0.0, &mut left)
            .unwrap()
    );
    assert_eq!(left, 0);
    assert_eq!(
        nav.is_segment_clear([0, 0], [16, 0], 0.0, &mut 16),
        Err(CheckLimit { maximum: 16 })
    );
}
