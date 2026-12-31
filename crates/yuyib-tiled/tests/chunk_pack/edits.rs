//! Only cooked data is needed for runtime edit tests.

mod persistence;
mod replay;
mod scale;
#[cfg(feature = "source-import")]
mod source;

use super::{ATLAS_PACK, BOTH, ChunkLimits, ChunkMap, LEFT, Meter, PACK, PAGE, RIGHT, TiledRegion};
use crate::atlases::{MULTI, VIEW};
use std::{cell::Cell, io::Cursor};
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_game_2d::{TileFlip2d, TileNavGrid2d};
use yuyib_tiled::cook::chunks::edits::{
    ChunkEdit::{self, Erase, Paint, ResetSolid, ResetTile, Solid},
    ChunkEditError as Error, ChunkEditLimits as Limits, ChunkEdits, MAX_EDIT_BATCH, MAX_EDITS,
};

const H: TileFlip2d = TileFlip2d {
    horizontal: true,
    vertical: false,
    diagonal: false,
};
const CELL: [i32; 2] = [-2, -1];
const GATE: [i32; 2] = [-1, -1];
const PAINT: ChunkEdit = Paint {
    layer: 0,
    cell: CELL,
    region: 1,
    flip: H,
};
const ERASE: ChunkEdit = Erase {
    layer: 0,
    cell: CELL,
};
const UNDO: ChunkEdit = ResetTile {
    layer: 0,
    cell: CELL,
};
const OPEN: ChunkEdit = Solid {
    cell: GATE,
    solid: false,
};

fn map(pack: &'static [u8]) -> ChunkMap<Cursor<&'static [u8]>> {
    ChunkMap::open(Cursor::new(pack)).unwrap()
}

fn overlay(pack: &'static [u8]) -> ChunkEdits {
    map(pack).edits(Limits::default()).unwrap()
}

#[test]
fn hits_evictions_and_empty_pages_never_replace_cached_bytes_with_edits() {
    let count = Cell::new(0);
    let cutoff = Cell::new(u64::MAX);
    let mut reader = ChunkMap::open_with_limits(
        Meter {
            source: Cursor::new(PACK),
            read: &count,
            fail_at: &cutoff,
        },
        ChunkLimits {
            cache_bytes: PAGE,
            ..ChunkLimits::default()
        },
    )
    .unwrap();
    let mut edits = reader.edits(Limits::default()).unwrap();
    let mut view = reader.load_editable(LEFT).unwrap();
    assert!(view.request().is_none());
    let original = view.frame().map.clone();
    count.set(0);
    cutoff.set(0);
    edits.apply_batch(&[PAINT, OPEN]).unwrap();
    assert_eq!(view.apply(&edits).unwrap(), 2);
    assert_eq!(view.frame().map.cells(), [Some(1), None]);
    assert_eq!(view.frame().map.flips()[0], H);
    assert_eq!(view.frame().map.solid(), [false, false]);
    assert_eq!(view.frame().map.object_layers(), original.object_layers());
    assert_eq!(
        view.frame().map.tile_animations(),
        original.tile_animations()
    );
    let mut hit = reader.load_editable(LEFT).unwrap();
    assert_eq!(hit.frame().stats.cache_hits, 1);
    assert_eq!(hit.frame().map, original);
    hit.apply(&edits).unwrap();
    assert_eq!(hit.frame().map, view.frame().map);
    assert_eq!(count.get(), 0);

    cutoff.set(u64::MAX);
    let mut right = reader.load_editable(RIGHT).unwrap();
    assert_eq!(right.frame().stats.evictions, 1);
    assert_eq!(right.apply(&edits).unwrap(), 0);
    let mut back = reader
        .load_camera_editable([-8., -4.], [16., 8.], [8.; 2])
        .unwrap();
    assert_eq!(back.frame().stats.read_bytes, PAGE);
    assert_eq!(back.apply(&edits).unwrap(), 2);
    assert_eq!(back.frame().map, view.frame().map);
    assert_eq!(count.replace(0), 2 * PAGE);
    assert_eq!(reader.cache_bytes(), PAGE);
    assert_eq!(reader.load(LEFT).unwrap().map, original);

    let cell = [-1_000_000_000, 1_000_000_000];
    edits
        .apply_batch(&[
            Paint {
                layer: 0,
                cell,
                region: 0,
                flip: H,
            },
            Solid { cell, solid: true },
        ])
        .unwrap();
    let mut empty = reader
        .load_editable(TiledRegion::new(cell, [1, 1]))
        .unwrap();
    assert_eq!(empty.frame().stats.active_chunks, 0);
    assert_eq!(empty.apply(&edits).unwrap(), 2);
    assert_eq!(empty.frame().map.cells(), [Some(0)]);
    assert_eq!(empty.frame().map.solid(), [true]);
    assert_eq!(count.get(), 0);
    empty.restore_source();
    assert_eq!(empty.frame().map.cells(), [None]);
    assert_eq!(empty.frame().map.solid(), [false]);
    assert_eq!(reader.chunk_count(), 2);
    reader.verify_all().unwrap();
}

#[test]
fn erase_and_reset_restore_source_flips_and_navigation_independently() {
    let mut reader = map(ATLAS_PACK);
    let mut edits = reader.edits(Limits::default()).unwrap();
    let mut view = reader.load_editable(BOTH).unwrap();
    let original = view.frame().map.clone();
    let mut textures = Assets::new();
    let texture = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    let route = |window: &yuyib_tiled::ImportedTiledMap| {
        let bound = window.clone().bind_texture(texture).unwrap();
        TileNavGrid2d::from_collision(bound.tile_map().grid(), bound.collision())
            .unwrap()
            .find_path([0, 0], [2, 0])
            .is_some()
    };
    assert!(!route(&original));
    edits.apply_batch(&[ERASE]).unwrap();
    view.apply(&edits).unwrap();
    assert_eq!(view.frame().map.cells()[0], None);
    assert_eq!(view.frame().map.flips()[0], TileFlip2d::NONE);
    assert!(!route(&view.frame().map));
    edits.apply_batch(&[OPEN]).unwrap();
    assert_eq!(view.apply(&edits).unwrap(), 2);
    assert!(route(&view.frame().map));
    edits.apply_batch(&[UNDO]).unwrap();
    assert_eq!(view.apply(&edits).unwrap(), 1);
    assert_eq!(view.frame().map.flips(), original.flips());
    assert!(route(&view.frame().map));
    edits.apply_batch(&[ResetSolid { cell: GATE }]).unwrap();
    assert_eq!(view.apply(&edits).unwrap(), 0);
    assert_eq!(view.frame().map, original);
    assert!(edits.is_empty());
    edits.apply_batch(&[PAINT, OPEN]).unwrap();
    view.apply(&edits).unwrap();
    edits.clear();
    view.apply(&edits).unwrap();
    assert_eq!(view.into_frame().map, original);
}

#[test]
fn signed_extremes_sparse_rows_and_half_open_edges_keep_world_coordinates() {
    let mut reader = map(MULTI);
    let mut edits = reader.edits(Limits::default()).unwrap();
    for x in [i32::MIN, -2, 1, i32::MAX - 2] {
        for y in [i32::MIN, -1, 2, i32::MAX - 2] {
            let paint = |cell| Paint {
                layer: 0,
                cell,
                region: 3,
                flip: H,
            };
            edits.clear();
            let mut batch = vec![
                paint([x, y]),
                paint([x + 2, y + 2]),
                Solid {
                    cell: [x + 2, y],
                    solid: true,
                },
            ];
            for other in [x.checked_sub(1), x.checked_add(3)].into_iter().flatten() {
                batch.push(paint([other, y]));
            }
            for other in [y.checked_sub(1), y.checked_add(3)].into_iter().flatten() {
                batch.push(paint([x, other]));
            }
            edits.apply_batch(&batch).unwrap();
            let mut frame = reader
                .load_editable(TiledRegion::new([x, y], [3; 2]))
                .unwrap();
            let original = frame.frame().map.clone();
            assert_eq!(frame.apply(&edits).unwrap(), 3);
            assert_eq!(frame.frame().map.cells()[0], Some(3));
            assert_eq!(frame.frame().map.cells()[8], Some(3));
            assert!(frame.frame().map.solid()[2]);
            frame.restore_source();
            assert_eq!(frame.frame().map, original);
        }
    }
}

#[test]
fn batches_are_atomic_at_capacity_even_when_new_cells_sort_before_resets() {
    let reader = map(PACK);
    let mut edits = reader
        .edits(Limits {
            max_edits: 2,
            max_batch: 3,
        })
        .unwrap();
    edits.apply_batch(&[PAINT, OPEN]).unwrap();
    let original = edits.encode().unwrap();
    let extra = Solid {
        cell: [i32::MIN; 2],
        solid: true,
    };
    for commands in [
        &[UNDO, ERASE][..],
        &[OPEN, ResetSolid { cell: GATE }],
        &[
            UNDO,
            Erase {
                layer: u32::MAX,
                cell: GATE,
            },
        ],
        &[
            UNDO,
            Paint {
                layer: 0,
                cell: GATE,
                region: u32::MAX,
                flip: H,
            },
        ],
        &[ERASE, extra],
        &[extra],
        &[OPEN; 4],
    ] {
        assert!(edits.apply_batch(commands).is_err());
        assert_eq!(edits.encode().unwrap(), original);
    }
    assert!(matches!(
        edits.apply_batch(&[PAINT, ERASE]),
        Err(Error::Duplicate {
            cell: CELL,
            layer: Some(0)
        })
    ));
    assert!(matches!(
        edits.apply_batch(&[OPEN, OPEN]),
        Err(Error::Duplicate {
            cell: GATE,
            layer: None
        })
    ));
    assert!(matches!(
        edits.apply_batch(&[extra]),
        Err(Error::Limit {
            field: "edits",
            actual: 3,
            limit: 2
        })
    ));
    assert!(matches!(
        edits.apply_batch(&[OPEN; 4]),
        Err(Error::Limit {
            field: "batch",
            actual: 4,
            limit: 3
        })
    ));
    edits.apply_batch(&[extra, UNDO]).unwrap();
    assert_eq!(edits.len(), 2);
    edits
        .apply_batch(&[
            ResetSolid {
                cell: [i32::MIN; 2],
            },
            PAINT,
        ])
        .unwrap();
    assert_eq!(edits.encode().unwrap(), original);
    edits.apply_batch(&[ERASE]).unwrap();
    edits.apply_batch(&[PAINT]).unwrap();
    edits
        .apply_batch(&[ResetTile {
            layer: 0,
            cell: GATE,
        }])
        .unwrap();
    assert_eq!(edits.encode().unwrap(), original);
}

#[test]
fn edits_keep_other_textures_in_original_tileset_order() {
    let mut reader = map(MULTI);
    let mut view = reader.load_editable(VIEW).unwrap();
    let mut edits = reader.edits(Limits::default()).unwrap();
    let pristine = view.frame().map.clone();
    let set = reader.take_atlases().unwrap();
    let mut textures = Assets::new();
    let tall = textures.insert(Texture::new(TextureSize::new(10, 19).unwrap()));
    let wide = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    let bindings = set.texture_bindings(&[tall, wide]).unwrap();
    edits
        .apply_batch(&[
            Paint {
                layer: 0,
                cell: CELL,
                region: 3,
                flip: H,
            },
            Erase {
                layer: 0,
                cell: GATE,
            },
        ])
        .unwrap();
    view.apply(&edits).unwrap();
    let edited = view.into_frame().map;
    assert_eq!(edited.solid(), pristine.solid());
    assert_eq!(&edited.cells()[2..], &pristine.cells()[2..]);
    assert_eq!(&edited.flips()[2..], &pristine.flips()[2..]);
    assert_eq!(edited.tilesets(), pristine.tilesets());
    assert_eq!(edited.cells()[0], Some(3));
    assert_eq!(edited.cells()[1], None);
    let bound = edited
        .bind_textures_with_world_tile_size(&bindings, [8.; 2])
        .unwrap();
    assert_eq!(bound.tile_map().regions()[3].texture(), tall);
    assert_eq!(bound.tile_map().regions()[1].texture(), wide);
}
