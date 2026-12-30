//! Round trips and failure cases for portable single-atlas Tiled maps.

use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{Assets, ImportSource, content_hash_blake3, decode_ypack, encode_ypack};
use yuyib_tiled::{
    TiledImportLimits,
    cook::{
        MapCookError,
        atlas::{MAX_PNG_BYTES, cook_atlas_pack, decode_atlas_pack},
    },
};

const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0xDA, 0x63, 0xFC, 0xCF, 0xC0, 0x50,
    0x0F, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xA9, 0x8C, 0x21, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

const MAP: &[u8] = br#"{
  "type":"map","orientation":"orthogonal","infinite":false,
  "width":2,"height":1,"tilewidth":1,"tileheight":1,
  "tilesets":[{"firstgid":1,"name":"tiles","columns":1,"tilecount":1,
    "tilewidth":1,"tileheight":1,"image":"tiles.png","imagewidth":1,"imageheight":1}],
  "layers":[{"type":"tilelayer","name":"floor","width":2,"height":1,"data":[1,1]},
            {"type":"tilelayer","name":"walls","width":2,"height":1,"data":[0,1]}]
}"#;
const TMX: &[u8] =
    br#"<map orientation="orthogonal" width="2" height="1" tilewidth="1" tileheight="1">
 <tileset firstgid="1" name="tiles" tilewidth="1" tileheight="1" tilecount="1" columns="1">
  <image source="tiles.png" width="1" height="1"/>
 </tileset>
 <layer name="floor" width="2" height="1"><data encoding="csv">1,1</data></layer>
 <layer name="walls" width="2" height="1"><data encoding="csv">0,1</data></layer>
</map>"#;

fn cook(png: &[u8]) -> Result<Vec<u8>, MapCookError> {
    cook_atlas_pack(
        ImportSource::new("plan.tmj", MAP),
        ImportSource::new("tiles.png", png),
        TiledImportLimits::default(),
    )
}

#[test]
fn tmx_and_json_are_portable_in_either_entry_order() {
    let json = cook(TINY_PNG).unwrap();
    let xml = cook_atlas_pack(
        ImportSource::new("plan.tmx", TMX),
        ImportSource::new("tiles.png", TINY_PNG),
        TiledImportLimits::default(),
    )
    .unwrap();
    assert_eq!(json, cook(TINY_PNG).unwrap());
    for bytes in [json, xml] {
        let mut entries = decode_ypack(&bytes).unwrap();
        assert_eq!(entries.len(), 2);
        entries.reverse();
        for pack in [bytes, encode_ypack(&entries).unwrap()] {
            let mut loaded = decode_atlas_pack(&pack).unwrap();
            assert_eq!(loaded.png, TINY_PNG);
            assert_eq!(loaded.map.grid(), [2, 1]);
            assert_eq!(loaded.map.image_uri(), "tiles.png");
            assert_eq!(loaded.map.image_pixel_size(), [1, 1]);
            assert_eq!(loaded.map.visual_layers()[1].cells(), [None, Some(0)]);
            loaded
                .map
                .apply_collision_layers("walls", Some("floor"))
                .unwrap();
            let mut textures = Assets::new();
            let handle = textures.insert(Texture::new(TextureSize::new(1, 1).unwrap()));
            let bound = loaded.map.bind_texture(handle).unwrap();
            assert_eq!(bound.collision().solid(), [false, true]);
        }
    }
}

#[test]
fn rejects_missing_wrong_or_oversized_png_before_publication() {
    assert!(matches!(
        cook_atlas_pack(
            ImportSource::new("plan.tmj", MAP),
            ImportSource::new("other.png", TINY_PNG),
            TiledImportLimits::default()
        ),
        Err(MapCookError::MissingDependency(_))
    ));
    let mut invalid = TINY_PNG.to_vec();
    invalid[19] = 2;
    assert!(cook(&invalid).is_err());
    for len in 23..33 {
        assert!(cook(&TINY_PNG[..len]).is_err(), "partial IHDR, {len} bytes");
    }
    assert!(matches!(
        cook(&vec![0; MAX_PNG_BYTES + 1]),
        Err(MapCookError::Limit {
            field: "PNG bytes",
            ..
        })
    ));
}

#[test]
fn independent_archive_hashes_do_not_replace_the_map_dependency_check() {
    let mut entries = decode_ypack(&cook(TINY_PNG).unwrap()).unwrap();
    let texture = &mut entries[1];
    texture.artifact.bytes[48] ^= 1;
    let key = &mut texture.artifact.manifest.key;
    key.content_hash = content_hash_blake3(&texture.artifact.bytes);
    texture.relative_path = key.relative_path();
    let substituted = encode_ypack(&entries).unwrap();
    assert!(decode_ypack(&substituted).is_ok());
    assert!(matches!(
        decode_atlas_pack(&substituted),
        Err(MapCookError::Invalid(
            "expected a single matching atlas dependency"
        ))
    ));
}

#[test]
fn validates_count_paths_versions_and_pack_integrity() {
    let mut bytes = cook(TINY_PNG).unwrap();
    let entries = decode_ypack(&bytes).unwrap();
    let reject = |set: &[_]| assert!(decode_atlas_pack(&encode_ypack(set).unwrap()).is_err());
    reject(&entries[..1]);
    reject(&[entries[0].clone(), entries[0].clone()]);
    let mut third = entries.clone();
    third.push(entries[1].clone());
    reject(&third);
    let mut bad = entries.clone();
    bad[0].relative_path = "other.ycook".into();
    reject(&bad);
    let mut bad = entries;
    bad[1].artifact.manifest.key.schema_version += 1;
    bad[1].relative_path = bad[1].artifact.manifest.key.relative_path();
    reject(&bad);
    *bytes.last_mut().unwrap() ^= 1;
    assert!(matches!(
        decode_atlas_pack(&bytes),
        Err(MapCookError::Pack(_))
    ));
    assert!(decode_atlas_pack(&bytes[..bytes.len() - 1]).is_err());
}

fn edit_index(bytes: &[u8], edit: impl FnOnce(&mut [serde_json::Value])) -> Vec<u8> {
    let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let (index, payload) = bytes[12..].split_at(len);
    let mut index: serde_json::Value = serde_json::from_slice(index).unwrap();
    edit(index["entries"].as_array_mut().unwrap());
    let index = serde_json::to_vec(&index).unwrap();
    let mut output = bytes[..8].to_vec();
    output.extend(u32::try_from(index.len()).unwrap().to_le_bytes());
    output.extend(index);
    output.extend(payload);
    output
}

#[test]
fn records_cover_the_payload_regardless_of_index_order() {
    let pack = cook(TINY_PNG).unwrap();
    let reversed = edit_index(&pack, <[serde_json::Value]>::reverse);
    assert_eq!(decode_atlas_pack(&reversed).unwrap().png, TINY_PNG);
    for (field, value) in [
        ("byte_offset", 0),
        ("byte_offset", u64::MAX),
        ("byte_length", 0),
        ("byte_length", u64::MAX),
    ] {
        let invalid = edit_index(&pack, |entries| {
            entries[1][field] = value.into();
        });
        assert!(decode_atlas_pack(&invalid).is_err());
    }
    let mut gap = edit_index(&pack, |entries| {
        let offset = entries[1]["byte_offset"].as_u64().unwrap();
        entries[1]["byte_offset"] = (offset + 1).into();
    });
    gap.insert(gap.len() - TINY_PNG.len(), 0);
    let mut trailing = pack;
    trailing.push(0);
    for invalid in [gap, trailing] {
        assert!(decode_ypack(&invalid).is_ok());
        assert!(decode_atlas_pack(&invalid).is_err());
    }
}

#[test]
fn checks_declared_sizes_before_reading_the_artifacts() {
    let pack = cook(TINY_PNG).unwrap();
    for (i, field, limit) in [
        (0, "YMAP bytes", 32 * 1024 * 1024),
        (1, "PNG bytes", MAX_PNG_BYTES),
    ] {
        let invalid = edit_index(&pack, |entries| {
            entries[i]["byte_length"] = (limit + 1).into();
        });
        assert!(matches!(
            decode_atlas_pack(&invalid),
            Err(MapCookError::Limit { field: name, actual, limit: max })
                if name == field && max == limit && actual == limit + 1
        ));
    }
}
