use std::io::Cursor;
use yuyib_assets::{YPackEntry, content_hash_blake3, encode_ypack};
use yuyib_tiled::cook::chunks::{ChunkError, ChunkMap};

use super::{BOTH, LEFT, PACK, PAGE, RIGHT, entries};

const HASH: usize = 71;
const DESCRIPTOR: usize = 8 + HASH;

fn invalid(bytes: &[u8]) {
    assert!(ChunkMap::open(Cursor::new(bytes)).is_err());
}

fn edit_index(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let end = 12 + u32::from_le_bytes(PACK[8..12].try_into().unwrap()) as usize;
    let mut index: serde_json::Value = serde_json::from_slice(&PACK[12..end]).unwrap();
    edit(&mut index);
    let bytes = serde_json::to_vec(&index).unwrap();
    let mut output = PACK[..8].to_vec();
    output.extend(u32::try_from(bytes.len()).unwrap().to_le_bytes());
    output.extend(bytes);
    output.extend(&PACK[end..]);
    output
}

// Recompute valid outer identities so a test can reach the inner binary checks.
pub(super) fn restamp(records: &mut [YPackEntry], number: usize, id: usize) -> String {
    let hash = content_hash_blake3(&records[number].artifact.bytes);
    let options = &records[0].artifact.manifest.key.options_hash;
    let key = content_hash_blake3(format!("{options}|{id}|{hash}").as_bytes());
    let record = &mut records[number];
    record.artifact.manifest.key.options_hash = key;
    record.relative_path = record.artifact.manifest.key.relative_path();
    hash
}

fn altered_directory(edit: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut records = entries();
    edit(&mut records[1].artifact.bytes);
    restamp(&mut records, 1, 0);
    encode_ypack(&records).unwrap()
}

fn altered_right_page(edit: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut records = entries();
    edit(&mut records[3].artifact.bytes);
    let hash = restamp(&mut records, 3, 1);
    let dir = &mut records[1].artifact.bytes;
    let offset = dir.len() - HASH;
    dir[offset..].copy_from_slice(hash.as_bytes());
    restamp(&mut records, 1, 0);
    encode_ypack(&records).unwrap()
}

#[test]
fn rejects_truncation_overflow_overlaps_gaps_unbound_paths_and_stale_dependencies() {
    for len in [0, 4, 11, 12, 513, PACK.len() - PAGE, PACK.len() - 1] {
        invalid(&PACK[..len]);
    }
    for i in [
        0,
        4,
        8,
        12,
        PACK.len() - 2 * PAGE - 1,
        PACK.len() - 2 * PAGE - 338,
    ] {
        let mut bytes = PACK.to_vec();
        bytes[i] ^= 1;
        invalid(&bytes);
    }
    invalid(&[PACK, &[0]].concat());
    invalid(&edit_index(|index| index["format_version"] = 2.into()));
    invalid(&edit_index(|index| {
        index["entries"][0]["dependencies"][0] = "changed.png".into();
    }));
    invalid(&edit_index(|index| {
        index["entries"][0]["dependency_fingerprints"] = serde_json::json!([]);
    }));
    invalid(&edit_index(|index| {
        index["entries"][1]["relative_path"] = "elsewhere".into();
    }));
    invalid(&edit_index(|index| {
        index["entries"][2]["artifact_schema_version"] = 2.into();
    }));
    invalid(&edit_index(|index| {
        index["entries"][2]["byte_offset"] = 0.into();
    }));
    invalid(&edit_index(|index| {
        index["entries"][3]["byte_offset"] = u64::MAX.into();
    }));
    invalid(&edit_index(|index| {
        index["entries"][3]["byte_length"] = u64::MAX.into();
    }));
    invalid(&edit_index(|index| {
        index["entries"][3]["byte_length"] = 0.into();
    }));
    invalid(&edit_index(|index| {
        index["entries"][1]["unexpected"] = true.into();
    }));
    invalid(&edit_index(|index| {
        index["entries"].as_array_mut().unwrap().remove(2);
    }));
    let mut records = entries();
    records.swap(2, 3);
    invalid(&encode_ypack(&records).unwrap());
}

#[test]
fn directory_must_match_template_positions_dimensions_order_and_page_hashes() {
    for i in [0, 4, 8, 12] {
        invalid(&altered_directory(|data| data[i] ^= 1));
    }
    invalid(&altered_directory(|data| data.extend([0; 8])));
    for bad in [f64::NAN, f64::INFINITY, f64::MAX] {
        invalid(&altered_directory(|data| {
            data[12 + HASH..20 + HASH].copy_from_slice(&bad.to_le_bytes());
        }));
    }
    for x in [-64_i32, -32, 1] {
        invalid(&altered_directory(|data| {
            let at = data.len() - DESCRIPTOR;
            data[at..at + 4].copy_from_slice(&x.to_le_bytes());
        }));
    }
    invalid(&altered_directory(|data| *data.last_mut().unwrap() ^= 1));
    invalid(&altered_right_page(|data| data.push(0)));
}

#[test]
fn corruption_outside_the_window_is_lazy_and_never_poisoned_into_the_cache() {
    let mut bytes = PACK.to_vec();
    *bytes.last_mut().unwrap() ^= 1;
    let mut reader = ChunkMap::open(Cursor::new(bytes)).unwrap();
    let good = reader.load(LEFT).unwrap();
    assert_eq!(reader.cache_bytes(), PAGE);
    assert!(matches!(
        reader.load(BOTH),
        Err(ChunkError::Chunk {
            origin: [0, -32],
            reason: "checksum mismatch"
        })
    ));
    assert!(matches!(
        reader.load(RIGHT),
        Err(ChunkError::Chunk {
            origin: [0, -32],
            ..
        })
    ));
    assert!(matches!(
        reader.verify_all(),
        Err(ChunkError::Chunk {
            origin: [0, -32],
            ..
        })
    ));
    let again = reader.load(LEFT).unwrap();
    assert_eq!(again.map, good.map);
    assert_eq!(again.stats.cache_hits, 1);
    assert_eq!(reader.cache_bytes(), PAGE);
}

#[test]
fn even_consistent_checksums_do_not_admit_malformed_cells_or_layers() {
    for bytes in [
        altered_right_page(|data| data[128] = 1),
        altered_right_page(|data| data[129] = 7),
        altered_right_page(|data| data[129] = 24),
        altered_right_page(|data| data[129..].fill(0)),
        altered_right_page(|data| data.truncate(128)),
    ] {
        let mut reader = ChunkMap::open(Cursor::new(bytes)).unwrap();
        assert!(
            matches!(reader.load(RIGHT), Err(ChunkError::Chunk{origin:[0,-32],reason}) if reason != "checksum mismatch")
        );
        assert_eq!(reader.cache_bytes(), 0);
        reader.load(LEFT).unwrap();
    }
}

#[test]
fn different_pack_kinds_are_not_interchangeable() {
    invalid(include_bytes!("../fixtures/cooked-v1/plan.ypack"));
    invalid(include_bytes!("../fixtures/cooked-v1/floors.ypack"));
    invalid(include_bytes!("../fixtures/cooked-v1/maps.ypack"));
    assert!(yuyib_tiled::cook::atlas::decode_atlas_pack(PACK).is_err());
}

#[test]
fn a_large_substituted_grid_is_rejected_before_decoding_its_cells() {
    let mut records = entries();
    let template = &mut records[0].artifact.bytes;
    let payload = 12 + HASH;
    // YMAP v1 header, stamped manifest and signed origin precede the grid.
    let grid = payload + 1 + HASH + 8;
    template[grid..grid + 8].copy_from_slice(&4096_u32.to_le_bytes().repeat(2));
    let checksum = content_hash_blake3(&template[payload..]);
    template[12..payload].copy_from_slice(checksum.as_bytes());
    let hash = content_hash_blake3(template);
    records[1].artifact.bytes[12..12 + HASH].copy_from_slice(hash.as_bytes());
    restamp(&mut records, 1, 0);
    let bytes = encode_ypack(&records).unwrap();
    assert!(matches!(
        ChunkMap::open(Cursor::new(bytes)),
        Err(ChunkError::Invalid(
            "expected a 1x1 chunk template at the origin"
        ))
    ));
}
