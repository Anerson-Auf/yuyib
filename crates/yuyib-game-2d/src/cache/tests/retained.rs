use super::*;

#[test]
fn cloned_floors_do_not_consume_the_original_index_on_the_first_edit() {
    let mut levels = selected([33, 1]);
    let mut other = levels.active().unwrap().clone();
    other.id = "b".into();
    levels.insert(other).unwrap();
    let mut world = World::new();
    let cache = TileQueryCache2d::retaining(TileCacheLimits2d::default(), 2);
    let id = world.spawn((levels, cache)).id();
    check_level(&mut world, 0, &[]);
    {
        let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
        levels.activate("b").unwrap();
        paint(&mut levels, [32, 0], WALL);
    }
    for _ in 0..3 {
        check_level(&mut world, 1, &[[32, 0]]);
        assert_eq!(
            world.get::<TileQueryCache2d>(id).unwrap().retained_chunks(),
            2
        );
        world
            .get_mut::<TileLevels2d>(id)
            .unwrap()
            .activate("a")
            .unwrap();
        check_level(&mut world, 0, &[]);
        world
            .get_mut::<TileLevels2d>(id)
            .unwrap()
            .activate("b")
            .unwrap();
    }
    let work = stats(&world, id);
    assert_eq!(
        (work.rebuilds, work.indexed_cells, work.patched_cells),
        (2, 66, 0)
    );
}

#[test]
fn returning_to_an_edited_floor_patches_the_saved_masks_once() {
    let mut levels = selected([65, 33]);
    levels.insert(level("b", [32, 1])).unwrap();
    let mut world = World::new();
    let cache = TileQueryCache2d::retaining(TileCacheLimits2d::default(), 6);
    let id = world.spawn((levels, cache)).id();
    check_level(&mut world, 0, &[]);
    let activate = |world: &mut World, name| {
        world
            .get_mut::<TileLevels2d>(id)
            .unwrap()
            .activate(name)
            .unwrap();
    };
    activate(&mut world, "b");
    paint(
        &mut world.get_mut::<TileLevels2d>(id).unwrap(),
        [0, 0],
        HIDDEN,
    );
    check_level(&mut world, 0, &[[0, 0]]);
    assert_eq!(
        world.get::<TileQueryCache2d>(id).unwrap().retained_chunks(),
        6
    );

    for i in 0..3 {
        activate(&mut world, "a");
        {
            let mut active = world.get_mut::<TileLevels2d>(id).unwrap();
            match i {
                0 => {
                    paint(&mut active, [64, 32], WALL);
                }
                1 => {
                    active.undo().unwrap().unwrap();
                }
                _ => {
                    active.redo().unwrap().unwrap();
                }
            }
        }
        if i == 1 {
            check_level(&mut world, 0, &[]);
        } else {
            check_level(&mut world, 1, &[[64, 32]]);
        }
        assert_eq!(
            world.get::<TileQueryCache2d>(id).unwrap().retained_chunks(),
            1
        );
        activate(&mut world, "b");
        check_level(&mut world, 0, &[[0, 0]]);
    }
    let report = stats(&world, id);
    assert_eq!(
        (report.rebuilds, report.indexed_cells, report.patched_cells),
        (2, 65 * 33 + 32, 3)
    );

    activate(&mut world, "a");
    {
        let mut active = world.get_mut::<TileLevels2d>(id).unwrap();
        paint(&mut active, [31, 31], HIDDEN);
        paint(&mut active, [64, 32], FLOOR);
    }
    check_level(&mut world, 1, &[[31, 31]]);
    assert_eq!(stats(&world, id).rebuilds, 3);
    *world.get_mut::<TileLevels2d>(id).unwrap() = selected([65, 33]);
    check_level(&mut world, 0, &[]);
    assert_eq!(stats(&world, id).rebuilds, 4);
}

#[test]
fn missing_multiple_edits_does_not_evict_a_different_floor() {
    let mut levels = selected([32, 1]);
    levels.insert(level("b", [32, 1])).unwrap();
    let mut cache = TileQueryCache2d::retaining(TileCacheLimits2d::default(), 1);
    for name in ["a", "b", "a"] {
        levels.activate(name).unwrap();
        cache.sync_active(&levels).unwrap();
    }
    paint(&mut levels, [0, 0], WALL);
    paint(&mut levels, [1, 0], FLOOR);
    cache.sync_active(&levels).unwrap();
    assert_eq!(cache.stats().rebuilds, 3);
    levels.activate("b").unwrap();
    cache.sync_active(&levels).unwrap();
    assert_eq!((cache.stats().rebuilds, cache.retained_chunks()), (3, 1));
}

#[test]
fn least_recent_floor_is_evicted_only_after_a_successful_build() {
    let mut levels = TileLevels2d::default();
    for id in ["a", "b", "c", "d"] {
        levels.insert(level(id, [2, 1])).unwrap();
    }
    levels.insert(level("wide", [65, 1])).unwrap();
    levels.insert(level("oversize", [66, 1])).unwrap();
    let mut cache = TileQueryCache2d::retaining(
        TileCacheLimits2d {
            max_cells: 65,
            ..TileCacheLimits2d::default()
        },
        2,
    );
    assert!(!cache.sync_active(&levels).unwrap());
    for name in ["a", "b", "c", "a"] {
        levels.activate(name).unwrap();
        assert!(cache.sync_active(&levels).unwrap());
    }
    assert_eq!((cache.stats().rebuilds, cache.retained_chunks()), (3, 2));
    levels.activate("oversize").unwrap();
    assert_eq!(
        cache.sync_active(&levels),
        Err(TileCacheError2d::CellLimit {
            required: 66,
            maximum: 65
        })
    );
    assert_eq!((cache.stats().rebuilds, cache.retained_chunks()), (3, 2));
    for (name, builds) in [
        ("d", 4),
        ("c", 4),
        ("a", 4),
        ("b", 5),
        ("wide", 6),
        ("b", 6),
    ] {
        levels.activate(name).unwrap();
        assert!(cache.sync_active(&levels).unwrap());
        assert_eq!(cache.stats().rebuilds, builds, "{name}");
        assert!(cache.retained_chunks() <= 2);
    }
    assert_eq!(cache.retained_chunks(), 1);
    let a = levels.get("a").unwrap();
    cache.rebuild(&a.map, Some(&a.collision)).unwrap();
    assert_eq!(cache.retained_chunks(), 1);
}

#[test]
fn retaining_caps_entries_and_zero_matches_the_default() {
    let mut levels = TileLevels2d::default();
    let mut none = TileQueryCache2d::retaining(TileCacheLimits2d::default(), 0);
    let mut many = TileQueryCache2d::retaining(TileCacheLimits2d::default(), usize::MAX);
    for i in 0..18 {
        let name = i.to_string();
        levels.insert(level(&name, [1, 1])).unwrap();
        levels.activate(&name).unwrap();
        none.sync_active(&levels).unwrap();
        many.sync_active(&levels).unwrap();
    }
    assert_eq!((none.retained_chunks(), many.retained_chunks()), (0, 16));
    for name in ["1", "0"] {
        levels.activate(name).unwrap();
        none.sync_active(&levels).unwrap();
        many.sync_active(&levels).unwrap();
    }
    assert_eq!((none.stats().rebuilds, many.stats().rebuilds), (20, 19));
}
