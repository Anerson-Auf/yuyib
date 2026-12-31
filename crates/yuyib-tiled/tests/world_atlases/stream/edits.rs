use super::*;
use yuyib_assets::content_hash_blake3;
use yuyib_game_2d::TileFlip2d;
use yuyib_tiled::cook::world::LoadedLdtkLevels2d;
use yuyib_tiled::cook::world::stream::{
    LdtkWorldEdits, LevelEdit,
    LevelEdit::{Erase, Paint, ResetSolid, ResetTile, Solid},
    WorldEditError, WorldEditLimits,
};

pub(super) fn lower_commands() -> [LevelEdit; 4] {
    [
        Paint {
            layer: 0,
            cell: [0, 0],
            region: 0,
            flip: TileFlip2d::from_tiled_gid_flags(0x6000_0000),
        },
        Solid {
            cell: [1, 0],
            solid: false,
        },
        Solid {
            cell: [2, 0],
            solid: false,
        },
        Erase {
            layer: 0,
            cell: [3, 2],
        },
    ]
}

pub(super) fn route(active: &LoadedLdtkLevels2d) -> usize {
    active
        .navigation(LOWER)
        .unwrap()
        .find_path([0, 0], [3, 0])
        .unwrap()
        .len()
}

fn show<R: Read + Seek + Send + 'static>(
    stream: &mut LdtkWorldStream<R>,
    edits: &LdtkWorldEdits,
    textures: &Assets<Texture>,
    iids: &[&str],
) {
    stream.request_with_edits(iids, edits).unwrap();
    drain(stream, textures).unwrap();
}

#[test]
fn edits_survive_replacement_unload_and_another_reader_while_pngs_are_shared() {
    let (mut stream, textures, _) = open(Cursor::new(PACK), Limits::default());
    let mut edits = stream.edits(WorldEditLimits::default()).unwrap();
    select(&mut stream, &textures, &[LOWER, UPPER]);
    let original = demo::frame(stream.active().unwrap()).unwrap();
    let other = std::ptr::from_ref(stream.level(UPPER).unwrap());
    assert_eq!(stream.origin_px(LOWER), Some([-32, -8]));
    edits
        .apply_batch(&stream, LOWER, &lower_commands())
        .unwrap();
    assert_eq!(route(stream.active().unwrap()), 8);
    show(&mut stream, &edits, &textures, &[LOWER, UPPER]);
    let frame = demo::frame(stream.active().unwrap()).unwrap();
    assert_ne!(frame, original);
    assert_eq!(frame.len(), 1);
    assert_eq!(route(stream.active().unwrap()), 4);
    assert_eq!(other, std::ptr::from_ref(stream.level(UPPER).unwrap()));
    assert_eq!(stream.stats().level_reads, 3);
    assert_eq!(stream.stats().resident_levels, 2);
    assert_eq!(stream.stats().level_unloads, 1);
    let warm = stream.stats();
    edits
        .apply_batch(&stream, LOWER, &lower_commands())
        .unwrap();
    show(&mut stream, &edits, &textures, &[UPPER, LOWER]);
    assert_eq!(stream.stats().read_bytes, warm.read_bytes);
    let upper = stream.active().unwrap();
    assert_eq!(upper.layers(UPPER).unwrap().names, ["Grid", "Offset"]);
    let upper_frame = demo::frame(upper).unwrap();
    edits
        .apply_batch(
            &stream,
            UPPER,
            &[Erase {
                layer: 1,
                cell: [1, 0],
            }],
        )
        .unwrap();
    show(&mut stream, &edits, &textures, &[UPPER]);
    let after = demo::frame(stream.active().unwrap()).unwrap();
    assert_eq!(after.draws(), &upper_frame.draws()[..2]);
    assert_eq!(
        stream
            .active()
            .unwrap()
            .layers(UPPER)
            .unwrap()
            .objects
            .len(),
        1
    );
    show(&mut stream, &edits, &textures, &[LOWER]);
    assert_eq!(stream.stats().atlas_reads, 2);
    assert_eq!(demo::frame(stream.active().unwrap()).unwrap(), frame);
    show(&mut stream, &edits, &textures, &[]);
    assert_eq!(stream.stats().resident_bytes, 0);
    assert_eq!(edits.len(), 5);
    let bytes = edits.encode().unwrap();
    assert!(bytes.len() <= edits.max_encoded_bytes());
    stream.close();

    let mut reordered = entries();
    reordered.reverse();
    let mut reader = LdtkWorldReader::open(Cursor::new(encode_ypack(&reordered).unwrap())).unwrap();
    let mut restored = reader
        .read_edits(Cursor::new(&bytes), WorldEditLimits::default())
        .unwrap();
    assert_eq!(restored.encode().unwrap(), bytes);
    let pack = LdtkAtlasWorldPack::open(PACK).unwrap();
    let (new_textures, handles) = super::super::textures(&pack);
    let mut second = reader
        .into_stream(&new_textures, &handles, [1.; 2], Limits::default())
        .unwrap();
    assert!(matches!(
        second.request_with_edits(&[LOWER], &edits),
        Err(WorldEditError::WrongGeneration)
    ));
    show(&mut second, &restored, &new_textures, &[LOWER]);
    assert_eq!(route(second.active().unwrap()), 4);
    assert_eq!(demo::frame(second.active().unwrap()).unwrap(), frame);
    let level = second.active().unwrap().levels.active().unwrap();
    assert_eq!(
        level.map.flips()[0],
        TileFlip2d::from_tiled_gid_flags(0x6000_0000)
    );
    assert_eq!(level.map.flips()[11], TileFlip2d::NONE);
    restored
        .apply_batch(
            &second,
            LOWER,
            &[
                ResetTile {
                    cell: [0, 0],
                    layer: 0,
                },
                ResetTile {
                    cell: [3, 2],
                    layer: 0,
                },
                ResetSolid { cell: [1, 0] },
                ResetSolid { cell: [2, 0] },
            ],
        )
        .unwrap();
    assert_eq!(restored.len(), 1);
    show(&mut second, &restored, &new_textures, &[LOWER]);
    assert_eq!(route(second.active().unwrap()), 8);
    assert_eq!(demo::frame(second.active().unwrap()).unwrap(), original);
    show(&mut second, &restored, &new_textures, &[UPPER]);
    assert_eq!(demo::frame(second.active().unwrap()).unwrap(), after);
    select(&mut second, &new_textures, &[UPPER]);
    assert_eq!(demo::frame(second.active().unwrap()).unwrap(), upper_frame);
}

#[test]
fn superseded_same_level_edits_cannot_replace_the_latest_revision() {
    let (mut stream, textures, _) = open(Cursor::new(PACK), Limits::default());
    let mut changes = stream.edits(WorldEditLimits::default()).unwrap();
    select(&mut stream, &textures, &[LOWER]);
    changes
        .apply_batch(&stream, LOWER, &lower_commands())
        .unwrap();
    let first = stream.request_with_edits(&[LOWER], &changes).unwrap();
    assert_eq!(
        stream.request_with_edits(&[LOWER], &changes).unwrap(),
        first
    );
    assert!(advance(&mut stream, &textures).unwrap().is_none());
    changes.clear();
    let last = stream.request_with_edits(&[LOWER], &changes).unwrap();
    assert_ne!(first, last);
    drain(&mut stream, &textures).unwrap();
    assert_eq!(route(stream.active().unwrap()), 8);
    assert_eq!(stream.stats().resident_levels, 1);
    changes
        .apply_batch(&stream, LOWER, &lower_commands())
        .unwrap();
    stream.request_with_edits(&[LOWER], &changes).unwrap();
    changes.clear();
    drain(&mut stream, &textures).unwrap();
    assert_eq!(route(stream.active().unwrap()), 4);
    select(&mut stream, &textures, &[LOWER]);
    assert_eq!(route(stream.active().unwrap()), 8);
}

#[test]
fn atomic_limits_apply_across_floors_and_allow_reset_at_capacity() {
    let (mut stream, textures, _) = open(Cursor::new(PACK), Limits::default());
    let limits = WorldEditLimits {
        max_edits: 2,
        max_batch: 2,
    };
    let mut changes = stream.edits(limits).unwrap();
    assert!(
        stream
            .edits(WorldEditLimits {
                max_edits: usize::MAX,
                ..limits
            })
            .is_err()
    );
    assert!(
        stream
            .edits(WorldEditLimits {
                max_batch: usize::MAX,
                ..limits
            })
            .is_err()
    );
    assert!(
        changes
            .apply_batch(&stream, LOWER, &lower_commands()[..1])
            .is_err()
    );
    select(&mut stream, &textures, &[UPPER, LOWER]);
    let erase = Erase {
        cell: [0, 0],
        layer: 0,
    };
    changes.apply_batch(&stream, UPPER, &[erase]).unwrap();
    changes.apply_batch(&stream, LOWER, &[erase]).unwrap();
    let bytes = changes.encode().unwrap();
    let reset = ResetTile {
        cell: [0, 0],
        layer: 0,
    };
    for bad in [
        vec![reset, erase],
        vec![
            reset,
            Erase {
                cell: [-1, 0],
                layer: 0,
            },
        ],
        vec![
            reset,
            Solid {
                cell: [4, 0],
                solid: false,
            },
        ],
        vec![reset, ResetSolid { cell: [1, 3] }],
        vec![
            reset,
            Erase {
                cell: [0, 0],
                layer: 1,
            },
        ],
        vec![
            reset,
            Paint {
                cell: [0, 0],
                layer: 0,
                region: 2,
                flip: TileFlip2d::NONE,
            },
        ],
        vec![Solid {
            cell: [1, 0],
            solid: true,
        }],
        lower_commands()[..3].to_vec(),
    ] {
        assert!(changes.apply_batch(&stream, LOWER, &bad).is_err());
        assert_eq!(changes.encode().unwrap(), bytes);
    }
    changes
        .apply_batch(
            &stream,
            LOWER,
            &[
                Solid {
                    cell: [0, 0],
                    solid: true,
                },
                reset,
            ],
        )
        .unwrap();
    assert_eq!(changes.len(), 2);
    let mut reader = LdtkWorldReader::open(Cursor::new(PACK)).unwrap();
    assert!(
        reader
            .restore_edits(
                &bytes,
                WorldEditLimits {
                    max_edits: 1,
                    ..limits
                }
            )
            .is_err()
    );
    assert!(
        reader
            .restore_edits(
                &bytes,
                WorldEditLimits {
                    max_batch: 0,
                    ..limits
                }
            )
            .is_ok()
    );
    changes.clear();
    let empty = reader
        .restore_edits(
            &changes.encode().unwrap(),
            WorldEditLimits {
                max_edits: 0,
                max_batch: 0,
            },
        )
        .unwrap();
    assert!(empty.is_empty());
    stream.close();
    assert!(changes.apply_batch(&stream, LOWER, &[erase]).is_err());
}

fn repack(edits: &LdtkWorldEdits, change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut entry = edits.entry();
    change(&mut entry.artifact.bytes);
    let key = &mut entry.artifact.manifest.key;
    key.content_hash = content_hash_blake3(&entry.artifact.bytes);
    entry.relative_path = key.relative_path();
    encode_ypack(&[entry]).unwrap()
}

#[test]
fn malformed_rows_and_altered_world_rejected_even_with_recomputed_hashes() {
    let (mut stream, textures, _) = open(Cursor::new(PACK), Limits::default());
    select(&mut stream, &textures, &[LOWER]);
    let limits = WorldEditLimits::default();
    let mut edits = stream.edits(limits).unwrap();
    edits
        .apply_batch(&stream, LOWER, &lower_commands())
        .unwrap();
    let bytes = edits.encode().unwrap();
    let mut reader = LdtkWorldReader::open(Cursor::new(PACK)).unwrap();
    for end in [0, 4, 11, 12, 100, bytes.len() - 1] {
        assert!(reader.restore_edits(&bytes[..end], limits).is_err());
    }
    for i in [0, 4, 8, bytes.len() - 1] {
        let mut bad = bytes.clone();
        bad[i] ^= 1;
        assert!(reader.restore_edits(&bad, limits).is_err());
    }
    let first = edits.world_id().len();
    let row = first + 8 + LOWER.len();
    let mut bad_schema = edits.entry();
    bad_schema.artifact.manifest.key.schema_version += 1;
    bad_schema.relative_path = bad_schema.artifact.manifest.key.relative_path();
    for bad in [
        encode_ypack(&[bad_schema]).unwrap(),
        encode_ypack(&[edits.entry(), entries().remove(0)]).unwrap(),
        repack(&edits, |p| p[7] ^= 1),
        repack(&edits, |p| p[first + 4] = b'Z'),
        repack(&edits, |p| p[first..first + 4].fill(255)),
        repack(&edits, |p| p[row - 4..row].fill(255)),
        repack(&edits, |p| p[row - 4..row].fill(0)),
        repack(&edits, |p| p.extend_from_within(first..)),
        repack(&edits, |p| p.copy_within(row..row + 16, row + 16)),
        repack(&edits, |p| p[row] = 4),
        repack(&edits, |p| p[row + 4..row + 8].fill(255)),
        repack(&edits, |p| p[row + 8] = 1),
        repack(&edits, |p| p[row + 12] = 24),
        repack(&edits, |p| p[row + 12] = 1),
        repack(&edits, |p| p[row + 28] = 2),
        repack(&edits, |p| p[row..row + 32].rotate_left(16)),
        repack(&edits, |p| p.push(0)),
    ] {
        assert!(reader.restore_edits(&bad, limits).is_err());
    }
    let other = malformed::altered_upper(|data| {
        let pos = data.windows(6).position(|w| w == b"Marker").unwrap();
        data[pos] = b'm';
    });
    let mut other = LdtkWorldReader::open(Cursor::new(other)).unwrap();
    assert!(matches!(
        other.restore_edits(&bytes, limits),
        Err(WorldEditError::WrongWorld)
    ));
    assert_eq!(
        reader
            .restore_edits(&bytes, limits)
            .unwrap()
            .encode()
            .unwrap(),
        bytes
    );
}

#[test]
fn replacement_honors_both_resident_versions_under_a_one_floor_budget() {
    let (mut reference, textures, _) = open(Cursor::new(PACK), Limits::default());
    select(&mut reference, &textures, &[LOWER]);
    let exact = reference.stats().resident_bytes;
    let (mut stream, textures, _) = open(
        Cursor::new(PACK),
        Limits {
            max_bytes: exact,
            max_idle_atlas_bytes: 0,
        },
    );
    let mut edits = stream.edits(WorldEditLimits::default()).unwrap();
    select(&mut stream, &textures, &[LOWER]);
    edits
        .apply_batch(&stream, LOWER, &lower_commands())
        .unwrap();
    stream.request_with_edits(&[LOWER], &edits).unwrap();
    assert!(matches!(
        drain(&mut stream, &textures),
        Err(Error::World(WorldError::Map(MapCookError::Limit { .. })))
    ));
    assert_eq!(route(stream.active().unwrap()), 8);
    show(&mut stream, &edits, &textures, &[]);
    show(&mut stream, &edits, &textures, &[LOWER]);
    assert_eq!(route(stream.active().unwrap()), 4);
    assert_eq!(stream.stats().peak_bytes, exact);
}

#[test]
fn oversized_save_is_rejected_before_first_payload_read() {
    struct Oversized;
    impl Read for Oversized {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("must refuse before reading")
        }
    }
    impl Seek for Oversized {
        fn seek(&mut self, _: std::io::SeekFrom) -> std::io::Result<u64> {
            Ok(u64::MAX)
        }
    }
    let mut reader = LdtkWorldReader::open(Cursor::new(PACK)).unwrap();
    assert!(matches!(
        reader.read_edits(Oversized, WorldEditLimits::default()),
        Err(WorldEditError::Invalid(_))
    ));
}
