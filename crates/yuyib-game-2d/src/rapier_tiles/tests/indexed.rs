use super::*;
use crate::TileCacheLimits2d;

fn cached(rooms: usize) -> TileQueryCache2d {
    TileQueryCache2d::retaining(TileCacheLimits2d::default(), rooms)
}

fn floors() -> TileLevels2d {
    let mut levels = selected([65, 34]);
    levels
        .insert(level("b", [65, 34], [2.0, 1.5], [-64.0, -48.0]))
        .unwrap();
    for (name, x) in [("b", 33), ("a", 32)] {
        levels.activate(name).unwrap();
        let mut edit = levels.edit().unwrap();
        edit.paint([31, 31], WALL).unwrap();
        edit.paint([x, 32], WALL).unwrap();
        edit.paint([64, 33], WALL).unwrap();
        edit.commit().unwrap();
    }
    levels
}

#[test]
fn returning_to_a_floor_only_replaces_bodies_with_different_masks() {
    let mut levels = floors();
    let mut cache = cached(6);
    let mut walls = TileRapier2d::default();
    let mut w = world();
    cache.sync_active(&levels).unwrap();
    let first = walls.sync_indexed(&mut w, &levels, &cache).unwrap();
    assert!(first.rebuilt);
    assert_eq!((first.updated_chunks, first.scanned_cells), (6, 0));
    let common = hit(&w, -1.0, -0.75).unwrap();
    let edge = hit(&w, 65.0, 2.25).unwrap();
    let old = hit(&w, 1.0, 0.75).unwrap();
    for name in ["b", "a", "b", "a"] {
        levels.activate(name).unwrap();
        cache.sync_active(&levels).unwrap();
        let report = walls.sync_indexed(&mut w, &levels, &cache).unwrap();
        assert_eq!(
            report,
            TileRapierSync2d {
                updated_chunks: 1,
                removed_colliders: 1,
                inserted_colliders: 1,
                ..TileRapierSync2d::default()
            }
        );
        assert_eq!(w.translation(old), None);
        assert_eq!(walls.level_id(), Some(name));
        assert_eq!(hit(&w, -1.0, -0.75), Some(common));
        assert_eq!(hit(&w, 65.0, 2.25), Some(edge));
        compare_grid(levels.active().unwrap(), &w);
        assert_eq!(
            walls.sync_active(&mut w, &levels).unwrap(),
            TileRapierSync2d::default()
        );
        w.step(None).unwrap();
    }
    assert_eq!((cache.stats().rebuilds, cache.retained_chunks()), (2, 6));
    paint(&mut levels, [64, 33], EMPTY);
    for action in 0..3 {
        if action == 1 {
            levels.undo().unwrap().unwrap();
        }
        if action == 2 {
            levels.redo().unwrap().unwrap();
        }
        cache.sync_active(&levels).unwrap();
        let report = walls.sync_indexed(&mut w, &levels, &cache).unwrap();
        assert_eq!(
            (
                report.examined_changes,
                report.updated_chunks,
                report.scanned_cells
            ),
            (1, 1, 0)
        );
        assert_eq!(hit(&w, -1.0, -0.75), Some(common));
        compare_grid(levels.active().unwrap(), &w);
    }
    assert_eq!(cache.stats().patched_cells, 3);
    walls.release(&mut w).unwrap();
    assert_eq!((w.body_count(), w.collider_count()), (0, 0));
}

#[test]
fn placement_changes_force_new_geometry_even_for_shared_cell_versions() {
    let mut levels = floors();
    let a = levels.active().unwrap();
    let moved = TileLevel2d {
        id: "moved".into(),
        name: "moved".into(),
        map: a.map.clone().with_position([12.0, 20.0]),
        collision: a.collision.clone(),
    };
    let mut reshaped = level("reshaped", [34, 65], [2.0, 1.5], [-64.0, -48.0]);
    reshaped.collision = a.collision.clone();
    let mut scaled = level("scaled", [65, 34], [1.0, 0.5], [-64.0, -48.0]);
    scaled.collision = a.collision.clone();
    for floor in [moved, reshaped, scaled] {
        levels.insert(floor).unwrap();
    }
    let mut cache = cached(18);
    let mut walls = TileRapier2d::default();
    let mut w = world();
    for name in ["a", "moved", "a", "reshaped", "a", "scaled", "a"] {
        levels.activate(name).unwrap();
        cache.sync_active(&levels).unwrap();
        let report = walls.sync_indexed(&mut w, &levels, &cache).unwrap();
        assert!(report.rebuilt);
        assert_eq!(report.scanned_cells, 0);
        compare_grid(levels.active().unwrap(), &w);
    }
    assert_eq!(cache.stats().rebuilds, 3);
}

#[test]
fn missing_masks_foreign_world_and_differences_over_budget_leave_the_old_bodies_live() {
    let mut levels = floors();
    let mut cache = cached(6);
    let mut w = world();
    let mut walls = TileRapier2d::new(TileRapierLimits2d {
        max_dirty_chunks: 0,
        ..TileRapierLimits2d::default()
    });
    walls.sync_active(&mut w, &levels).unwrap();
    let old = hit(&w, 1.0, 0.75).unwrap();
    cache.sync_active(&levels).unwrap();
    levels.activate("b").unwrap();
    assert_eq!(
        walls.sync_indexed(&mut w, &levels, &cache),
        Err(TileRapierError2d::StaleChanges)
    );
    cache.sync_active(&levels).unwrap();
    assert_eq!(
        walls.sync_indexed(&mut world(), &levels, &cache),
        Err(TileRapierError2d::Physics(RapierFixedError2d::WrongWorld))
    );
    assert_eq!(
        walls.sync_indexed(&mut w, &levels, &cache),
        Err(TileRapierError2d::DirtyChunkLimit)
    );
    assert_eq!(walls.level_id(), Some("a"));
    assert_eq!(hit(&w, 1.0, 0.75), Some(old));
    assert!(walls.rebuild_active(&mut w, &levels).unwrap().rebuilt);
    paint(&mut levels, [33, 32], EMPTY);
    assert_eq!(
        walls.sync_indexed(&mut w, &levels, &cache),
        Err(TileRapierError2d::StaleChanges)
    );
    assert!(hit(&w, 3.0, 0.75).is_some());
    cache.sync_active(&levels).unwrap();
    assert_eq!(
        walls.sync_indexed(&mut w, &levels, &cache),
        Err(TileRapierError2d::DirtyChunkLimit)
    );
    assert!(hit(&w, 3.0, 0.75).is_some());
}

#[test]
fn a_miss_replaces_the_table_from_masks_and_never_uses_an_unrelated_floor() {
    let mut levels = floors();
    let mut cache = cached(5);
    let mut w = world();
    let mut walls = TileRapier2d::default();
    for name in ["a", "b", "a"] {
        levels.activate(name).unwrap();
        cache.sync_active(&levels).unwrap();
        assert_eq!(cache.retained_chunks(), 0);
        let report = walls.sync_indexed(&mut w, &levels, &cache).unwrap();
        assert!(report.rebuilt);
        assert_eq!(report.scanned_cells, 0);
        compare_grid(levels.active().unwrap(), &w);
    }
    let replacement = selected([65, 34]);
    assert_eq!(
        walls.sync_indexed(&mut w, &replacement, &cache),
        Err(TileRapierError2d::StaleChanges)
    );
    cache.sync_active(&replacement).unwrap();
    walls.sync_indexed(&mut w, &replacement, &cache).unwrap();
    assert_eq!(w.body_count(), 0);
}
