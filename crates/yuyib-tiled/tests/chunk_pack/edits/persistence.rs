use super::*;
use crate::{entries, integrity::restamp};
use std::io::{self, Read, Seek, SeekFrom};
use yuyib_assets::{YPackEntry, content_hash_blake3, encode_ypack};
use yuyib_tiled::cook::chunks::edits::MAX_EDIT_INDEX_BYTES;

const HASH: usize = 71;
const ROW: usize = 16;

fn sample() -> ChunkEdits {
    let mut edits = overlay(PACK);
    edits.apply_batch(&[PAINT, OPEN]).unwrap();
    edits
}

fn altered(edit: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut record = sample().entry();
    edit(&mut record.artifact.bytes[HASH..]);
    record.artifact.manifest.key.content_hash = content_hash_blake3(&record.artifact.bytes);
    record.relative_path = record.artifact.manifest.key.relative_path();
    encode_ypack(&[record]).unwrap()
}

fn changed(edit: impl FnOnce(&mut YPackEntry)) -> Vec<u8> {
    let mut record = sample().entry();
    edit(&mut record);
    encode_ypack(&[record]).unwrap()
}

#[test]
fn restored_data_rebinds_to_one_open_generation_and_includes_resets() {
    let mut a = overlay(PACK);
    let mut b = map(PACK);
    let mut fresh = b.edits(Limits::default()).unwrap();
    let mut frame = b.load_editable(BOTH).unwrap();
    let pristine = frame.frame().map.clone();
    a.apply_batch(&[OPEN, ERASE]).unwrap();
    assert_eq!(a.map_id(), fresh.map_id());
    assert!(matches!(frame.apply(&a), Err(Error::WrongGeneration)));
    let mut foreign = overlay(ATLAS_PACK);
    foreign.apply_batch(&[PAINT]).unwrap();
    assert!(matches!(frame.apply(&foreign), Err(Error::WrongMap)));
    assert_eq!(frame.frame().map, pristine);
    let encoded = a.encode().unwrap();
    assert_eq!(encoded, encode_ypack(&[a.entry()]).unwrap());
    assert!(encoded.len() <= a.max_encoded_bytes());
    fresh.read_from(Cursor::new(&encoded)).unwrap();
    assert_eq!(fresh.encode().unwrap(), encoded);
    assert_eq!(frame.apply(&fresh).unwrap(), 2);
    let edited = frame.frame().map.clone();
    assert_eq!(edited.cells()[0], None);
    assert!(!edited.solid()[1]);
    assert!(matches!(frame.apply(&a), Err(Error::WrongGeneration)));
    assert_eq!(frame.frame().map, edited);
    let err = fresh.restore(&foreign.encode().unwrap()).unwrap_err();
    assert!(matches!(err, Error::WrongMap));
    assert_eq!(fresh.encode().unwrap(), encoded);
    a.apply_batch(&[UNDO, ResetSolid { cell: GATE }]).unwrap();
    fresh.restore(&a.encode().unwrap()).unwrap();
    assert_eq!(frame.apply(&fresh).unwrap(), 0);
    assert_eq!(frame.frame().map, pristine);
}

#[test]
fn reordering_batches_does_not_change_storage_and_all_flips_round_trip() {
    let mut edits = overlay(MULTI);
    let mut reader = map(MULTI);
    let mut restored = reader.edits(Limits::default()).unwrap();
    let mut commands = Vec::new();
    for x in 0..8 {
        commands.push(Paint {
            layer: 0,
            cell: [x - 6, i32::MIN],
            region: 2,
            flip: TileFlip2d {
                horizontal: x & 1 != 0,
                vertical: x & 2 != 0,
                diagonal: x & 4 != 0,
            },
        });
        commands.push(Solid {
            cell: [x - 6, i32::MIN],
            solid: x % 2 == 0,
        });
    }
    edits.apply_batch(&commands).unwrap();
    let bytes = edits.encode().unwrap();
    commands.reverse();
    for &command in &commands {
        restored.apply_batch(&[command]).unwrap();
    }
    assert_eq!(restored.encode().unwrap(), bytes);
    restored.clear();
    restored.restore(&bytes).unwrap();
    let mut frame = reader
        .load_editable(TiledRegion::new([-6, i32::MIN], [8, 1]))
        .unwrap();
    assert_eq!(frame.apply(&restored).unwrap(), 16);
    for (x, flip) in frame.frame().map.flips().iter().enumerate() {
        assert_eq!(flip.horizontal, x & 1 != 0);
        assert_eq!(flip.vertical, x & 2 != 0);
        assert_eq!(flip.diagonal, x & 4 != 0);
        assert_eq!(frame.frame().map.solid()[x], x % 2 == 0);
    }
}

#[test]
fn directory_binds_actual_chunk_data_even_when_map_manifest_is_identical() {
    let mut records = entries();
    records[3].artifact.bytes[0] ^= 1;
    let hash = restamp(&mut records, 3, 1);
    let dir = &mut records[1].artifact.bytes;
    let offset = dir.len() - HASH;
    dir[offset..].copy_from_slice(hash.as_bytes());
    restamp(&mut records, 1, 0);
    let pack = encode_ypack(&records).unwrap();
    let mut other = ChunkMap::open(Cursor::new(pack)).unwrap();
    other.verify_all().unwrap();
    assert_eq!(other.manifest(), map(PACK).manifest());
    let mut edits = other.edits(Limits::default()).unwrap();
    let original = sample();
    assert_ne!(edits.map_id(), original.map_id());
    assert!(matches!(
        edits.restore(&original.encode().unwrap()),
        Err(Error::WrongMap)
    ));
    assert!(edits.is_empty());
}

#[test]
fn corrupt_or_oversized_saves_never_publish_a_prefix() {
    let original = sample();
    let pack = original.encode().unwrap();
    let mut current = overlay(PACK);
    current.apply_batch(&[ERASE]).unwrap();
    let before = current.encode().unwrap();
    let mut check = |bytes: &[u8]| {
        let err = current.restore(bytes).unwrap_err();
        assert_eq!(current.encode().unwrap(), before);
        err
    };
    for n in [0, 3, 10, 12, 72, pack.len() - 1, pack.len() - ROW] {
        check(&pack[..n]);
    }
    check(&[pack.as_slice(), &[0u8; ROW]].concat());
    check(&encode_ypack(&[]).unwrap());
    check(&encode_ypack(&[original.entry(), original.entry()]).unwrap());
    check(PACK);
    check(&changed(|entry| {
        entry.relative_path = "../foreign.ypack".to_owned();
    }));
    check(&changed(|entry| {
        entry.artifact.manifest.dependencies.push("bad".to_owned());
        entry
            .artifact
            .manifest
            .dependency_fingerprints
            .push(content_hash_blake3(b"bad"));
    }));
    check(&changed(|entry| {
        entry.artifact.manifest.key.options_hash = content_hash_blake3(b"map");
    }));
    assert!(matches!(
        check(&changed(|entry| entry
            .artifact
            .manifest
            .key
            .schema_version = 99)),
        Error::Schema(99)
    ));
    assert!(matches!(
        check(&altered(|rows| rows.copy_within(..ROW, ROW))),
        Error::Duplicate {
            cell: CELL,
            layer: Some(0)
        }
    ));
    assert!(matches!(
        check(&altered(|rows| rows.rotate_left(ROW))),
        Error::Invalid("unordered edit records")
    ));
    assert!(matches!(
        check(&altered(
            |rows| rows[8..12].copy_from_slice(&1u32.to_le_bytes())
        )),
        Error::Layer {
            layer: 1,
            layers: 1
        }
    ));
    assert!(matches!(
        check(&altered(
            |rows| rows[12..16].copy_from_slice(&24u32.to_le_bytes())
        )),
        Error::Region {
            region: 2,
            regions: 2
        }
    ));
    assert!(matches!(
        check(&altered(
            |rows| rows[12..16].copy_from_slice(&1u32.to_le_bytes())
        )),
        Error::Invalid("flip on erased tile")
    ));
    assert!(matches!(
        check(&altered(|rows| rows[ROW + 12] = 2)),
        Error::Invalid("invalid edit collision flag")
    ));
}

#[test]
fn every_single_bit_change_is_rejected_including_optional_index_keys() {
    let mut saved = sample();
    saved
        .apply_batch(&[Solid {
            cell: CELL,
            solid: true,
        }])
        .unwrap();
    let mut bytes = saved.encode().unwrap();
    let mut current = overlay(PACK);
    current.apply_batch(&[ERASE]).unwrap();
    let before = current.encode().unwrap();
    // The container's legacy reader tolerates a misspelled dependency_fingerprints.
    // This profile requires all fields, including empty dependency lists.
    for pos in 0..bytes.len() {
        for bit in 0..8 {
            bytes[pos] ^= 1 << bit;
            assert!(current.restore(&bytes).is_err(), "byte {pos}, bit {bit}");
            bytes[pos] ^= 1 << bit;
        }
    }
    assert_eq!(current.encode().unwrap(), before);
    current.restore(&bytes).unwrap();
    assert_eq!(current.encode().unwrap(), bytes);
}

#[test]
fn foreign_index_stops_before_payload_and_retargeted_index_cannot_override_it() {
    let mut current = overlay(ATLAS_PACK);
    current.apply_batch(&[ERASE]).unwrap();
    let before = current.encode().unwrap();
    let foreign = sample().encode().unwrap();
    let prefix = foreign.len() - HASH - ROW * 2;
    let count = Cell::new(0);
    let stop = Cell::new(u64::try_from(prefix).unwrap());
    let input = || Meter {
        source: Cursor::new(&foreign),
        read: &count,
        fail_at: &stop,
    };
    assert!(matches!(current.read_from(input()), Err(Error::WrongMap)));
    assert_eq!(count.replace(0), prefix);
    let mut same = overlay(PACK);
    assert!(matches!(same.read_from(input()), Err(Error::Io(_))));
    assert!(same.is_empty());
    assert_eq!(count.get(), prefix);

    let retargeted = changed(|entry| {
        entry.artifact.manifest.key.options_hash = current.map_id().to_owned();
        entry.relative_path = entry.artifact.manifest.key.relative_path();
    });
    assert!(matches!(
        current.read_from(Cursor::new(retargeted)),
        Err(Error::WrongMap)
    ));
    assert_eq!(current.encode().unwrap(), before);
}

struct Huge;

impl Read for Huge {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        panic!("no bytes should be requested")
    }
}

impl Seek for Huge {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        assert_eq!(pos, SeekFrom::End(0));
        Ok(u64::MAX)
    }
}

#[test]
fn size_index_and_record_limits_precede_all_payload_reads() {
    let mut current = map(PACK)
        .edits(Limits {
            max_edits: 1,
            max_batch: 1,
        })
        .unwrap();
    current.apply_batch(&[PAINT]).unwrap();
    let before = current.encode().unwrap();
    assert!(matches!(
        current.read_from(Huge),
        Err(Error::Limit {
            field: "save bytes",
            ..
        })
    ));
    let pack = sample().encode().unwrap();
    let count = Cell::new(0);
    let stop = Cell::new(12);
    let meter = |data| Meter {
        source: Cursor::new(data),
        read: &count,
        fail_at: &stop,
    };
    assert!(matches!(
        current.read_from(meter(&pack)),
        Err(Error::Limit {
            field: "edits",
            actual: 2,
            limit: 1
        })
    ));
    assert_eq!(count.replace(0), 12);
    let mut bytes = before.clone();
    bytes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        current.read_from(meter(&bytes)),
        Err(Error::Limit {
            field: "index bytes",
            limit: MAX_EDIT_INDEX_BYTES,
            ..
        })
    ));
    assert_eq!(count.replace(0), 12);
    assert!(matches!(
        current.read_from(meter(&before)),
        Err(Error::Io(_))
    ));
    assert_eq!(count.get(), 12);
    assert_eq!(current.encode().unwrap(), before);
}
