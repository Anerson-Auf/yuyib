use super::*;
use crate::TileCollision2d;
use TileVisibility2d::{Explored, Unknown, Visible};
use std::collections::BTreeMap;

fn eye(cell: [u32; 2], radius: u16) -> TileVision2d {
    TileVision2d { cell, radius }
}

fn fog(grid: [u32; 2]) -> TileFog2d {
    TileFog2d::new(grid, TileFogLimits2d::default()).unwrap()
}

fn nav(grid: [u32; 2]) -> TileNavGrid2d {
    let c = TileCollision2d::new(grid, vec![false; (grid[0] * grid[1]) as usize]).unwrap();
    TileNavGrid2d::from_collision(grid, &c).unwrap()
}

// Independent reference. Walk every grid boundary crossing of the segment
// between centres. At an exact corner the ray touches both side cells.
fn clear(start: [u32; 2], goal: [u32; 2], wall: impl Fn([u32; 2]) -> bool) -> bool {
    let [dx, dy] = [goal[0].abs_diff(start[0]), goal[1].abs_diff(start[1])];
    let pos = |x, y| {
        std::array::from_fn(|i| {
            let step = [x, y][i];
            if goal[i] >= start[i] {
                start[i] + step
            } else {
                start[i] - step
            }
        })
    };
    let (mut x, mut y) = (0, 0);
    while [x, y] != [dx, dy] {
        let tx = (2 * x + 1) * dy;
        let ty = (2 * y + 1) * dx;
        if tx == ty && (wall(pos(x + 1, y)) || wall(pos(x, y + 1))) {
            return false;
        }
        x += u32::from(tx <= ty);
        y += u32::from(ty <= tx);
        if [x, y] != [dx, dy] && wall(pos(x, y)) {
            return false;
        }
    }
    true
}

fn compare(fog: &mut TileFog2d, source: TileVision2d, wall: impl Fn([u32; 2]) -> bool) {
    let stats = fog.update_with(&[source], &wall).unwrap();
    let mut visible = 0;
    for y in 0..fog.grid()[1] {
        for x in 0..fog.grid()[0] {
            let cell = [x, y];
            let dsq = x.abs_diff(source.cell[0]).pow(2) + y.abs_diff(source.cell[1]).pow(2);
            let expected =
                dsq <= u32::from(source.radius).pow(2) && clear(source.cell, cell, &wall);
            assert_eq!(
                fog.visibility(cell) == Some(Visible),
                expected,
                "{source:?} -> {cell:?}"
            );
            visible += usize::from(expected);
        }
    }
    assert_eq!(stats.visible, visible);
}

#[test]
fn every_three_by_three_mask_matches_closed_square_rays() {
    let mut f = fog([3, 3]);
    for mask in 0..512_u32 {
        for origin in 0..9 {
            compare(&mut f, eye([origin % 3, origin / 3], 3), |[x, y]| {
                mask & (1 << (x + 3 * y)) != 0
            });
        }
    }
}

#[test]
fn long_paths_match_rays_across_quadrants_and_partial_shadows() {
    let mut f = fog([23, 17]);
    for seed in 0..48 {
        let eye = eye([seed * 7 % 23, seed * 11 % 17], 6 + (seed % 21) as u16);
        compare(&mut f, eye, |[x, y]| {
            (x * 97 + y * 13 + seed * 3 + x * y * 17) % 29 < seed % 8
        });
    }
}

#[test]
fn union_tracks_only_changed_cells_across_words_and_clears_sight() {
    let mut f = fog([130, 3]);
    let first = eye([63, 1], 1);
    let second = eye([65, 1], 1);
    let a = f.update_with(&[first, second, first], |_| false).unwrap();
    assert_eq!(
        (a.visible, a.explored, a.discovered, a.changed),
        (9, 9, 9, 9)
    );
    let before: BTreeMap<_, _> = f.changes().collect();
    assert_eq!(before.len(), 9);
    assert!(before.values().all(|v| *v == Visible));
    let b = f.update_with(&[second, first], |_| false).unwrap();
    assert_eq!((b.changed, b.discovered), (0, 0));
    assert_eq!(f.changes().count(), 0);
    let c = f.update_with(&[second], |_| false).unwrap();
    assert_eq!(
        (c.visible, c.explored, c.discovered, c.changed),
        (5, 9, 0, 4)
    );
    assert!(f.changes().all(|([x, _], s)| x < 64 && s == Explored));
    assert_eq!(f.visibility([64, 1]), Some(Visible));
    let d = f.update_with(&[], |_| panic!("no observers")).unwrap();
    assert_eq!((d.visible, d.visits, d.explored, d.changed), (0, 0, 9, 5));
    assert_eq!(f.visibility([64, 1]), Some(Explored));
    assert_eq!(f.visibility([0, 2]), Some(Unknown));
    assert_eq!(f.visibility([130, 0]), None);
    let e = f
        .update_with(&[eye([129, 2], 0)], |_| panic!("only the origin"))
        .unwrap();
    assert_eq!(
        (e.visible, e.changed, e.discovered, e.explored),
        (1, 1, 1, 10)
    );
    assert_eq!(f.changes().collect::<Vec<_>>(), [([129, 2], Visible)]);
}

#[test]
fn invalid_updates_leave_memory_and_last_change_set_intact() {
    let limits = TileFogLimits2d {
        max_cells: 81,
        max_sources: 2,
        max_visits: 33,
    };
    for grid in [[0, 2], [9, 10], [u32::MAX; 2]] {
        assert!(matches!(
            TileFog2d::new(grid, limits),
            Err(TileFogError2d::InvalidGrid(_))
        ));
    }
    let mut f = TileFog2d::new([9, 9], limits).unwrap();
    let start = eye([4, 4], 2);
    let stats = f.update_with(&[start], |_| false).unwrap();
    assert_eq!(stats.visits, 33);
    let changes = f.changes().collect::<Vec<_>>();
    assert_eq!(
        f.update_with(&[start; 3], |_| false),
        Err(TileFogError2d::SourceLimit(2))
    );
    assert_eq!(
        f.update_with(&[start, eye([9, 2], 0)], |_| panic!("validate first")),
        Err(TileFogError2d::Outside(1))
    );
    assert_eq!(
        f.update(&nav([2, 2]), &[start]),
        Err(TileFogError2d::GridMismatch)
    );
    assert_eq!(
        f.update_with(&[eye([0, 0], u16::MAX)], |[x, y]| x + y == 7),
        Err(TileFogError2d::VisitLimit(33))
    );
    assert_eq!(f.stats(), stats);
    assert_eq!(f.changes().collect::<Vec<_>>(), changes);
    assert_eq!(f.visibility([0, 0]), Some(Unknown));
    assert_eq!(f.update_with(&[start], |_| false).unwrap().changed, 0);
}

#[test]
fn moving_occluder_reveals_terrain_and_preserves_memory() {
    let mut grid = nav([8, 1]);
    let mut f = fog(grid.grid());
    let source = eye([0, 0], u16::MAX);
    grid.set_obstacle(17, [2, 0]).unwrap();
    assert_eq!(f.update(&grid, &[source]).unwrap().visible, 3);
    assert_eq!(f.visibility([2, 0]), Some(Visible));
    assert_eq!(f.visibility([3, 0]), Some(Unknown));
    grid.set_obstacle(17, [6, 0]).unwrap();
    assert_eq!(f.update(&grid, &[source]).unwrap().discovered, 4);
    grid.set_obstacle(17, [2, 0]).unwrap();
    assert_eq!(f.update(&grid, &[source]).unwrap().changed, 4);
    assert_eq!(f.visibility([6, 0]), Some(Explored));
    assert_eq!(f.update_with(&[source], |_| false).unwrap().visible, 8);
}

#[test]
fn local_work_is_independent_of_floor_area_and_stops_behind_a_wall() {
    let mut f = fog([4096, 4096]);
    let source = eye([2000, 2000], 16);
    let stats = f.update_with(&[source], |_| false).unwrap();
    assert_eq!(stats.visits, 1 + 4 * (17 * 17 - 1));
    assert_eq!(stats.visible, 797);
    assert_eq!(f.changes().count(), 797);
    let enclosed = f.update_with(&[source], |_| true).unwrap();
    assert_eq!((enclosed.visits, enclosed.visible), (9, 5));
    assert_eq!(enclosed.explored, 797);
    assert_eq!(f.changes().count(), 792);
}
