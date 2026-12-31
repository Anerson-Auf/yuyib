use std::time::Duration;

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;

use super::*;
use crate::{
    TileAnimFrame2d, TileChunkConfig2d, TileChunkExtractError, TileCollisionLimits, TileFlip2d,
    TileMapComposer2d, TileMapComposerError2d, TileRegionAnimation2d, TileViewport2d,
    extract_tile_collisions_2d, extract_tiles_2d, extract_tiles_chunked_2d,
    step_tile_map_animations_2d,
};

const EMPTY: TileStamp2d = TileStamp2d::empty();
const WALL: TileStamp2d = TileStamp2d::filled(1, true);
const FLOOR: TileStamp2d = TileStamp2d::filled(0, false);
const BLOCK: TileStamp2d = TileStamp2d {
    tile: None,
    solid: true,
};

fn atlas() -> Vec<TextureRegion> {
    let mut assets = Assets::new();
    let size = TextureSize::new(16, 8).unwrap();
    let cell = TextureSize::new(8, 8).unwrap();
    let texture = assets.insert(Texture::new(size));
    [0, 8]
        .map(|x| TextureRegion::new(texture, size, PixelPoint { x, y: 0 }, cell).unwrap())
        .to_vec()
}

fn level(id: &str, grid: [u32; 2]) -> TileLevel2d {
    let (map, collision) = TileMapComposer2d::new(grid, [8.0, 12.0], atlas())
        .unwrap()
        .build()
        .unwrap();
    TileLevel2d {
        id: id.into(),
        name: "Зал".into(),
        map: map.with_position([-24.0, 8.0]),
        collision,
    }
}

fn selected(grid: [u32; 2], limits: TileEditLimits2d) -> TileLevels2d {
    let mut levels = TileLevels2d::with_edit_limits(limits);
    levels.insert(level("a", grid)).unwrap();
    levels.activate("a").unwrap();
    levels
}

fn paint(levels: &mut TileLevels2d, cell: [u32; 2], stamp: TileStamp2d) -> TileChanges2d {
    let mut edit = levels.edit().unwrap();
    edit.paint(cell, stamp).unwrap();
    edit.commit().unwrap()
}

#[test]
fn one_stroke_reports_only_net_changes_in_both_directions() {
    let mut levels = selected([9, 5], TileEditLimits2d::default());
    let mut edit = levels.edit().unwrap();
    edit.paint([0, 4], BLOCK).unwrap();
    edit.paint([8, 1], WALL).unwrap();
    edit.paint_world([-24.0, 8.0], WALL).unwrap();
    edit.paint([0, 0], EMPTY).unwrap();
    edit.fill_rect([0, 1, 2, 1], FLOOR).unwrap();
    edit.stamp([0, 1, 2, 1], |x, y, old| {
        assert_eq!((y, old), (1, FLOOR));
        (x == 0).then_some(TileStamp2d { solid: true, ..old })
    })
    .unwrap();
    assert_eq!(edit.cell([0, 1]), Some(TileStamp2d::filled(0, true)));
    let changes = edit.commit().unwrap();
    assert_eq!(changes.level_id, "a");
    let cells: Vec<_> = changes.cells().collect();
    assert_eq!(
        cells.iter().map(|c| c.cell).collect::<Vec<_>>(),
        [[0, 1], [1, 1], [8, 1], [0, 4]]
    );
    let config = TileChunkConfig2d::new([2, 3], 8).unwrap();
    assert_eq!(
        changes.chunks(config).collect::<Vec<_>>(),
        [[0, 0], [4, 0], [0, 1]]
    );
    for c in &cells {
        assert_eq!(c.before, EMPTY);
        assert_eq!(levels.active().unwrap().cell(c.cell), Some(c.after));
    }
    let undone = levels.undo().unwrap().unwrap();
    for (forward, reverse) in cells.iter().zip(undone.cells()) {
        assert_eq!(reverse.cell, forward.cell);
        assert_eq!((reverse.before, reverse.after), (forward.after, EMPTY));
        assert_eq!(levels.active().unwrap().cell(reverse.cell), Some(EMPTY));
    }
    assert!(levels.undo().unwrap().is_none());
    assert_eq!(
        levels.redo().unwrap().unwrap().cells().collect::<Vec<_>>(),
        cells
    );
    assert!(levels.redo().unwrap().is_none());
}

#[test]
fn late_error_dropped_edit_and_no_op_preserve_redo() {
    let mut levels = selected([4, 2], TileEditLimits2d::default());
    paint(&mut levels, [3, 0], WALL);
    levels.undo().unwrap();
    {
        let mut edit = levels.edit().unwrap();
        edit.paint([1, 1], WALL).unwrap();
    }
    let mut edit = levels.edit().unwrap();
    edit.paint([0, 0], BLOCK).unwrap();
    let error = TileEditError2d::InvalidTile(2);
    assert_eq!(
        edit.stamp([0, 0, 4, 2], |x, y, _| {
            Some(if [x, y] == [3, 1] {
                TileStamp2d::filled(2, false)
            } else {
                WALL
            })
        }),
        Err(error)
    );
    assert_eq!(edit.paint([0, 0], FLOOR), Err(error));
    assert_eq!(edit.commit().unwrap_err(), error);
    let mut edit = levels.edit().unwrap();
    edit.paint([0, 0], BLOCK).unwrap();
    edit.paint([0, 0], EMPTY).unwrap();
    assert_eq!(edit.commit().unwrap().cells().len(), 0);
    for y in 0..2 {
        for x in 0..4 {
            assert_eq!(levels.active().unwrap().cell([x, y]), Some(EMPTY));
        }
    }
    assert_eq!(levels.redo().unwrap().unwrap().cells().len(), 1);
    assert_eq!(levels.active().unwrap().cell([3, 0]), Some(WALL));
    levels.undo().unwrap();
    paint(&mut levels, [0, 0], BLOCK);
    assert!(levels.redo().unwrap().is_none());
}

#[test]
fn interrupted_stamp_cannot_be_committed() {
    let mut levels = selected([3, 1], TileEditLimits2d::default());
    let mut edit = levels.edit().unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        edit.stamp([0, 0, 3, 1], |x, _, _| {
            assert_ne!(x, 2);
            Some(WALL)
        })
    }));
    assert!(result.is_err());
    assert_eq!(edit.commit().unwrap_err(), TileEditError2d::Interrupted);
    assert_eq!(levels.active().unwrap().cell([0, 0]), Some(EMPTY));
    assert!(levels.undo().unwrap().is_none());
}

#[test]
fn flood_uses_pending_boundaries_and_never_crosses_diagonals() {
    let mut levels = selected([5, 5], TileEditLimits2d::default());
    let mut edit = levels.edit().unwrap();
    edit.fill_rect([2, 0, 1, 5], BLOCK).unwrap();
    edit.paint([0, 1], WALL).unwrap();
    edit.paint([1, 0], BLOCK).unwrap();
    edit.flood_fill([0, 0], FLOOR).unwrap();
    assert_eq!(edit.cell([1, 1]), Some(EMPTY));
    edit.flood_fill([1, 4], FLOOR).unwrap();
    edit.flood_fill([1, 4], FLOOR).unwrap();
    assert_eq!(edit.cell([0, 1]), Some(WALL));
    assert_eq!(edit.cell([2, 3]), Some(BLOCK));
    assert_eq!(edit.cell([3, 3]), Some(EMPTY));
    assert_eq!(edit.commit().unwrap().cells().len(), 15);
    assert_eq!(levels.undo().unwrap().unwrap().cells().len(), 15);
    assert!(
        levels
            .active()
            .unwrap()
            .collision
            .solid()
            .iter()
            .all(|solid| !solid)
    );
}

#[test]
fn bounds_and_work_limits_reject_entire_transactions() {
    let mut levels = selected(
        [4, 2],
        TileEditLimits2d {
            max_work: 7,
            ..TileEditLimits2d::default()
        },
    );
    for rect in [
        [3, 1, 2, 1],
        [0, 2, 1, 1],
        [u32::MAX, 0, 2, 1],
        [0, 1, 1, u32::MAX],
    ] {
        let mut edit = levels.edit().unwrap();
        edit.paint([0, 0], WALL).unwrap();
        assert_eq!(
            edit.stamp(rect, |_, _, _| unreachable!()),
            Err(TileEditError2d::OutOfBounds)
        );
        assert_eq!(edit.commit().unwrap_err(), TileEditError2d::OutOfBounds);
    }
    for world in [
        [8.0, 8.0],
        [-24.0, 32.0],
        [f32::NAN, 9.0],
        [-24.0, f32::INFINITY],
    ] {
        let mut edit = levels.edit().unwrap();
        assert_eq!(
            edit.paint_world(world, WALL),
            Err(TileEditError2d::OutOfBounds)
        );
    }
    let mut edit = levels.edit().unwrap();
    edit.stamp([4, 2, 0, 0], |_, _, _| unreachable!()).unwrap();
    assert_eq!(
        edit.stamp([0, 0, 4, 2], |_, _, _| unreachable!()),
        Err(TileEditError2d::WorkLimit)
    );
    let mut edit = levels.edit().unwrap();
    assert_eq!(
        edit.flood_fill([0, 0], WALL),
        Err(TileEditError2d::WorkLimit)
    );
    assert_eq!(edit.commit().unwrap_err(), TileEditError2d::WorkLimit);
    assert!(levels.undo().unwrap().is_none());
    assert_eq!(levels.active().unwrap().cell([0, 0]), Some(EMPTY));
    let mut edit = levels.edit().unwrap();
    edit.fill_rect([0, 0, 3, 2], WALL).unwrap();
    edit.paint_world([8.0_f32.next_down(), 32.0_f32.next_down()], BLOCK)
        .unwrap();
    assert_eq!(edit.commit().unwrap().cells().len(), 7);
    assert_eq!(levels.active().unwrap().cell([3, 1]), Some(BLOCK));
}

#[test]
fn history_evicts_whole_steps_and_rejects_an_oversized_branch() {
    for (steps, cells) in [(2, 8), (8, 2)] {
        let limits = TileEditLimits2d {
            max_work: 12,
            max_history_cells: cells,
            max_history_steps: steps,
        };
        let mut levels = selected([4, 3], limits);
        for x in 0..3 {
            paint(&mut levels, [x, 0], WALL);
        }
        levels.undo().unwrap().unwrap();
        let mut edit = levels.edit().unwrap();
        edit.fill_rect([0, 0, 4, 3], FLOOR).unwrap();
        assert_eq!(edit.commit().unwrap_err(), TileEditError2d::HistoryLimit);
        levels.redo().unwrap().unwrap();
        levels.undo().unwrap().unwrap();
        levels.undo().unwrap().unwrap();
        assert!(levels.undo().unwrap().is_none());
        let current = levels.active().unwrap();
        assert_eq!(current.cell([0, 0]), Some(WALL));
        assert_eq!(current.cell([1, 0]), Some(EMPTY));
        assert_eq!(current.cell([2, 0]), Some(EMPTY));
    }
}

#[test]
fn large_grid_budget_precedes_allocation_and_flood_uses_no_recursion() {
    for grid in [[u32::MAX, u32::MAX], [4096, 4097]] {
        assert_eq!(
            TileMapComposer2d::new(grid, [1.0; 2], atlas()).unwrap_err(),
            TileMapComposerError2d::GridTooLarge
        );
    }
    assert_eq!(
        TileMapComposer2d::with_cell_limit([4, 2], [1.0; 2], atlas(), 7).unwrap_err(),
        TileMapComposerError2d::GridTooLarge
    );
    assert!(TileMapComposer2d::with_cell_limit([4, 2], [1.0; 2], atlas(), 8).is_ok());
    let mut levels = selected([1, 32_768], TileEditLimits2d::default());
    let mut edit = levels.edit().unwrap();
    edit.flood_fill([0, 0], WALL).unwrap();
    let changes = edit.commit().unwrap();
    assert_eq!(changes.cells().len(), 32_768);
    assert_eq!(levels.active().unwrap().cell([0, 32_767]), Some(WALL));
    assert_eq!(levels.undo().unwrap().unwrap().cells().len(), 32_768);
}

#[test]
fn history_stays_with_the_id_across_failed_entries_and_visibility_changes() {
    let mut levels = selected([4, 2], TileEditLimits2d::default());
    let mut other = level("b", [2, 3]);
    other.map.position = [-8.0, -4.0];
    levels.insert(other).unwrap();
    let world = [-8.0, 8.0];
    paint(&mut levels, [2, 0], BLOCK);
    assert_eq!(levels.activate_at("b", [0.0, 12.0]).unwrap(), world);
    let mut edit = levels.edit().unwrap();
    edit.paint_world(world, WALL).unwrap();
    assert_eq!(edit.commit().unwrap().level_id, "b");
    let hits: Vec<_> = levels
        .visible_at(world)
        .map(|h| (h.cell, h.stamp))
        .collect();
    assert_eq!(hits, [([2, 0], BLOCK), ([0, 1], WALL)]);
    assert!(levels.activate_at("a", [32.0, 0.0]).is_err());
    assert_eq!(levels.undo().unwrap().unwrap().level_id, "b");
    levels.set_visible("b", false).unwrap();
    assert_eq!(levels.edit().unwrap_err(), TileEditError2d::NoActiveLevel);
    assert_eq!(levels.undo().unwrap_err(), TileEditError2d::NoActiveLevel);
    assert_eq!(levels.redo().unwrap_err(), TileEditError2d::NoActiveLevel);
    levels.activate("a").unwrap();
    levels.undo().unwrap().unwrap();
    paint(&mut levels, [2, 0], FLOOR);
    levels.set_visible("b", true).unwrap();
    levels.activate("b").unwrap();
    levels.redo().unwrap().unwrap();
    assert_eq!(levels.active().unwrap().sample(world).unwrap().stamp, WALL);
    assert_eq!(levels.get("a").unwrap().sample(world).unwrap().stamp, FLOOR);
}

#[test]
fn world_brush_and_both_extractors_agree_at_viewport_seams() {
    let mut levels = selected([3, 1], TileEditLimits2d::default());
    let point = [-0.000_000_1, 8.0];
    let mut edit = levels.edit().unwrap();
    edit.paint_world(point, WALL).unwrap();
    assert_eq!(edit.commit().unwrap().cells().next().unwrap().cell, [2, 0]);
    let mut world = World::new();
    world.spawn(levels);
    for (x, count) in [
        (point[0], 1),
        (0.0, 0),
        (-9.0, 0),
        ((-9.0_f32).next_up(), 1),
    ] {
        let vp = TileViewport2d::new([x, 8.0], [1.0, 12.0]).unwrap();
        let full = extract_tiles_2d(&mut world, vp);
        assert_eq!(full.len(), count, "x={x}");
        let limited =
            extract_tiles_chunked_2d(&mut world, vp, TileChunkConfig2d::default()).unwrap();
        assert_eq!(limited.draws(), full.draws(), "x={x}");
    }
}

#[test]
fn ecs_follows_selection_without_stale_maps_or_duplicate_collision() {
    let mut world = World::new();
    let mut levels = selected([4, 2], TileEditLimits2d::default());
    levels.insert(level("b", [2, 1])).unwrap();
    paint(&mut levels, [0, 0], WALL);
    paint(&mut levels, [1, 0], FLOOR);
    let stale = levels.active().unwrap().clone();
    let entity = world.spawn((levels, stale.map, stale.collision)).id();
    let vp = TileViewport2d::new([-24.0, 8.0], [32.0, 24.0]).unwrap();
    let check = |world: &mut World, draws, solids| {
        let full = extract_tiles_2d(world, vp);
        let chunks = extract_tiles_chunked_2d(world, vp, TileChunkConfig2d::default()).unwrap();
        assert_eq!(full.len(), draws);
        assert_eq!(full.draws(), chunks.draws());
        let rects = extract_tile_collisions_2d(world, TileCollisionLimits::default()).unwrap();
        assert_eq!(rects.len(), solids);
        assert!(rects.iter().all(|r| r.entity == entity));
    };
    check(&mut world, 2, 1);
    let small = TileChunkConfig2d::new([1, 1], 1).unwrap();
    assert_eq!(
        extract_tiles_chunked_2d(&mut world, vp, small).unwrap_err(),
        TileChunkExtractError::DrawLimitExceeded { maximum: 1 }
    );
    world
        .get_mut::<TileLevels2d>(entity)
        .unwrap()
        .activate("b")
        .unwrap();
    check(&mut world, 0, 0);
    paint(
        &mut world.get_mut::<TileLevels2d>(entity).unwrap(),
        [1, 0],
        BLOCK,
    );
    check(&mut world, 0, 1);
    let rects = extract_tile_collisions_2d(&mut world, TileCollisionLimits::default()).unwrap();
    assert_eq!(rects[0].origin, [-16.0, 8.0]);
    world
        .get_mut::<TileLevels2d>(entity)
        .unwrap()
        .set_visible("b", false)
        .unwrap();
    check(&mut world, 0, 0);
    world
        .get_mut::<TileLevels2d>(entity)
        .unwrap()
        .activate("a")
        .unwrap();
    world
        .get_mut::<TileLevels2d>(entity)
        .unwrap()
        .undo()
        .unwrap();
    check(&mut world, 1, 1);
}

#[test]
fn imported_flips_and_animation_survive_edit_and_undo() {
    let mut room = level("a", [1, 1]);
    let tick = Duration::from_millis(100);
    let flip = TileFlip2d::from_tiled_gid_flags(0x8000_0000);
    let animation = TileRegionAnimation2d::new(
        0,
        vec![
            TileAnimFrame2d {
                region_index: 0,
                duration: tick,
            },
            TileAnimFrame2d {
                region_index: 1,
                duration: tick,
            },
        ],
    )
    .unwrap();
    room.map = room
        .map
        .with_flips(vec![flip])
        .unwrap()
        .with_region_animations(vec![animation])
        .unwrap();
    let mut levels = TileLevels2d::default();
    levels.insert(room).unwrap();
    levels.activate("a").unwrap();
    paint(&mut levels, [0, 0], FLOOR);
    let mut world = World::new();
    let entity = world.spawn(levels).id();
    let vp = TileViewport2d::new([-24.0, 8.0], [8.0, 12.0]).unwrap();
    assert_eq!(
        extract_tiles_2d(&mut world, vp).draws()[0]
            .region
            .origin()
            .x,
        0
    );
    step_tile_map_animations_2d(&mut world, tick);
    {
        let mut levels = world.get_mut::<TileLevels2d>(entity).unwrap();
        paint(&mut levels, [0, 0], BLOCK);
        levels.undo().unwrap();
        assert_eq!(levels.active().unwrap().map.flips(), &[flip]);
    }
    let draws = extract_tiles_2d(&mut world, vp);
    assert_eq!(draws.draws()[0].region.origin().x, 8);
    assert!(draws.draws()[0].size[0] < 0.0);
}

#[test]
fn row_strokes_and_mixed_overwrites_match_the_same_ordered_history() {
    let flip = TileFlip2d::from_tiled_gid_flags(0x6000_0000);
    for reverse in [false, true] {
        let mut levels = selected([67, 33], TileEditLimits2d::default());
        let mut edit = levels.edit().unwrap();
        if reverse {
            edit.paint([66, 32], WALL).unwrap();
        }
        edit.fill_rect([2, 0, 65, 33], FLOOR).unwrap();
        // Revisit old entries without changing the state used for undo.
        edit.set_flip([3, 0], flip).unwrap();
        edit.paint([3, 0], WALL).unwrap();
        edit.paint([57, 14], EMPTY).unwrap();
        edit.paint([66, 32], EMPTY).unwrap();
        assert_eq!(edit.flip([3, 0]), Some(flip));
        assert_eq!(edit.cell([57, 14]), Some(EMPTY));
        let changes = edit.commit().unwrap();
        let actual: Vec<_> = changes.oriented_cells().collect();
        let mut expected = Vec::new();
        for y in 0..33 {
            for x in 2..67 {
                let cell = [x, y];
                if cell == [57, 14] || cell == [66, 32] {
                    continue;
                }
                let special = cell == [3, 0];
                expected.push((
                    TileCellChange2d {
                        cell,
                        before: EMPTY,
                        after: if special { WALL } else { FLOOR },
                    },
                    TileFlip2d::NONE,
                    if special { flip } else { TileFlip2d::NONE },
                ));
            }
        }
        assert_eq!(actual, expected);
        levels.undo().unwrap().unwrap();
        assert_eq!(levels.active().unwrap().cell([3, 0]), Some(EMPTY));
        assert_eq!(
            levels.active().unwrap().flip([3, 0]),
            Some(TileFlip2d::NONE)
        );
        assert!(levels.redo().unwrap().unwrap().oriented_cells().eq(actual));
    }
}

#[test]
fn brush_transition_to_an_index_keeps_draft_reads_and_flip_only_changes() {
    const W: usize = 19;
    const H: usize = 12;
    let mut levels = selected([W as u32, H as u32], Default::default());
    let mut cells = [(EMPTY, TileFlip2d::NONE); W * H];
    let mut rng = 43_u32;
    let mut next = || {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        rng
    };
    for _ in 0..30 {
        let before = cells;
        let mut draft = levels.edit().unwrap();
        draft.fill_rect([2, 2, 13, 8], FLOOR).unwrap();
        for y in 2..10 {
            for x in 2..15 {
                cells[y * W + x].0 = FLOOR;
            }
        }
        for _ in 0..180 {
            let i = next() as usize % cells.len();
            let p = [(i % W) as u32, (i / W) as u32];
            assert_eq!(draft.cell(p), Some(cells[i].0));
            assert_eq!(draft.flip(p), Some(cells[i].1));
            if next().is_multiple_of(3) {
                cells[i].1 = TileFlip2d::from_tiled_gid_flags(next());
                draft.set_flip(p, cells[i].1).unwrap();
            } else {
                cells[i].0 = [FLOOR, BLOCK, WALL, EMPTY][next() as usize % 4];
                draft.paint(p, cells[i].0).unwrap();
            }
        }
        let history = draft.commit().unwrap();
        let mut actual = history.oriented_cells();
        for (i, &(after, b)) in cells.iter().enumerate() {
            if before[i] == cells[i] {
                continue;
            }
            let p = [(i % W) as u32, (i / W) as u32];
            let (old, a) = before[i];
            assert_eq!(
                actual.next(),
                Some((
                    TileCellChange2d {
                        cell: p,
                        before: old,
                        after
                    },
                    a,
                    b
                ))
            );
        }
        assert_eq!(actual.next(), None);
    }
}
