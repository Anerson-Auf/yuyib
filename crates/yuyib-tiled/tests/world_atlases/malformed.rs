use super::*;
use serde_json::{Value, json};
use yuyib_assets::content_hash_blake3;
use yuyib_tiled::cook::world::{MAX_WORLD_ATLAS_ENTRIES, MAX_WORLD_PACK_BYTES};

pub(super) fn edited_index(change: impl FnOnce(&mut Value)) -> Vec<u8> {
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

// Keep the directory fingerprint, YMAP checksum and YPack index consistent
// so failures exercise links and selected maps beyond the outer checksums.
pub(super) fn altered_upper(change: impl FnOnce(&mut [u8])) -> Vec<u8> {
    altered(|e| {
        let bytes = &mut e[1].artifact.bytes;
        let start = 12 + content_hash_blake3(&[]).len();
        change(&mut bytes[start..]);
        let hash = content_hash_blake3(&bytes[start..]);
        bytes[12..start].copy_from_slice(hash.as_bytes());
        e[2].artifact.manifest.dependency_fingerprints[1] = content_hash_blake3(bytes);
    })
}

#[test]
fn rejects_partial_overlapping_extra_and_overflowing_entries() {
    for end in [
        0,
        4,
        11,
        12,
        101,
        PACK.len() / 2,
        PACK.len() - 251,
        PACK.len() - 1,
    ] {
        assert!(LdtkAtlasWorldPack::open(&PACK[..end]).is_err());
    }
    for i in [
        0,
        4,
        8,
        12,
        PACK.len() - 252,
        PACK.len() - 250,
        PACK.len() - 1,
    ] {
        let mut bytes = PACK.to_vec();
        bytes[i] ^= 1;
        assert!(LdtkAtlasWorldPack::open(&bytes).is_err());
    }
    for invalid in [
        edited_index(|i| i["entries"][4]["byte_offset"] = json!(0)),
        edited_index(|i| i["entries"][4]["byte_offset"] = json!(u64::MAX)),
        edited_index(|i| i["entries"][3]["byte_length"] = json!(u64::MAX)),
        edited_index(|i| i["entries"][4]["byte_length"] = json!(0)),
        edited_index(|i| i["entries"][3]["relative_path"] = json!("../other.png")),
        edited_index(|i| i["entries"][0]["other"] = json!(1)),
        edited_index(|i| i["format_version"] = json!(2)),
        edited_index(|i| {
            i["entries"] = Value::Array(vec![i["entries"][0].clone(); MAX_WORLD_ATLAS_ENTRIES + 1]);
        }),
        [PACK, &[0]].concat(),
        include_bytes!("../fixtures/cooked-v1/finite.ypack").to_vec(),
        include_bytes!("../fixtures/cooked-v1/chunks-atlases.ypack").to_vec(),
    ] {
        assert!(LdtkAtlasWorldPack::open(&invalid).is_err());
    }
    let too_large = vec![0; MAX_WORLD_PACK_BYTES + 1];
    expect_limit(
        LdtkAtlasWorldPack::open(&too_large),
        "world pack bytes",
        MAX_WORLD_PACK_BYTES,
    );
}

#[test]
fn exactly_one_directory_and_every_referenced_png_are_required() {
    let foreign = decode_ypack(include_bytes!("../fixtures/cooked-v1/plan.ypack"))
        .unwrap()
        .pop()
        .unwrap();
    let open = LdtkAtlasWorldPack::open;
    for i in 0..5 {
        assert!(
            open(&altered(|e| {
                e.remove(i);
            }))
            .is_err()
        );
        assert!(open(&altered(|e| e.push(e[i].clone()))).is_err());
    }
    assert!(matches!(
        open(&altered(|e| e.push(foreign.clone()))),
        Err(WorldError::Map(MapCookError::Invalid(
            "PNG record count does not match the map"
        )))
    ));
    assert!(matches!(
        open(&altered(|e| e[4] = foreign)),
        Err(WorldError::Map(MapCookError::Invalid(
            "missing PNG for tileset fingerprint"
        )))
    ));
    for invalid in [
        altered(|e| e[2].artifact.manifest.dependencies.swap(0, 1)),
        altered(|e| e[0].artifact.manifest.dependency_fingerprints.swap(0, 1)),
        altered(|e| e[1].artifact.manifest.dependencies[2] = "Unlisted.ldtkl".into()),
        altered(|e| e[3].artifact.bytes[50] ^= 1),
        altered(|e| e[4].artifact.bytes[25] ^= 1),
        altered(|e| e[3].artifact.manifest.key.schema_version += 1),
        altered(|e| e[2].relative_path.push('x')),
    ] {
        assert!(open(&invalid).is_err());
    }
}

#[test]
fn rejects_invalid_region_tables_before_selecting_the_floor() {
    // Offsets from the end of the image URI. Recompute all outer checksums.
    for (offset, value, reason) in [
        (8, 7, "LDtk region size does not match level grid"),
        (16, 0, "empty world tileset"),
        (20, u32::MAX, "region outside atlas"),
        (32, 1, "region outside atlas"),
    ] {
        let bytes = altered_upper(|data| {
            let start = data.windows(8).position(|w| w == b"wide.png").unwrap() + 8 + offset;
            data[start..start + 4].copy_from_slice(&value.to_le_bytes());
        });
        assert!(matches!(
            LdtkAtlasWorldPack::open(&bytes),
            Err(WorldError::Level(iid, MapCookError::Invalid(message))) if iid == UPPER && message == reason
        ));
    }
}

#[test]
fn region_counts_must_fit_the_budget_and_the_remaining_bytes() {
    let change_count = |count: u32| {
        altered_upper(|data| {
            let i = data.windows(8).position(|w| w == b"wide.png").unwrap() + 8 + 16;
            data[i..i + 4].copy_from_slice(&count.to_le_bytes());
        })
    };
    assert!(matches!(
        LdtkAtlasWorldPack::open(&change_count(u32::MAX)),
        Err(WorldError::Level(iid, MapCookError::Limit { field: "atlas regions", limit: 262_144, .. }))
            if iid == UPPER
    ));
    assert!(matches!(
        LdtkAtlasWorldPack::open(&change_count(65_536)),
        Err(WorldError::Level(iid, MapCookError::Truncated)) if iid == UPPER
    ));
}

#[test]
fn verifies_image_links_on_unselected_floors_but_defers_cell_expansion() {
    let broken = altered_upper(|bytes| {
        let i = bytes.windows(8).position(|w| w == b"wide.png").unwrap();
        bytes[i..i + 8].copy_from_slice(b"none.png");
    });
    assert!(matches!(
        LdtkAtlasWorldPack::open(&broken),
        Err(WorldError::Level(iid, MapCookError::Invalid("world PNG missing from level dependencies")))
            if iid == UPPER
    ));
    let wrong_size = altered_upper(|bytes| {
        let i = bytes.windows(8).position(|w| w == b"wide.png").unwrap();
        bytes[i + 8..i + 12].copy_from_slice(&32u32.to_le_bytes());
    });
    assert!(matches!(
        LdtkAtlasWorldPack::open(&wrong_size),
        Err(WorldError::Texture(
            _,
            "inconsistent world PNG size or fingerprint"
        ))
    ));

    let cells = altered_upper(|bytes| {
        let i = bytes.windows(4).position(|w| w == b"Grid").unwrap();
        bytes[i + 4 + 16] = 0xff;
    });
    let pack = LdtkAtlasWorldPack::open(&cells).unwrap();
    let (textures, handles) = textures(&pack);
    let mut live = pack
        .bind_levels(&[LOWER], &textures, &handles, [1.; 2])
        .unwrap();
    let pos = live.activate_at_px(LOWER, [4., 4.]).unwrap();
    let failed = (|| -> Result<(), WorldError> {
        live = pack.bind_levels(&[UPPER], &textures, &handles, [1.; 2])?;
        Ok(())
    })();
    assert!(matches!(failed, Err(WorldError::Level(iid, _)) if iid == UPPER));
    assert_eq!(live.active_point(pos).unwrap().iid, LOWER);
    assert_eq!(live.visual_cells(), 12);
}
