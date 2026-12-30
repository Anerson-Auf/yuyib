use super::*;
use serde_json::{Value, json};
use yuyib_assets::content_hash_blake3;
use yuyib_tiled::cook::atlas::MAX_ATLAS_IMAGES;

fn edited_index(change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let end = 12 + u32::from_le_bytes(PACK[8..12].try_into().unwrap()) as usize;
    let mut index: Value = serde_json::from_slice(&PACK[12..end]).unwrap();
    change(&mut index);
    let metadata = serde_json::to_vec(&index).unwrap();
    let mut out = PACK[..8].to_vec();
    out.extend(u32::try_from(metadata.len()).unwrap().to_le_bytes());
    out.extend(metadata);
    out.extend_from_slice(&PACK[end..]);
    out
}

fn altered(change: impl FnOnce(&mut Vec<YPackEntry>)) -> Vec<u8> {
    let mut records = entries();
    change(&mut records);
    encode_ypack(&records).unwrap()
}

fn altered_map(change: impl FnOnce(&mut [u8])) -> Vec<u8> {
    altered(|e| {
        let map = &mut e[0].artifact.bytes;
        let start = 12 + content_hash_blake3(&[]).len();
        change(&mut map[start..]);
        let hash = content_hash_blake3(&map[start..]);
        map[12..start].copy_from_slice(hash.as_bytes());
    })
}

#[test]
fn restamped_tileset_cannot_request_an_unlisted_image() {
    let bytes = altered_map(|map| {
        let offset = map.windows(8).position(|w| w == b"wide.png").unwrap();
        map[offset..offset + 8].copy_from_slice(b"gone.png");
    });
    assert!(matches!(
        decode_atlases_pack(&bytes),
        Err(MapCookError::Invalid(
            "atlas URI missing from map dependencies"
        ))
    ));
}

#[test]
fn index_and_entries_require_named_fields_even_in_exact_schema_order() {
    let root = edited_index(|i| *i = json!([i["format"], i["format_version"], i["entries"]]));
    let entry = edited_index(|i| {
        let e = &mut i["entries"][1];
        *e = json!([
            e["relative_path"],
            e["artifact_hash"],
            e["byte_offset"],
            e["byte_length"],
            e["content_hash"],
            e["importer_id"],
            e["importer_version"],
            e["cooker_id"],
            e["cooker_version"],
            e["options_hash"],
            e["artifact_schema_version"],
            e["dependencies"],
            e["dependency_fingerprints"]
        ]);
    });
    for bytes in [root, entry] {
        assert!(matches!(
            decode_atlases_pack(&bytes),
            Err(MapCookError::Pack(_))
        ));
    }
}

#[test]
fn rejects_partial_overlapping_and_overflowing_payloads() {
    for end in [0, 3, 7, 11, 12, 72, PACK.len() - 132, PACK.len() - 1] {
        assert!(decode_atlases_pack(&PACK[..end]).is_err());
    }
    for position in [
        0,
        4,
        8,
        12,
        PACK.len() - 252,
        PACK.len() - 133,
        PACK.len() - 1,
    ] {
        let mut bytes = PACK.to_vec();
        bytes[position] ^= 1;
        assert!(decode_atlases_pack(&bytes).is_err());
    }
    for bytes in [
        edited_index(|i| i["format_version"] = json!(2)),
        edited_index(|i| i["entries"][1]["byte_offset"] = json!(0)),
        edited_index(|i| i["entries"][2]["byte_offset"] = json!(u64::MAX)),
        edited_index(|i| i["entries"][0]["byte_length"] = json!(u64::MAX)),
        edited_index(|i| i["entries"][1]["byte_length"] = json!(0)),
        edited_index(|i| i["entries"][2]["byte_length"] = json!(118)),
        edited_index(|i| i["entries"][0]["extra"] = json!(true)),
        edited_index(|i| {
            i["entries"][2]
                .as_object_mut()
                .unwrap()
                .remove("dependency_fingerprints");
        }),
        [PACK, &[0]].concat(),
        include_bytes!("../fixtures/cooked-v1/chunks-atlases.ypack").to_vec(),
        include_bytes!("../fixtures/cooked-v1/floors.ypack").to_vec(),
    ] {
        assert!(decode_atlases_pack(&bytes).is_err());
    }
    let mut header = PACK[..12].to_vec();
    header[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    let limits = AtlasPackLimits {
        max_index_bytes: usize::MAX,
        ..AtlasPackLimits::default()
    };
    assert!(matches!(
        decode_atlases_pack_with_limits(&header, limits),
        Err(MapCookError::Limit {
            field: "pack index bytes",
            limit: MAX_ATLASES_INDEX_BYTES,
            ..
        })
    ));
    let too_many = edited_index(|i| {
        let png = i["entries"][1].clone();
        i["entries"] = Value::Array(vec![png; MAX_ATLAS_IMAGES + 2]);
    });
    assert!(matches!(
        decode_atlases_pack(&too_many),
        Err(MapCookError::Pack(_))
    ));
}

#[test]
fn rebuilt_container_still_requires_exact_stamped_dependencies_and_artifacts() {
    let foreign = decode_ypack(PLAN).unwrap().pop().unwrap();
    for bytes in [
        altered(|e| {
            e.pop();
        }),
        altered(|e| {
            e.remove(0);
        }),
        altered(|e| e.push(e[0].clone())),
        altered(|e| e.push(e[1].clone())),
        altered(|e| e.push(foreign.clone())),
        altered(|e| e[1] = foreign),
        altered(|e| e[0].relative_path = "../outside.ypack".to_owned()),
        altered(|e| e[1].artifact.bytes[25] ^= 1),
        altered(|e| e[2].artifact.bytes[50] ^= 1),
        altered(|e| e[0].artifact.manifest.dependency_fingerprints.swap(1, 3)),
        altered(|e| e[0].artifact.manifest.dependencies.swap(0, 1)),
        altered(|e| e[0].artifact.manifest.dependencies[1] = "unknown.png".to_owned()),
        altered(|e| {
            let png = &mut e[1].artifact.manifest;
            png.dependencies.push("unrelated.tsx".to_owned());
            png.dependency_fingerprints
                .push(png.key.content_hash.clone());
        }),
    ] {
        assert!(decode_atlases_pack(&bytes).is_err());
    }
}

#[test]
fn limits_precede_blob_validation_and_cell_expansion() {
    // Keep the index intact. Re-encoding a modified image would instead
    // produce an inconsistent PNG manifest during index validation.
    let mut changed = PACK.to_vec();
    changed[PACK.len() - 1] ^= 1;
    let limits = AtlasPackLimits {
        atlases: AtlasLimits {
            max_png_bytes: 250,
            ..AtlasLimits::default()
        },
        ..AtlasPackLimits::default()
    };
    expect_limit(
        decode_atlases_pack_with_limits(&changed, limits),
        "total PNG bytes",
        251,
    );
    let mut bad_blob = PACK.to_vec();
    let start = 12 + u32::from_le_bytes(PACK[8..12].try_into().unwrap()) as usize;
    bad_blob[start] ^= 1;
    let n = entries()[0].artifact.bytes.len();
    let limits = AtlasPackLimits {
        max_map_bytes: n - 1,
        ..AtlasPackLimits::default()
    };
    expect_limit(
        decode_atlases_pack_with_limits(&bad_blob, limits),
        "YMAP bytes",
        n,
    );
}

#[test]
fn pixel_budget_is_checked_before_reading_the_layers() {
    // The fixture ends with a zero object layer count. Make the body invalid
    // but keep its header, table and both checksums valid.
    let bytes = altered_map(|map| *map.last_mut().unwrap() = 0xff);
    assert!(matches!(
        decode_atlases_pack(&bytes),
        Err(MapCookError::Limit {
            field: "object layers",
            ..
        })
    ));
    let mut limits = AtlasPackLimits::default();
    limits.atlases.max_pixels = 317;
    expect_limit(
        decode_atlases_pack_with_limits(&bytes, limits),
        "atlas pixels",
        318,
    );
}
