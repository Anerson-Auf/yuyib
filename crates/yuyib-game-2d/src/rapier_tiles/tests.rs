use super::*;
use crate::{TileFlip2d, TileStamp2d, build_tile_static_colliders_2d, extract_tile_collisions_2d};
use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_physics::{
    BodyId2d, CharacterMoveConfig2d, CollisionGroups2d, DynamicsBackend2d, DynamicsWorldConfig2d,
    Ray2d, Vec2, raycast_aabb_2d,
};

mod indexed;

const WALL: TileStamp2d = TileStamp2d {
    tile: None,
    solid: true,
};
const EMPTY: TileStamp2d = TileStamp2d::empty();

fn level(id: &str, grid: [u32; 2], size: [f32; 2], origin: [f32; 2]) -> TileLevel2d {
    let mut textures = Assets::new();
    let pixels = TextureSize::new(8, 8).unwrap();
    let texture = textures.insert(Texture::new(pixels));
    let region = TextureRegion::new(texture, pixels, PixelPoint::default(), pixels).unwrap();
    let (map, collision) = TileMapComposer2d::new(grid, size, vec![region])
        .unwrap()
        .build()
        .unwrap();
    TileLevel2d {
        id: id.into(),
        name: id.into(),
        map: map.with_position(origin),
        collision,
    }
}

fn selected(grid: [u32; 2]) -> TileLevels2d {
    let mut levels = TileLevels2d::with_saves(4, Default::default(), Default::default());
    levels
        .insert(level("a", grid, [2.0, 1.5], [-64.0, -48.0]))
        .unwrap();
    levels.activate("a").unwrap();
    levels
}

fn world() -> RapierDynamicsWorld2d {
    RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz()).unwrap()
}

fn paint(levels: &mut TileLevels2d, cell: [u32; 2], stamp: TileStamp2d) -> TileChanges2d {
    let mut edit = levels.edit().unwrap();
    edit.paint(cell, stamp).unwrap();
    edit.commit().unwrap()
}

fn hit(w: &RapierDynamicsWorld2d, x: f32, y: f32) -> Option<BodyId2d> {
    let ray = Ray2d::new(Vec2::new(x, y), Vec2::new(1.0, 0.0)).unwrap();
    w.raycast(ray, 0.001, 16, CollisionGroups2d::all(), None, false)
        .unwrap()
        .map(|(id, _, _)| id)
}

#[test]
fn solid_rectangles_stop_at_chunk_edges_and_only_edited_bodies_change() {
    let mut levels = selected([65, 34]);
    let mut edit = levels.edit().unwrap();
    edit.fill_rect([0, 0, 65, 34], WALL).unwrap();
    edit.commit().unwrap();
    let mut walls = TileRapier2d::default();
    let mut w = world();
    let full = walls.sync_active(&mut w, &levels).unwrap();
    assert_eq!(
        (
            full.scanned_cells,
            full.updated_chunks,
            walls.collider_count()
        ),
        (2210, 6, 6)
    );
    let keep = hit(&w, -1.0, -0.75).unwrap();
    let old = hit(&w, 1.0, 0.75).unwrap();
    assert_ne!(keep, old);
    let mut edit = levels.edit().unwrap();
    edit.paint([32, 32], EMPTY).unwrap();
    edit.paint([33, 32], EMPTY).unwrap();
    edit.paint([64, 33], EMPTY).unwrap();
    let delta = edit.commit().unwrap();
    let report = walls.apply_changes(&mut w, &levels, &delta).unwrap();
    assert_eq!(
        report,
        TileRapierSync2d {
            rebuilt: false,
            examined_changes: 3,
            updated_chunks: 2,
            scanned_cells: 66,
            removed_colliders: 2,
            inserted_colliders: 3,
        }
    );
    assert_eq!(w.translation(old), None);
    assert_eq!(hit(&w, -1.0, -0.75), Some(keep));
    assert_eq!(hit(&w, 1.0, 0.75), None);
    assert_eq!(hit(&w, 65.0, 2.25), None);
    assert_eq!(hit(&w, 5.0, 0.75), hit(&w, 1.0, 2.25));
    assert_eq!((w.body_count(), w.collider_count()), (6, 7));
    assert_eq!(
        walls.apply_changes(&mut w, &levels, &delta).unwrap(),
        Default::default()
    );
    assert_eq!(
        walls.sync_active(&mut w, &levels).unwrap(),
        Default::default()
    );
    w.step(None).unwrap();
    assert_eq!(hit(&w, -1.0, -0.75), Some(keep));
}

#[test]
fn undo_redo_and_level_switch_change_movement_before_any_step() {
    let mut levels = selected([64; 2]);
    levels
        .insert(level("b", [2, 1], [1.0, 3.0], [-9.0, 0.0]))
        .unwrap();
    let mut w = world();
    let actor = w
        .insert_kinematic_position_cuboid([-3.0, 0.75], [0.25; 2])
        .unwrap();
    let ball = w.insert_dynamic_ball([9.0, 8.0], 0.4).unwrap();
    w.set_linear_velocity(ball, [1.0, -2.0]).unwrap();
    let walk = |w: &mut RapierDynamicsWorld2d| {
        w.set_translation(actor, [-3.0, 0.75]).unwrap();
        w.move_kinematic_character(
            actor,
            [6.0, 0.0],
            1.0 / 60.0,
            CharacterMoveConfig2d::default(),
        )
        .unwrap()
        .translation[0]
    };
    let mut walls = TileRapier2d::default();
    walls.sync_active(&mut w, &levels).unwrap();
    assert_eq!(walk(&mut w), 6.0);
    paint(&mut levels, [32, 32], WALL);
    walls.sync_active(&mut w, &levels).unwrap();
    assert!((2.7..2.76).contains(&walk(&mut w)));
    let undo = levels.undo().unwrap().unwrap();
    walls.apply_changes(&mut w, &levels, &undo).unwrap();
    assert_eq!(walk(&mut w), 6.0);
    levels.redo().unwrap().unwrap();
    walls.sync_active(&mut w, &levels).unwrap();
    assert!((2.7..2.76).contains(&walk(&mut w)));
    levels.activate("b").unwrap();
    paint(&mut levels, [0, 0], WALL);
    assert!(walls.sync_active(&mut w, &levels).unwrap().rebuilt);
    assert_eq!(walls.level_id(), Some("b"));
    assert!(hit(&w, -8.5, 1.5).is_some());
    assert_eq!(walk(&mut w), 6.0);
    levels.activate("a").unwrap();
    walls.sync_active(&mut w, &levels).unwrap();
    assert!(hit(&w, -8.5, 1.5).is_none());
    assert!((2.7..2.76).contains(&walk(&mut w)));
    assert_eq!(w.linear_velocity(ball), Some([1.0, -2.0]));
    assert_eq!(w.translation(ball), Some([9.0, 8.0]));
    walls.release(&mut w).unwrap();
    assert_eq!(walk(&mut w), 6.0);
    assert_eq!((w.body_count(), w.collider_count()), (2, 2));
    w.step(None).unwrap();
    assert!(w.translation(ball).unwrap()[0] > 9.0);
}

#[test]
fn newly_painted_support_catches_a_falling_body_and_survives_an_adjacent_edit() {
    let mut levels = selected([64; 2]);
    let mut w = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::earth_60hz()).unwrap();
    let ball = w.insert_dynamic_ball([1.0, 1.0], 0.25).unwrap();
    let mut walls = TileRapier2d::default();
    walls.sync_active(&mut w, &levels).unwrap();
    for _ in 0..10 {
        w.step(None).unwrap();
    }
    let falling = w.linear_velocity(ball).unwrap();
    assert!(falling[1] < -1.0);
    paint(&mut levels, [32, 31], WALL);
    walls.sync_active(&mut w, &levels).unwrap();
    assert_eq!(w.linear_velocity(ball), Some(falling));
    for _ in 0..90 {
        w.step(None).unwrap();
    }
    assert!((0.23..0.26).contains(&w.translation(ball).unwrap()[1]));
    let old = hit(&w, 1.0, -0.75).unwrap();
    assert_eq!(w.collect_contact_pairs().len(), 1);
    paint(&mut levels, [33, 31], WALL);
    walls.sync_active(&mut w, &levels).unwrap();
    let new = hit(&w, 1.0, -0.75).unwrap();
    assert_ne!(old, new);
    assert!(w.collect_contact_pairs().is_empty());
    w.step(None).unwrap();
    let pairs = w.collect_contact_pairs();
    assert_eq!(pairs.len(), 1);
    assert_eq!((pairs[0].body_a, pairs[0].body_b), (ball, new));
    paint(&mut levels, [32, 31], EMPTY);
    walls.sync_active(&mut w, &levels).unwrap();
    for _ in 0..60 {
        w.step(None).unwrap();
    }
    assert!(w.translation(ball).unwrap()[1] < -4.0);
    assert!(w.collect_contact_pairs().is_empty());
}

#[test]
fn strict_versions_reject_sibling_and_stale_changes_then_sync_and_restore() {
    use TileRapierError2d::{NoActiveLevel, StaleChanges, WrongLevel};
    let mut levels = selected([8; 2]);
    let mut walls = TileRapier2d::default();
    let mut w = world();
    walls.sync_active(&mut w, &levels).unwrap();
    let first = paint(&mut levels, [0, 0], WALL);
    let bytes = levels.save_edits().unwrap();
    let second = paint(&mut levels, [1, 1], WALL);
    for stale in [&first, &second] {
        assert_eq!(
            walls.apply_changes(&mut w, &levels, stale),
            Err(StaleChanges)
        );
    }
    assert_eq!(w.body_count(), 0);
    assert!(walls.sync_active(&mut w, &levels).unwrap().rebuilt);
    assert_eq!(w.collider_count(), 2);
    let id = hit(&w, -63.0, -47.25).unwrap();
    let noop = paint(&mut levels, [0, 0], WALL);
    assert_eq!(
        walls.apply_changes(&mut w, &levels, &noop).unwrap(),
        Default::default()
    );
    let mut edit = levels.edit().unwrap();
    edit.paint([0, 0], TileStamp2d::filled(0, true)).unwrap();
    edit.set_flip(
        [1, 1],
        TileFlip2d {
            horizontal: true,
            ..TileFlip2d::NONE
        },
    )
    .unwrap();
    let visual = edit.commit().unwrap();
    let mut forged = visual.clone();
    forged.level_id = "other".into();
    assert_eq!(
        walls.apply_changes(&mut w, &levels, &forged),
        Err(WrongLevel)
    );
    let update = walls.apply_changes(&mut w, &levels, &visual).unwrap();
    assert_eq!(
        update,
        TileRapierSync2d {
            examined_changes: 2,
            ..Default::default()
        }
    );
    assert_eq!(hit(&w, -63.0, -47.25), Some(id));
    levels.restore_edits(&bytes).unwrap();
    assert_eq!(
        walls.apply_changes(&mut w, &levels, &visual),
        Err(StaleChanges)
    );
    walls.sync_active(&mut w, &levels).unwrap();
    assert_eq!(w.collider_count(), 1);
    let mut fresh = selected([8; 2]);
    fresh.restore_edits(&bytes).unwrap();
    let sibling = paint(&mut fresh, [2, 0], WALL);
    assert_eq!(
        walls.apply_changes(&mut w, &fresh, &sibling),
        Err(WrongLevel)
    );
    assert!(walls.sync_active(&mut w, &fresh).unwrap().rebuilt);
    assert!(hit(&w, -59.0, -47.25).is_some());
    fresh.set_visible("a", false).unwrap();
    assert_eq!(walls.sync_active(&mut w, &fresh), Err(NoActiveLevel));
    assert_eq!(w.collider_count(), 2);
    walls.release(&mut w).unwrap();
    assert_eq!(w.collider_count(), 0);
}

#[test]
fn same_numeric_handles_cannot_cross_worlds_even_when_the_binding_is_empty() {
    let mut a = world();
    let mut b = world();
    let mut levels = selected([4; 2]);
    let mut walls = TileRapier2d::default();
    let wrong = TileRapierError2d::Physics(RapierFixedError2d::WrongWorld);
    walls.sync_active(&mut a, &levels).unwrap();
    assert_eq!(walls.sync_active(&mut b, &levels), Err(wrong));
    let delta = paint(&mut levels, [0, 0], WALL);
    walls.apply_changes(&mut a, &levels, &delta).unwrap();
    let other = b.insert_dynamic_ball([3.0, 5.0], 0.5).unwrap();
    assert_eq!(hit(&a, -63.0, -47.25), Some(other));
    assert_eq!(walls.release(&mut b), Err(wrong));
    assert_eq!(walls.apply_changes(&mut b, &levels, &delta), Err(wrong));
    assert_eq!(walls.rebuild_active(&mut b, &levels), Err(wrong));
    assert_eq!(b.translation(other), Some([3.0, 5.0]));
    assert_eq!(a.body_count(), 1);
    walls.release(&mut a).unwrap();
    walls.release(&mut a).unwrap();
    assert_eq!(a.body_count(), 0);
    assert_eq!(walls.level_id(), None);
    walls.sync_active(&mut b, &levels).unwrap();
    assert_eq!(b.body_count(), 2);
    walls.release(&mut b).unwrap();
    assert_eq!(b.translation(other), Some([3.0, 5.0]));
}

#[test]
fn geometry_and_budget_errors_preserve_the_old_level_including_the_last_chunk() {
    use TileRapierError2d::{
        CellLimit, ChunkLimit, ColliderLimit, DirtyChunkLimit, EditLimit, InvalidBounds,
    };
    let mut levels = selected([33, 2]);
    let mut w = world();
    let mut walls = TileRapier2d::new(TileRapierLimits2d {
        max_cells: 66,
        max_chunks: 2,
        max_edit_cells: 3,
        max_dirty_chunks: 2,
        max_colliders: 1,
    });
    paint(&mut levels, [0, 0], WALL);
    walls.sync_active(&mut w, &levels).unwrap();
    let old = hit(&w, -63.0, -47.25).unwrap();
    let mut edit = levels.edit().unwrap();
    edit.paint([0, 0], EMPTY).unwrap();
    edit.paint([1, 0], WALL).unwrap();
    edit.paint([32, 0], WALL).unwrap();
    let delta = edit.commit().unwrap();
    assert_eq!(
        walls.apply_changes(&mut w, &levels, &delta),
        Err(ColliderLimit)
    );
    assert_eq!(walls.sync_active(&mut w, &levels), Err(ColliderLimit));
    assert_eq!(hit(&w, -63.0, -47.25), Some(old));
    assert_eq!(hit(&w, -61.0, -47.25), None);
    assert_eq!(hit(&w, 1.0, -47.25), None);
    // Возврат к одному прямоугольнику после пропущенной правки. Следующая
    // операция затрагивает только второй чанк, первый тоже занимает бюджет.
    levels.undo().unwrap().unwrap();
    walls.sync_active(&mut w, &levels).unwrap();
    let old = hit(&w, -63.0, -47.25).unwrap();
    paint(&mut levels, [32, 0], WALL);
    assert_eq!(walls.sync_active(&mut w, &levels), Err(ColliderLimit));
    for (id, grid, origin, error) in [
        ("area", [67, 1], [0.0; 2], CellLimit),
        ("chunks", [65, 1], [0.0; 2], ChunkLimit),
        ("bounds", [1; 2], [1_048_576.0, 0.0], InvalidBounds),
    ] {
        levels.insert(level(id, grid, [1.0; 2], origin)).unwrap();
        levels.activate(id).unwrap();
        assert_eq!(walls.sync_active(&mut w, &levels), Err(error));
        assert_eq!(walls.level_id(), Some("a"));
        assert_eq!(hit(&w, -63.0, -47.25), Some(old));
    }
    levels
        .insert(level(
            "precision",
            [2, 1],
            [0.0625, 1.0],
            [1_000_000.0, 0.0],
        ))
        .unwrap();
    levels.activate("precision").unwrap();
    assert_eq!(walls.sync_active(&mut w, &levels), Err(InvalidBounds));
    assert_eq!(hit(&w, -63.0, -47.25), Some(old));
    walls.release(&mut w).unwrap();

    for (max_edit_cells, max_dirty_chunks, error) in [(1, 2, EditLimit), (2, 1, DirtyChunkLimit)] {
        let mut levels = selected([33, 2]);
        let mut walls = TileRapier2d::new(TileRapierLimits2d {
            max_edit_cells,
            max_dirty_chunks,
            ..Default::default()
        });
        walls.sync_active(&mut w, &levels).unwrap();
        let mut edit = levels.edit().unwrap();
        edit.fill_rect([31, 0, 2, 1], WALL).unwrap();
        edit.commit().unwrap();
        assert_eq!(walls.sync_active(&mut w, &levels), Err(error));
        assert_eq!(w.body_count(), 0);
        walls.rebuild_active(&mut w, &levels).unwrap();
        assert_eq!(w.collider_count(), 2);
        walls.release(&mut w).unwrap();
    }
}

#[test]
fn repeated_edits_without_a_step_reuse_slots_and_keep_the_final_wall() {
    let mut levels = selected([33, 1]);
    let mut w = world();
    let mut walls = TileRapier2d::default();
    walls.sync_active(&mut w, &levels).unwrap();
    paint(&mut levels, [32, 0], WALL);
    walls.sync_active(&mut w, &levels).unwrap();
    for _ in 0..1024 {
        let undo = levels.undo().unwrap().unwrap();
        walls.apply_changes(&mut w, &levels, &undo).unwrap();
        assert_eq!((w.body_count(), w.collider_count()), (0, 0));
        assert!(hit(&w, 1.0, -47.25).is_none());
        let redo = levels.redo().unwrap().unwrap();
        walls.apply_changes(&mut w, &levels, &redo).unwrap();
        assert_eq!((w.body_count(), w.collider_count()), (1, 1));
        assert_eq!(hit(&w, 1.0, -47.25).unwrap().index(), 0);
    }
    let last = hit(&w, 1.0, -47.25).unwrap();
    w.step(None).unwrap();
    assert_eq!(hit(&w, 1.0, -47.25), Some(last));
    assert_eq!(w.body_count(), 1);
}

#[test]
#[ignore = "две заливки на пределе бюджета редактирования"]
fn large_fill_counts_each_chunk_once_and_visual_edits_skip_geometry() {
    let mut levels = TileLevels2d::default();
    levels
        .insert(level("a", [512; 2], [1.0; 2], [-256.0; 2]))
        .unwrap();
    levels.activate("a").unwrap();
    let mut w = world();
    let mut walls = TileRapier2d::new(TileRapierLimits2d {
        max_dirty_chunks: 256,
        max_colliders: 256,
        ..Default::default()
    });
    walls.sync_active(&mut w, &levels).unwrap();
    let mut edit = levels.edit().unwrap();
    edit.fill_rect([0, 0, 512, 512], WALL).unwrap();
    edit.commit().unwrap();
    let fill = walls.sync_active(&mut w, &levels).unwrap();
    assert_eq!(
        (fill.examined_changes, fill.scanned_cells),
        (262_144, 262_144)
    );
    assert_eq!((fill.updated_chunks, fill.inserted_colliders), (256, 256));
    let corner = hit(&w, 255.5, 255.5).unwrap();
    let mut edit = levels.edit().unwrap();
    edit.fill_rect([0, 0, 512, 512], TileStamp2d::filled(0, true))
        .unwrap();
    edit.commit().unwrap();
    let visual = walls.sync_active(&mut w, &levels).unwrap();
    assert_eq!(
        visual,
        TileRapierSync2d {
            examined_changes: 262_144,
            ..Default::default()
        }
    );
    assert_eq!(hit(&w, 255.5, 255.5), Some(corner));
    paint(&mut levels, [0, 0], EMPTY);
    assert_eq!(
        walls.sync_active(&mut w, &levels),
        Err(TileRapierError2d::ColliderLimit)
    );
    assert!(hit(&w, -255.5, -255.5).is_some());
}

#[test]
#[ignore = "262144 вставки до одного шага Rapier"]
fn checkerboard_saturates_the_real_queue_and_retries_the_same_change() {
    let mut levels = selected([32; 2]);
    let mut w = world();
    let mut walls = TileRapier2d::default();
    let checkerboard = |levels: &mut TileLevels2d, parity| {
        let mut edit = levels.edit().unwrap();
        for y in 0..32 {
            for x in 0..32 {
                edit.paint([x, y], if (x + y) % 2 == parity { WALL } else { EMPTY })
                    .unwrap();
            }
        }
        edit.commit().unwrap()
    };
    checkerboard(&mut levels, 0);
    walls.sync_active(&mut w, &levels).unwrap();
    let inverse = checkerboard(&mut levels, 1);
    walls.apply_changes(&mut w, &levels, &inverse).unwrap();
    let batches = 2 * RapierFixedChunks2d::MAX_COLLIDERS / 512;
    for i in 2..batches {
        let delta = if i % 2 == 0 {
            levels.undo()
        } else {
            levels.redo()
        }
        .unwrap()
        .unwrap();
        let patch = walls.apply_changes(&mut w, &levels, &delta).unwrap();
        assert_eq!(
            (patch.removed_colliders, patch.inserted_colliders),
            (512, 512)
        );
        assert_eq!((w.body_count(), w.collider_count()), (1, 512));
    }
    let last = hit(&w, -61.0, -47.25).unwrap();
    let delta = levels.undo().unwrap().unwrap();
    assert_eq!(
        walls.apply_changes(&mut w, &levels, &delta),
        Err(TileRapierError2d::Physics(RapierFixedError2d::StepRequired))
    );
    assert_eq!(hit(&w, -61.0, -47.25), Some(last));
    w.step(None).unwrap();
    walls.apply_changes(&mut w, &levels, &delta).unwrap();
    assert_eq!(hit(&w, -61.0, -47.25), None);
    assert!(hit(&w, -63.0, -47.25).is_some());
    walls.release(&mut w).unwrap();
    w.step(None).unwrap();
    assert_eq!((w.body_count(), w.collider_count()), (0, 0));
}

// Независимый эталон. Обычная выборка ECS без кэша и по одному AABB на клетку.
fn compare_grid(level: &TileLevel2d, w: &RapierDynamicsWorld2d) {
    let mut ecs = World::new();
    ecs.spawn((level.map.clone(), level.collision.clone()));
    let cells = extract_tile_collisions_2d(&mut ecs, Default::default()).unwrap();
    let boxes = build_tile_static_colliders_2d(&cells, Default::default()).unwrap();
    let map = &level.map;
    let [width, height] = map.grid;
    let [sx, sy] = map.tile_size;
    let [ox, oy] = map.position;
    for y in 0..height {
        for x in 0..width {
            let at = hit(w, ox + (x as f32 + 0.5) * sx, oy + (y as f32 + 0.5) * sy);
            assert_eq!(
                at.is_some(),
                level.cell([x, y]).unwrap().solid,
                "cell {x},{y}"
            );
        }
    }

    let compare = |origin: Vec2, dir: Vec2| {
        let ray = Ray2d::new(origin, dir).unwrap();
        let expected = boxes
            .iter()
            .filter_map(|b| {
                let rect = b.collider();
                raycast_aabb_2d(ray, rect.center(), rect.aabb(), 512.0)
                    .unwrap()
                    .map(|h| h.distance)
            })
            .min_by(f32::total_cmp);
        let actual = w
            .raycast(ray, 512.0, 4096, CollisionGroups2d::all(), None, false)
            .unwrap()
            .map(|(_, distance, _)| distance);
        match (expected, actual) {
            (Some(a), Some(b)) => assert!((a - b).abs() < 0.0001, "{ray:?} {a} vs {b}"),
            pair => assert_eq!(pair, (None, None), "{ray:?}"),
        }
    };
    for y in 0..height {
        let mid = oy + (y as f32 + 0.5) * sy;
        compare(Vec2::new(ox - 1.0, mid), Vec2::new(1.0, 0.0));
        compare(
            Vec2::new(ox + width as f32 * sx + 1.0, mid),
            Vec2::new(-1.0, 0.0),
        );
    }
    for x in 0..width {
        let mid = ox + (x as f32 + 0.5) * sx;
        compare(Vec2::new(mid, oy - 1.0), Vec2::new(0.0, 1.0));
        compare(
            Vec2::new(mid, oy + height as f32 * sy + 1.0),
            Vec2::new(0.0, -1.0),
        );
    }
}

#[test]
fn generated_collision_only_maps_match_unmerged_ecs_rectangles_across_edits() {
    let mut w = world();
    let mut walls = TileRapier2d::default();
    for (grid, size) in [
        ([1, 35], [0.3, 0.7]),
        ([32, 32], [1.25, 2.5]),
        ([65, 37], [2.5, 0.75]),
        ([43, 33], [0.1, 1.3]),
    ] {
        let mut levels = TileLevels2d::default();
        let mut map = level("a", grid, size, [-43.25, -25.5]);
        map.map.parallax_factor = [0.0, 0.5];
        levels.insert(map).unwrap();
        levels.activate("a").unwrap();
        let mut state = 17_u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state
        };
        let mut edit = levels.edit().unwrap();
        for y in 0..grid[1] {
            for x in 0..grid[0] {
                if next() % 5 < 3 {
                    edit.paint([x, y], WALL).unwrap();
                }
            }
        }
        edit.commit().unwrap();
        walls.sync_active(&mut w, &levels).unwrap();
        compare_grid(levels.active().unwrap(), &w);
        for _ in 0..3 {
            let mut edit = levels.edit().unwrap();
            for _ in 0..15 {
                let cell = [next() % grid[0], next() % grid[1]];
                edit.paint(cell, if next() % 2 == 0 { WALL } else { EMPTY })
                    .unwrap();
            }
            let change = edit.commit().unwrap();
            walls.apply_changes(&mut w, &levels, &change).unwrap();
            compare_grid(levels.active().unwrap(), &w);
            w.step(None).unwrap();
        }
        compare_grid(levels.active().unwrap(), &w);
    }
}
