use std::sync::Arc;

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;

use super::*;
use crate::{
    TileChunkConfig2d, TileCollisionLimits, TileEditError2d, TileFlip2d, TileLevelError2d,
    TileMapComposer2d, TileQueryCache2d, TileStamp2d, TileViewport2d,
    extract_tile_collisions_in_2d, extract_tiles_chunked_2d,
};
use TileSaveError2d as Error;

const WALL: TileStamp2d = TileStamp2d::filled(1, true);
const EMPTY: TileStamp2d = TileStamp2d::empty();
const MIRROR: TileFlip2d = TileFlip2d {
    horizontal: true,
    ..TileFlip2d::NONE
};

fn atlas(assets: &mut Assets<Texture>) -> Vec<TextureRegion> {
    let size = TextureSize::new(16, 8).unwrap();
    let tile = TextureSize::new(8, 8).unwrap();
    let texture = assets.insert(Texture::new(size));
    [0, 8]
        .map(|x| TextureRegion::new(texture, size, PixelPoint { x, y: 0 }, tile).unwrap())
        .to_vec()
}

fn level(id: &str, regions: Vec<TextureRegion>) -> TileLevel2d {
    let (map, collision) = TileMapComposer2d::new([4, 2], [8.0; 2], regions)
        .unwrap()
        .build()
        .unwrap();
    TileLevel2d {
        id: id.into(),
        name: "Этаж".into(),
        map: map.with_position([-24.0, -8.0]),
        collision,
    }
}

fn pair(limits: TileSaveLimits2d) -> TileLevels2d {
    let mut levels = TileLevels2d::with_saves(3, Default::default(), limits);
    for id in ["a", "b"] {
        levels.insert(level(id, atlas(&mut Assets::new()))).unwrap();
    }
    levels.activate("a").unwrap();
    levels
}

fn paint(levels: &mut TileLevels2d, cell: [u32; 2], stamp: TileStamp2d) {
    let mut edit = levels.edit().unwrap();
    edit.paint(cell, stamp).unwrap();
    edit.commit().unwrap();
}

fn checkpoint() -> Vec<u8> {
    let mut levels = pair(Default::default());
    for id in ["a", "b"] {
        levels.activate(id).unwrap();
        paint(&mut levels, [0, 0], WALL);
        paint(&mut levels, [1, 1], WALL);
    }
    levels.save_edits().unwrap()
}

#[test]
fn empty_state_roundtrips_with_no_selection() {
    let mut levels = TileLevels2d::with_saves(3, Default::default(), Default::default());
    let bytes = levels.save_edits().unwrap();
    levels.restore_edits(&bytes).unwrap();
    assert_eq!(levels.save_edits().unwrap(), bytes);
    assert!(levels.active().is_none());
}

#[test]
fn reload_uses_new_textures_and_patches_the_warm_cache_on_the_selected_floor() {
    let mut assets = Assets::new();
    let regions = atlas(&mut assets);
    let mut source = TileLevels2d::with_saves(7, Default::default(), Default::default());
    for id in ["Этаж-2", "этаж-2"] {
        source.insert(level(id, regions.clone())).unwrap();
    }
    source.activate("Этаж-2").unwrap();
    let hidden = TileStamp2d {
        tile: None,
        solid: true,
    };
    paint(&mut source, [3, 1], hidden);
    source.set_visible("Этаж-2", false).unwrap();
    source.activate("этаж-2").unwrap();
    let mut edit = source.edit().unwrap();
    edit.set_flip([1, 0], MIRROR).unwrap();
    edit.paint_world([-12.0, -4.0], WALL).unwrap();
    assert_eq!(edit.flip([1, 0]), Some(MIRROR));
    edit.commit().unwrap();
    let saved = source.save_edits().unwrap();

    let fresh = atlas(&mut assets);
    assert_ne!(fresh[1].texture(), regions[1].texture());
    let mut target = TileLevels2d::with_saves(7, Default::default(), Default::default());
    for id in ["этаж-2", "Этаж-2"] {
        let mut room = level(id, fresh.clone());
        room.name = "Другое название".into();
        target.insert(room).unwrap();
    }
    target.activate("этаж-2").unwrap();
    let mut world = World::new();
    let id = world.spawn((target, TileQueryCache2d::default())).id();
    let view = TileViewport2d::new([-24.0, -8.0], [32.0, 16.0]).unwrap();
    let draw = |world: &mut World| {
        extract_tiles_chunked_2d(world, view, TileChunkConfig2d::default()).unwrap()
    };
    let walls = |world: &mut World| {
        extract_tile_collisions_in_2d(world, view, TileCollisionLimits::default()).unwrap()
    };
    assert_eq!(draw(&mut world).len(), 0);
    assert!(walls(&mut world).is_empty());
    {
        let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
        levels.restore_edits(&saved).unwrap();
        let active = levels.active().unwrap();
        assert_eq!(active.id, "этаж-2");
        assert_eq!(active.sample([-12.0, -4.0]).unwrap().stamp, WALL);
        assert_eq!(active.flip([1, 0]), Some(MIRROR));
        assert_eq!(levels.activate("Этаж-2"), Err(TileLevelError2d::Hidden));
        assert_eq!(levels.save_edits().unwrap(), saved);
    }
    let draws = draw(&mut world);
    assert_eq!(draws.len(), 1);
    assert_eq!(draws.draws()[0].region, fresh[1]);
    assert_eq!(draws.draws()[0].size, [-8.0, 8.0]);
    assert_eq!(walls(&mut world)[0].origin, [-16.0, -8.0]);
    let stats = world.get::<TileQueryCache2d>(id).unwrap().stats();
    assert_eq!((stats.rebuilds, stats.patched_cells), (1, 1));
    {
        let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
        levels.set_visible("Этаж-2", true).unwrap();
        levels.activate("Этаж-2").unwrap();
        assert_eq!(levels.active().unwrap().cell([3, 1]), Some(hidden));
    }
    assert_eq!(draw(&mut world).len(), 0);
    assert_eq!(walls(&mut world)[0].origin, [0.0, 0.0]);
    assert_eq!(
        world.get::<TileQueryCache2d>(id).unwrap().stats().rebuilds,
        2
    );
}

#[test]
fn all_flip_combinations_survive_brush_history_and_reload() {
    let mut original = pair(Default::default());
    let mut edit = original.edit().unwrap();
    for i in 0..8 {
        edit.set_flip([i % 4, i / 4], TileFlip2d::from_tiled_gid_flags(i << 29))
            .unwrap();
    }
    edit.flood_fill([0, 0], WALL).unwrap();
    let forward = edit.commit().unwrap();
    assert_eq!(forward.cells().len(), 8);
    let saved = original.save_edits().unwrap();
    let reverse = original.undo().unwrap().unwrap();
    for (a, b) in forward.oriented_cells().zip(reverse.oriented_cells()) {
        assert_eq!((a.1, a.2), (b.2, b.1));
    }
    assert!(
        original
            .active()
            .unwrap()
            .map
            .flips()
            .iter()
            .all(|f| !f.is_any())
    );
    original.redo().unwrap().unwrap();
    assert_eq!(original.save_edits().unwrap(), saved);
    let mut target = pair(Default::default());
    target.restore_edits(&saved).unwrap();
    for i in 0..8 {
        assert_eq!(
            target.active().unwrap().flip([i % 4, i / 4]),
            Some(TileFlip2d::from_tiled_gid_flags(i << 29))
        );
    }
    let mut edit = target.edit().unwrap();
    edit.set_flip([0, 0], MIRROR).unwrap();
    let only = edit.commit().unwrap();
    let (cell, before, after) = only.oriented_cells().next().unwrap();
    assert_eq!(
        (cell.before, cell.after, before, after),
        (WALL, WALL, TileFlip2d::NONE, MIRROR)
    );
    target.undo().unwrap();
    assert_eq!(target.save_edits().unwrap(), saved);
    let mut bad = target.edit().unwrap();
    bad.set_flip([0, 0], MIRROR).unwrap();
    assert_eq!(
        bad.set_flip([u32::MAX, 0], MIRROR),
        Err(TileEditError2d::OutOfBounds)
    );
    assert_eq!(bad.commit().unwrap_err(), TileEditError2d::OutOfBounds);
    assert_eq!(target.save_edits().unwrap(), saved);
    assert!(target.redo().unwrap().is_some());
}

#[test]
fn stored_differences_outlive_undo_and_loading_replaces_later_edits() {
    let edit_limits = TileEditLimits2d {
        max_history_steps: 1,
        max_history_cells: 1,
        ..Default::default()
    };
    let mut source = TileLevels2d::with_saves(3, edit_limits, Default::default());
    for id in ["a", "b"] {
        source.insert(level(id, atlas(&mut Assets::new()))).unwrap();
    }
    let blank = source.save_edits().unwrap();
    source.activate("a").unwrap();
    for x in 0..4 {
        paint(&mut source, [x, 0], WALL);
    }
    source.undo().unwrap().unwrap();
    assert!(source.undo().unwrap().is_none());
    source.set_visible("a", false).unwrap();
    assert!(source.active().is_none());
    let saved = source.save_edits().unwrap();
    assert_eq!(saved.len(), blank.len() + 3 * 9);
    source.restore_edits(&saved).unwrap();
    source.set_visible("a", true).unwrap();
    source.activate("a").unwrap();
    assert!(source.redo().unwrap().is_none());

    let mut target = pair(Default::default());
    paint(&mut target, [1, 0], TileStamp2d::filled(0, false));
    paint(&mut target, [3, 0], WALL);
    target.activate("b").unwrap();
    paint(&mut target, [3, 1], WALL);
    paint(&mut target, [2, 1], WALL);
    target.undo().unwrap();
    target.restore_edits(&saved).unwrap();
    assert!(target.active().is_none());
    assert_eq!(target.save_edits().unwrap(), saved);
    assert_eq!(target.get("b").unwrap().cell([3, 1]), Some(EMPTY));
    assert_eq!(target.get("a").unwrap().cell([3, 0]), Some(EMPTY));
    for x in 0..3 {
        assert_eq!(target.get("a").unwrap().cell([x, 0]), Some(WALL));
    }
    target.set_visible("a", true).unwrap();
    for id in ["a", "b"] {
        target.activate(id).unwrap();
        assert!(target.undo().unwrap().is_none());
        assert!(target.redo().unwrap().is_none());
    }
    target.restore_edits(&blank).unwrap();
    assert_eq!(target.save_edits().unwrap(), blank);
    assert_eq!(target.get("a").unwrap().cell([1, 0]), Some(EMPTY));
}

#[test]
fn restoring_refuses_modified_sources_even_outside_changed_cells() {
    let saved = checkpoint();
    for kind in 0..8 {
        let mut target = TileLevels2d::with_saves(3, Default::default(), Default::default());
        let regions = atlas(&mut Assets::new());
        target.insert(level("a", regions.clone())).unwrap();
        let mut other = level("b", regions);
        match kind {
            0 => other.map.position[0] += 1.0,
            1 => other.map.tile_size[1] = 4.0,
            2 => other.map.regions.reverse(),
            3 => other.map.tiles[7] = Some(0),
            4 => other.map.flips[7] = MIRROR,
            5 => other.collision.solid[7] = true,
            6 => other.map.grid = [2, 4],
            _ => other.map.parallax_factor[0] = 0.75,
        }
        target.insert(other).unwrap();
        target.activate("a").unwrap();
        let before = target.save_edits().unwrap();
        assert_eq!(target.restore_edits(&saved), Err(Error::SourceMismatch(1)));
        assert_eq!(target.save_edits().unwrap(), before);
        assert_eq!(target.active().unwrap().cell([0, 0]), Some(EMPTY));
    }
}

#[test]
fn malformed_second_floor_does_not_change_any_cell_history_choice_or_cache_version() {
    // v1. Два односимвольных ID и по две клетки с линейными индексами 0 и 5.
    let saved = checkpoint();
    assert_eq!(saved.len(), 100);
    assert_eq!(&saved[25..33], &0x162f_7854_f50b_09ac_u64.to_le_bytes());
    assert_eq!(&saved[92..100], &0x3114_3f4d_1edf_b703_u64.to_le_bytes());
    assert_eq!(&saved[..8], b"YTLV\x01\0\0\0");
    assert_eq!((saved[24], saved[60]), (b'a', b'b'));
    let mut target = pair(Default::default());
    paint(&mut target, [3, 0], WALL);
    paint(&mut target, [3, 1], WALL);
    target.undo().unwrap();
    let before = target.save_edits().unwrap();
    let version = Arc::clone(&target.active().unwrap().map.cell_version);
    let mut reject = |bytes: &[u8], error: Error| {
        assert_eq!(target.restore_edits(bytes), Err(error));
        assert_eq!(target.save_edits().unwrap(), before);
        let room = target.active().unwrap();
        assert!(Arc::ptr_eq(&version, &room.map.cell_version));
        assert!(Arc::ptr_eq(&version, &room.collision.cell_version));
        assert_eq!(room.cell([0, 0]), Some(EMPTY));
    };
    for end in 0..saved.len() {
        reject(&saved[..end], Error::Truncated);
    }
    let mut trailing = saved.clone();
    trailing.push(0);
    reject(&trailing, Error::TrailingBytes);
    for (offset, byte, expected) in [
        (0, 0, Error::BadMagic),
        (4, 2, Error::UnsupportedVersion(2)),
        (8, 4, Error::RevisionMismatch(4)),
        (16, 1, Error::LevelSetMismatch),
        (24, b'b', Error::OutOfOrder),
        (33, 3, Error::MultipleActive),
        (60, 0xff, Error::InvalidId),
        (60, b' ', Error::InvalidId),
        (60, b'a', Error::DuplicateId),
        (60, b'c', Error::LevelSetMismatch),
        (69, 2, Error::HiddenActive),
        (69, 4, Error::InvalidFlags),
        (70, 9, Error::TooManyCells(9)),
        (74, 6, Error::OutOfOrder),
        (83, 0, Error::DuplicateCell(0)),
        (83, 8, Error::InvalidCell(8)),
        (87, 32, Error::InvalidFlags),
        (87, 0, Error::InvalidFlags),
        (88, 2, Error::InvalidTile(2)),
        (87, 1, Error::Checksum),
        (99, saved[99] ^ 1, Error::Checksum),
    ] {
        let mut bytes = saved.clone();
        bytes[offset] = byte;
        reject(&bytes, expected);
    }
    let mut bytes = saved.clone();
    bytes[87..92].fill(0);
    reject(&bytes, Error::RedundantCell(5));
    for (offset, field, maximum) in [
        (16, "max_levels", 1024),
        (56, "max_id_bytes", 1024),
        (70, "max_edits_per_level", 262_144),
    ] {
        let mut bytes = saved.clone();
        bytes[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        reject(
            &bytes,
            Error::Limit {
                field,
                required: u32::MAX as usize,
                maximum,
            },
        );
    }
    let mut bytes = saved.clone();
    bytes[83..87].copy_from_slice(&u32::MAX.to_le_bytes());
    reject(&bytes, Error::InvalidCell(u32::MAX));
    target.redo().unwrap().unwrap();
    assert_eq!(target.active().unwrap().cell([3, 1]), Some(WALL));
    target.undo().unwrap().unwrap();
    target.undo().unwrap().unwrap();
    assert_eq!(target.active().unwrap().cell([3, 0]), Some(EMPTY));
}

#[test]
fn budgets_cover_registration_serialization_and_restore_before_any_write() {
    let mut untracked = TileLevels2d::default();
    assert_eq!(untracked.save_edits(), Err(Error::Disabled));
    assert_eq!(untracked.restore_edits(&[]), Err(Error::Disabled));
    let defaults = TileSaveLimits2d::default();
    for (limits, field, required, maximum) in [
        (
            TileSaveLimits2d {
                max_levels: 1,
                ..defaults
            },
            "max_levels",
            2,
            1,
        ),
        (
            TileSaveLimits2d {
                max_id_bytes: 1,
                ..defaults
            },
            "max_id_bytes",
            2,
            1,
        ),
        (
            TileSaveLimits2d {
                max_source_cells: 15,
                ..defaults
            },
            "max_source_cells",
            16,
            15,
        ),
        (
            TileSaveLimits2d {
                max_regions: 3,
                ..defaults
            },
            "max_regions",
            4,
            3,
        ),
    ] {
        let mut target = TileLevels2d::with_saves(3, Default::default(), limits);
        target
            .insert(level("a", atlas(&mut Assets::new())))
            .unwrap();
        let before = target.save_edits().unwrap();
        assert_eq!(
            target.insert(level("б", atlas(&mut Assets::new()))),
            Err(TileLevelError2d::Save(Error::Limit {
                field,
                required,
                maximum
            }))
        );
        assert_eq!(target.save_edits().unwrap(), before);
    }
    let saved = checkpoint();
    for (limits, field, required, maximum) in [
        (
            TileSaveLimits2d {
                max_bytes: 99,
                ..defaults
            },
            "max_bytes",
            100,
            99,
        ),
        (
            TileSaveLimits2d {
                max_edits_per_level: 1,
                ..defaults
            },
            "max_edits_per_level",
            2,
            1,
        ),
        (
            TileSaveLimits2d {
                max_restore_work: 4,
                ..defaults
            },
            "max_restore_work",
            5,
            4,
        ),
    ] {
        let mut target = pair(limits);
        paint(&mut target, [3, 0], WALL);
        let before = target.save_edits().unwrap();
        assert_eq!(
            target.restore_edits(&saved),
            Err(Error::Limit {
                field,
                required,
                maximum
            })
        );
        assert_eq!(target.save_edits().unwrap(), before);
        target.undo().unwrap().unwrap();
    }
    let mut exact = pair(TileSaveLimits2d {
        max_levels: 2,
        max_id_bytes: 1,
        max_source_cells: 16,
        max_regions: 4,
        max_edits_per_level: 2,
        max_restore_work: 4,
        max_bytes: saved.len(),
    });
    exact.restore_edits(&saved).unwrap();
    assert_eq!(exact.save_edits().unwrap(), saved);
    let tight = pair(TileSaveLimits2d {
        max_bytes: 63,
        ..defaults
    });
    assert_eq!(
        tight.save_edits(),
        Err(Error::Limit {
            field: "max_bytes",
            required: 64,
            maximum: 63
        })
    );
    let mut tiny = pair(TileSaveLimits2d {
        max_restore_work: 0,
        ..defaults
    });
    paint(&mut tiny, [0, 0], WALL);
    assert_eq!(
        tiny.save_edits(),
        Err(Error::Limit {
            field: "max_restore_work",
            required: 1,
            maximum: 0,
        })
    );
    tiny.undo().unwrap().unwrap();
    assert!(tiny.save_edits().is_ok());
}

#[test]
fn extreme_lengths_do_not_allocate_from_untrusted_counts() {
    let mut levels = pair(TileSaveLimits2d {
        max_levels: usize::MAX,
        max_edits_per_level: usize::MAX,
        max_id_bytes: usize::MAX,
        max_restore_work: usize::MAX,
        max_bytes: usize::MAX,
        ..Default::default()
    });
    let before = levels.save_edits().unwrap();
    for (offset, error) in [
        (16, Error::LevelSetMismatch),
        (20, Error::Truncated),
        (34, Error::TooManyCells(u32::MAX)),
    ] {
        let mut bytes = checkpoint();
        bytes[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(levels.restore_edits(&bytes), Err(error));
        assert_eq!(levels.save_edits().unwrap(), before);
    }
}

#[test]
fn one_cell_budget_is_charged_on_net_changes_and_preserves_redo() {
    let mut levels = pair(TileSaveLimits2d {
        max_edits_per_level: 1,
        ..Default::default()
    });
    let pristine = levels.save_edits().unwrap();
    paint(&mut levels, [3, 1], WALL);
    // В порядке строк сначала добавляется новая клетка, затем освобождается старая.
    let mut edit = levels.edit().unwrap();
    edit.paint([0, 0], WALL).unwrap();
    edit.paint([3, 1], EMPTY).unwrap();
    edit.commit().unwrap();
    let swapped = levels.save_edits().unwrap();
    levels.undo().unwrap().unwrap();
    let mut edit = levels.edit().unwrap();
    edit.set_flip([0, 0], MIRROR).unwrap();
    assert_eq!(edit.commit().unwrap_err(), TileEditError2d::SaveLimit);
    assert_eq!(
        levels.active().unwrap().flip([0, 0]),
        Some(TileFlip2d::NONE)
    );
    levels.redo().unwrap().unwrap();
    assert_eq!(levels.save_edits().unwrap(), swapped);
    paint(&mut levels, [0, 0], EMPTY);
    assert_eq!(levels.save_edits().unwrap(), pristine);
}

#[test]
fn hundreds_of_branches_match_full_grid_snapshots_after_each_restart() {
    let mut live = pair(Default::default());
    let mut restored = pair(Default::default());
    let mut state = 0x11ac_u32;
    let mut sample = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 16
    };
    for _ in 0..512 {
        let id = if sample() % 2 == 0 { "a" } else { "b" };
        live.set_visible(id, true).unwrap();
        live.activate(id).unwrap();
        match sample() % 9 {
            0 => {
                live.undo().unwrap();
            }
            1 => {
                live.redo().unwrap();
            }
            2 => {
                live.set_visible(id, false).unwrap();
            }
            _ => {
                let mut edit = live.edit().unwrap();
                for _ in 0..3 {
                    let cell = [sample() % 4, sample() % 2];
                    let stamp = match sample() % 4 {
                        0 => EMPTY,
                        1 => WALL,
                        2 => TileStamp2d::filled(0, false),
                        _ => TileStamp2d {
                            tile: None,
                            solid: true,
                        },
                    };
                    edit.paint(cell, stamp).unwrap();
                    edit.set_flip(cell, TileFlip2d::from_tiled_gid_flags(sample() << 29))
                        .unwrap();
                }
                edit.commit().unwrap();
            }
        }
        let bytes = live.save_edits().unwrap();
        restored.restore_edits(&bytes).unwrap();
        assert_eq!(restored.save_edits().unwrap(), bytes);
        assert_eq!(
            live.active().map(|l| &l.id),
            restored.active().map(|l| &l.id)
        );
        for id in ["a", "b"] {
            let a = live.get(id).unwrap();
            let b = restored.get(id).unwrap();
            assert_eq!(a.map, b.map);
            assert_eq!(a.collision, b.collision);
        }
    }
}

#[test]
#[ignore = "allocates two large maps and a full default edit budget"]
fn dense_save_at_the_default_edit_limit() {
    use std::time::Instant;

    let make = || {
        let (map, collision) =
            TileMapComposer2d::new([1024, 1024], [8.0; 2], atlas(&mut Assets::new()))
                .unwrap()
                .build()
                .unwrap();
        let mut levels = TileLevels2d::with_saves(3, Default::default(), Default::default());
        levels
            .insert(TileLevel2d {
                id: "dense".into(),
                name: "Этаж".into(),
                map: map.with_position([-4096.0; 2]),
                collision,
            })
            .unwrap();
        levels.activate("dense").unwrap();
        levels
    };
    let mut source = make();
    let empty = source.save_edits().unwrap();
    let mut edit = source.edit().unwrap();
    edit.fill_rect([256, 256, 512, 512], WALL).unwrap();
    edit.commit().unwrap();
    let mut over = source.edit().unwrap();
    over.paint([768, 256], WALL).unwrap();
    assert_eq!(over.commit().unwrap_err(), TileEditError2d::SaveLimit);
    let start = Instant::now();
    let saved = source.save_edits().unwrap();
    let encoded = start.elapsed();
    assert_eq!(saved.len(), empty.len() + 262_144 * 9);
    let mut target = make();
    let start = Instant::now();
    target.restore_edits(&saved).unwrap();
    let restored = start.elapsed();
    assert_eq!(source.active().unwrap().map, target.active().unwrap().map);
    assert_eq!(
        source.active().unwrap().collision,
        target.active().unwrap().collision
    );
    assert_eq!(target.save_edits().unwrap(), saved);
    target.restore_edits(&empty).unwrap();
    assert_eq!(target.save_edits().unwrap(), empty);
    assert_eq!(target.active().unwrap().cell([256, 256]), Some(EMPTY));
    println!(
        "262144 клетки, {} байт, запись {} мкс, загрузка {} мкс",
        saved.len(),
        encoded.as_micros(),
        restored.as_micros()
    );
}
