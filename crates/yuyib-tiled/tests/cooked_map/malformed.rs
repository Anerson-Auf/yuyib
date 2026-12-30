use yuyib_2d::{PixelPoint, TextureSize};
use yuyib_assets::{ImportSource, content_hash_blake3};
use yuyib_game_2d::TileFlip2d;
use yuyib_tiled::{
    ExternalLdtkLevelBytes, ImportedTileAnimation2d, ImportedTiledMap, ImportedTiledTileset2d,
    ImportedTiledVisualLayer2d, LdtkProjectImporter, TiledImportError, TiledImportLimits,
    cook::{MapCookError, decode_map, encode_map},
};

use super::{LEVEL, PROJECT, TMJ, TSJ, ldtk, tiled, window};

// Schema 1 header, followed by a zero marker for standalone maps.
const HEADER: usize = 12 + b"blake3:".len() + 64;
const GRID: usize = HEADER + 1 + 8;

fn reseal(bytes: &mut [u8]) {
    let (header, payload) = bytes.split_at_mut(HEADER);
    header[8..12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    header[12..].copy_from_slice(content_hash_blake3(payload).as_bytes());
}

fn after(bytes: &[u8], marker: &[u8]) -> usize {
    bytes
        .windows(marker.len())
        .position(|v| v == marker)
        .unwrap()
        + marker.len()
}

fn reject(original: &[u8], offset: usize, patch: &[u8]) -> MapCookError {
    let mut bytes = original.to_vec();
    bytes[offset..offset + patch.len()].copy_from_slice(patch);
    reseal(&mut bytes);
    decode_map(&bytes).unwrap_err()
}

#[test]
fn rejects_bad_magic_version_digest_trailing_data_and_every_truncation() {
    let bytes = encode_map(&window()).unwrap();
    let mut bad = bytes.clone();
    bad[0] = 0;
    assert!(matches!(
        decode_map(&bad),
        Err(MapCookError::Invalid("magic"))
    ));
    bad = bytes.clone();
    bad[4..8].copy_from_slice(&99u32.to_le_bytes());
    assert!(matches!(decode_map(&bad), Err(MapCookError::Schema(99))));
    bad = bytes.clone();
    bad[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        decode_map(&bad),
        Err(MapCookError::Limit {
            field: "payload bytes",
            ..
        })
    ));
    bad = bytes.clone();
    bad[GRID] ^= 1;
    assert!(matches!(decode_map(&bad), Err(MapCookError::Checksum)));
    bad = bytes.clone();
    bad.push(0);
    assert!(matches!(
        decode_map(&bad),
        Err(MapCookError::Invalid("trailing bytes"))
    ));
    reseal(&mut bad);
    assert!(matches!(
        decode_map(&bad),
        Err(MapCookError::Invalid("trailing payload"))
    ));
    for n in 0..bytes.len() {
        assert!(matches!(
            decode_map(&bytes[..n]),
            Err(MapCookError::Truncated)
        ));
        if n >= HEADER {
            let mut shortened = bytes[..n].to_vec();
            reseal(&mut shortened);
            assert!(
                decode_map(&shortened).is_err(),
                "accepted prefix of length {n}"
            );
        }
    }
}

#[test]
fn counts_are_bounded_before_reserving_even_with_a_valid_checksum() {
    let bytes = encode_map(&window()).unwrap();
    let atlas = after(&bytes, b"atlas.png");
    let face = after(&bytes, b"face");
    let shapes = after(&bytes, b"shapes");
    let limits = [
        (GRID, 16_777_217, "visual cells"),
        (GRID + 16, 257, "visual layers"),
        (GRID + 20, 65, "tilesets"),
        (GRID + 24, u32::MAX, "image URI bytes"),
        (after(&bytes, b"shapes") - 10, u32::MAX, "string bytes"),
        (atlas + 16, 262_145, "atlas regions"),
        (shapes + 13, 16_385, "objects per layer"),
        (face + 22, 65, "path points"),
        (face + 26 + 3 * 8, 257, "properties per object"),
    ];
    for (offset, value, expected) in limits {
        let error = reject(&bytes, offset, &value.to_le_bytes());
        assert!(
            matches!(error, MapCookError::Limit { field, .. } if field == expected),
            "{expected} got {error}"
        );
    }
    assert!(matches!(
        reject(&bytes, GRID - 8, &i32::MAX.to_le_bytes()),
        MapCookError::Invalid(_)
    ));
    assert!(matches!(
        reject(&bytes, GRID, &1024u32.to_le_bytes()),
        MapCookError::Truncated
    ));
    assert!(matches!(
        reject(&bytes, atlas + 16, &262_144u32.to_le_bytes()),
        MapCookError::Truncated
    ));
}

#[test]
fn rejects_noncanonical_cells_masks_atlas_bounds_and_invalid_frames() {
    let bytes = encode_map(&window()).unwrap();
    let atlas = after(&bytes, b"atlas.png");
    let cells = after(&bytes, b"base") + 16;
    let mask = cells + 6;
    let frames = mask + 1 + 4 + 4 + 4;
    for (offset, value) in [
        (GRID + 8, 0u32),
        (atlas, 15),
        (atlas + 20, u32::MAX),
        (cells - 8, f32::NAN.to_bits()),
        (cells, 3 << 3),
        (cells, 1),
        (frames - 8, 2),
        (frames, 2),
        (frames + 4, 0),
    ] {
        assert!(matches!(
            reject(&bytes, offset, &value.to_le_bytes()),
            MapCookError::Invalid(_)
        ));
    }
    assert!(matches!(
        reject(&bytes, mask, &[0x80]),
        MapCookError::Invalid("collision mask padding")
    ));
    assert!(matches!(
        reject(&bytes, frames - 4, &65u32.to_le_bytes()),
        MapCookError::Limit { .. }
    ));
}

#[test]
fn two_atlases_cannot_disagree_on_the_size_of_one_host_texture() {
    let bad = std::str::from_utf8(TSJ)
        .unwrap()
        .replace("signs.png", "ground.png");
    let map = tiled(TMJ, "signs.tsj", bad.as_bytes());
    assert!(matches!(
        encode_map(&map),
        Err(MapCookError::Invalid(
            "conflicting image dimensions for one URI"
        ))
    ));

    let bytes = encode_map(&ldtk()).unwrap();
    let uri = after(&bytes, b"b.png") - 5;
    assert!(matches!(
        reject(&bytes, uri, b"a"),
        MapCookError::Invalid("conflicting image dimensions for one URI")
    ));
}

#[test]
fn rejects_malformed_object_flags_shapes_values_and_references() {
    let bytes = encode_map(&tiled(TMJ, "signs.tsj", TSJ)).unwrap();
    let sign_shape = after(&bytes, b"waypoint") + 1 + 16;
    let speed = after(&bytes, b"speed");
    for (offset, patch) in [
        (after(&bytes, b"markers"), 3u32.to_le_bytes().as_slice()),
        (after(&bytes, b"waypoint"), &[2]),
        (sign_shape, &[6]),
        (sign_shape + 1, &[0, 0, 0, 0]),
        (sign_shape + 1, &0x1000_0012u32.to_le_bytes()),
        (sign_shape + 5, &4u32.to_le_bytes()),
        (sign_shape + 9, &[9]),
        (sign_shape + 10, &f32::INFINITY.to_le_bytes()),
        (speed, &[7]),
        (speed + 1, &f64::NAN.to_le_bytes()),
        (after(&bytes, b"East") - 1, &[255]),
    ] {
        assert!(
            matches!(reject(&bytes, offset, patch), MapCookError::Invalid(_)),
            "offset {offset}"
        );
    }
}

#[test]
fn accepted_payload_mutations_roundtrip_bit_exactly() {
    for map in [tiled(TMJ, "signs.tsj", TSJ), ldtk(), window()] {
        let bytes = encode_map(&map).unwrap();
        for index in HEADER + 1..bytes.len() {
            let mut changed = bytes.clone();
            changed[index] ^= 0xff;
            reseal(&mut changed);
            if let Ok(value) = decode_map(&changed) {
                assert_eq!(encode_map(&value).unwrap(), changed, "offset {index}");
            }
        }
    }
}

#[test]
fn writer_checks_authored_parts_and_limits_amplification_at_bind_time() {
    let mut invalid = window();
    invalid.replace_local_tiles(&[(0, 42)]);
    assert!(matches!(
        encode_map(&invalid),
        Err(MapCookError::Invalid(_))
    ));
    let invalid = window().with_tile_animations(vec![ImportedTileAnimation2d {
        base_region: 0,
        frames: vec![(1, 0)],
    }]);
    assert!(matches!(
        encode_map(&invalid),
        Err(MapCookError::Invalid(_))
    ));

    let layer =
        ImportedTiledVisualLayer2d::new("x", vec![Some(0)], vec![TileFlip2d::NONE]).unwrap();
    let atlas = ImportedTiledTileset2d::new(
        "big.png",
        [16_385, 1],
        (0..16_385).map(|x| PixelPoint { x, y: 0 }).collect(),
        TextureSize::new(1, 1).unwrap(),
        0,
    );
    let map = ImportedTiledMap::assemble(
        [1, 1],
        [1, 1],
        vec![atlas],
        vec![layer; 256],
        vec![false],
        vec![],
    )
    .unwrap();
    assert!(matches!(
        encode_map(&map),
        Err(MapCookError::Limit {
            limit: 4_194_304,
            ..
        })
    ));
}

#[test]
fn ldtk_checks_grid_stride_and_source_row_before_cooking() {
    let read = |project: &[u8], level: &[u8], limits| {
        LdtkProjectImporter::new(limits)
            .unwrap()
            .import_project_with_external_levels(
                ImportSource::new("atlas.ldtk", project),
                Some("Lab"),
                &[ExternalLdtkLevelBytes::new("Lab.ldtkl", level)],
            )
            .unwrap_err()
    };
    let text = std::str::from_utf8(LEVEL).unwrap();
    let wide = text.replace(r#""__cWid": 2"#, r#""__cWid": 4294967295"#);
    let limits = TiledImportLimits::default();
    assert!(matches!(
        read(PROJECT, wide.as_bytes(), limits),
        TiledImportError::GridOutOfLimits { .. }
    ));
    assert!(matches!(
        read(
            PROJECT,
            wide.as_bytes(),
            TiledImportLimits {
                max_width: u32::MAX,
                ..limits
            }
        ),
        TiledImportError::Unsupported("ldtk map exceeds cell budget")
    ));
    assert!(matches!(
        read(
            PROJECT,
            LEVEL,
            TiledImportLimits {
                max_layer_name_bytes: 2,
                ..limits
            }
        ),
        TiledImportError::LayerName
    ));
    let invalid_row = text.replace("[11, 1]", "[11, 11]");
    // Would otherwise address region 3 from the other atlas.
    assert!(matches!(
        read(PROJECT, invalid_row.as_bytes(), limits),
        TiledImportError::Unsupported("ldtk tile src outside tileset")
    ));
    let bad_stride = std::str::from_utf8(PROJECT)
        .unwrap()
        .replace(r#""spacing": 2"#, r#""spacing": 4294967295"#);
    assert!(matches!(
        read(bad_stride.as_bytes(), LEVEL, limits),
        TiledImportError::Unsupported("ldtk tileset stride overflow")
    ));
}
