use super::{ATLAS_PACK, ChunkError, ChunkLimits, ChunkMap, MapCookError, records};
use crate::{entries, integrity::restamp};
use std::io::Cursor;
use yuyib_assets::{YPackEntry, content_hash_blake3, decode_ypack, encode_ypack};
use yuyib_tiled::cook::atlas::MAX_PNG_BYTES;

fn reject(bytes: &[u8], reason: &str) {
    let Err(error) = ChunkMap::open(Cursor::new(bytes)) else {
        panic!("accepted {reason}")
    };
    assert!(
        error.to_string().contains(reason),
        "{error} should mention {reason}"
    );
}

fn altered(edit: impl FnOnce(&mut Vec<YPackEntry>)) -> Vec<u8> {
    let mut items = records();
    edit(&mut items);
    encode_ypack(&items).unwrap()
}

fn index_edit(key: &str, value: serde_json::Value) -> Vec<u8> {
    let start = 12 + u32::from_le_bytes(ATLAS_PACK[8..12].try_into().unwrap()) as usize;
    let mut index: serde_json::Value = serde_json::from_slice(&ATLAS_PACK[12..start]).unwrap();
    index["entries"][2][key] = value;
    let index = serde_json::to_vec(&index).unwrap();
    let mut out = ATLAS_PACK[..8].to_vec();
    out.extend(u32::try_from(index.len()).unwrap().to_le_bytes());
    out.extend(index);
    out.extend_from_slice(&ATLAS_PACK[start..]);
    out
}

#[test]
fn png_is_required_exactly_once_and_only_after_a_v2_directory() {
    reject(
        &altered(|e| {
            e.remove(2);
        }),
        "expected PNG record",
    );
    reject(&altered(|e| e.swap(2, 3)), "expected PNG record");
    reject(
        &altered(|e| e.push(records().remove(2))),
        "duplicate PNG record",
    );
    reject(
        &altered(|e| e.push(records().remove(1))),
        "unexpected record",
    );
    reject(
        &altered(|e| e[1].artifact.manifest.key.schema_version = 4),
        "key path",
    );
    reject(
        &altered(|e| {
            e[1].artifact.manifest.key.schema_version = 4;
            e[1].relative_path = e[1].artifact.manifest.key.relative_path();
        }),
        "unsupported chunk directory schema",
    );
    reject(
        &altered(|e| {
            e[1].artifact.manifest.key.schema_version = 3;
            e[1].relative_path = e[1].artifact.manifest.key.relative_path();
        }),
        "expected multiple tilesets",
    );
    let mut old = entries();
    old.insert(2, records().remove(2));
    reject(
        &encode_ypack(&old).unwrap(),
        "unexpected or duplicate PNG record",
    );
    // Removing the image and relabelling the directory cannot turn v2 into v1.
    reject(
        &altered(|e| {
            e.remove(2);
            e[1].artifact.manifest.key.schema_version = 1;
            e[1].relative_path = e[1].artifact.manifest.key.relative_path();
        }),
        "chunk directory length",
    );
}

#[test]
fn valid_outer_archive_cannot_substitute_a_foreign_png_or_unrelated_dependency() {
    let finite = include_bytes!("../../fixtures/cooked-v1/plan.ypack");
    let other = decode_ypack(finite).unwrap().remove(1);
    let swapped = altered(|e| e[2] = other);
    assert!(decode_ypack(&swapped).is_ok());
    reject(&swapped, "template fingerprint");
    reject(
        &altered(|e| {
            e[2].artifact.manifest.key.options_hash = content_hash_blake3(b"wrong");
            e[2].relative_path = e[2].artifact.manifest.key.relative_path();
        }),
        "incompatible chunk atlas manifest",
    );
    reject(
        &altered(|e| {
            e[2].artifact
                .manifest
                .dependencies
                .push("unrelated.tsx".into());
            e[2].artifact
                .manifest
                .dependency_fingerprints
                .push(content_hash_blake3(b"other"));
        }),
        "incompatible chunk atlas manifest",
    );
    reject(
        &altered(|e| {
            e[0].artifact.manifest.dependencies[0] = "unrelated.png".into();
        }),
        "cache manifest does not match map",
    );
    reject(
        &index_edit("relative_path", "../untrusted.png".into()),
        "key path",
    );
    reject(&index_edit("artifact_schema_version", 2.into()), "key path");
    reject(
        &index_edit("artifact_hash", content_hash_blake3(b"other").into()),
        "incompatible chunk atlas manifest",
    );
}

#[test]
fn directory_slot_uri_and_dimensions_remain_bound_after_outer_checksums_are_updated() {
    const HASH: usize = 71;
    let wrong = altered(|e| {
        e[1].artifact.bytes[12 + HASH] = 1;
        restamp(e, 1, 0);
    });
    reject(&wrong, "wrong PNG dependency index");

    for (offset, reason) in [(0, "chunk atlas URI"), (9, "matching atlas size")] {
        let changed = altered(|e| {
            // Raise width from 16 to 17, or change the URI without changing its length.
            let template = &mut e[0].artifact.bytes;
            let name = b"atlas.png";
            let at = template
                .windows(name.len())
                .position(|v| v == name)
                .unwrap();
            template[at + offset] ^= 1;
            let body_hash = content_hash_blake3(&template[12 + HASH..]);
            template[12..12 + HASH].copy_from_slice(body_hash.as_bytes());
            let stamp = content_hash_blake3(template);
            e[1].artifact.bytes[12..12 + HASH].copy_from_slice(stamp.as_bytes());
            restamp(e, 1, 0);
        });
        assert!(decode_ypack(&changed).is_ok());
        reject(&changed, reason);
    }
}

#[test]
fn png_range_is_checked_before_allocation_and_never_extends_the_payload() {
    for size in [MAX_PNG_BYTES as u64 + 1, u64::MAX] {
        let bytes = index_edit("byte_length", size.into());
        let error =
            ChunkMap::open_with_png_limit(Cursor::new(bytes), ChunkLimits::default(), usize::MAX);
        assert!(matches!(
            error,
            Err(ChunkError::Map(MapCookError::Limit {
                field: "PNG bytes",
                limit: MAX_PNG_BYTES,
                ..
            }) | ChunkError::Invalid("record length overflow"))
        ));
    }
    reject(
        &index_edit("byte_length", 0.into()),
        "empty chunk pack record",
    );
    reject(&index_edit("byte_length", 1.into()), "non-contiguous");
    for offset in [0, u64::MAX] {
        reject(&index_edit("byte_offset", offset.into()), "non-contiguous");
    }
    reject(&[ATLAS_PACK, &[0]].concat(), "trailing chunk pack bytes");
    reject(
        &ATLAS_PACK[..ATLAS_PACK.len() - 1],
        "truncated chunk pack record",
    );
}
