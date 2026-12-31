use super::{COUNT_OFFSET, HEADER, SCHEMA, StaticSceneCookConfig};
use crate::{
    MeshSplitLimits, decode_imported_asset, encode_imported_asset,
    tests::{
        embedded_image_fixture_glb, static_preview_fixture_glb, triangle_and_line_fixture_glb,
        valid_triangle_glb,
    },
};
use yuyib_assets::{CookError, content_hash_blake3};
use yuyib_model::{MeshPrimitiveRef, ModelMaterialPolicy};

fn refresh(bytes: &mut [u8]) {
    let hash = content_hash_blake3(&bytes[COUNT_OFFSET..]);
    bytes[8..COUNT_OFFSET].copy_from_slice(hash.as_bytes());
}

#[test]
fn separate_format_round_trip_rejects_bad_signatures_versions_and_truncation() {
    let config = StaticSceneCookConfig::default();
    let source = valid_triangle_glb();
    let bytes = config.cook(&source, None).unwrap();
    assert_eq!(config.cook(&source, None).unwrap(), bytes);
    let (asset, report) = config.decode(&bytes).unwrap();
    assert_eq!(report.source_vertices, 3);
    assert_eq!(report.parts()[0].triangles, 0..1);
    assert!(!report.parts()[0].remapped);
    let blob = encode_imported_asset(&asset).unwrap();
    assert_eq!(&bytes[HEADER + 12..], blob);
    assert!(config.decode(&blob).is_err());
    assert!(decode_imported_asset(&bytes).is_err());
    assert!(config.decode(&source).is_err());
    for end in 0..bytes.len() {
        assert!(config.decode(&bytes[..end]).is_err(), "length {end}");
    }
    for i in [0, 8, COUNT_OFFSET, HEADER, bytes.len() - 1] {
        let mut bad = bytes.clone();
        bad[i] ^= 1;
        assert!(config.decode(&bad).is_err(), "byte {i}");
    }
    let mut bad = bytes.clone();
    bad[4..8].copy_from_slice(&(SCHEMA + 1).to_le_bytes());
    assert_eq!(
        config.decode(&bad),
        Err(CookError::SchemaMismatch {
            found: SCHEMA + 1,
            expected: SCHEMA
        })
    );
    let mut trailing = bytes;
    trailing.push(0);
    refresh(&mut trailing);
    assert!(config.decode(&trailing).is_err());
}

#[test]
fn recomputed_checksum_does_not_hide_invalid_layout_or_payload() {
    let config = StaticSceneCookConfig::default();
    let bytes = config.cook(&valid_triangle_glb(), None).unwrap();
    for (offset, value) in [
        (COUNT_OFFSET, u32::MAX),
        (COUNT_OFFSET, 0),
        (COUNT_OFFSET, 2),
        (HEADER, 2),
        (HEADER + 4, 1),
        (HEADER + 8, 0),
        (HEADER + 8, 2),
        (HEADER + 8, u32::MAX),
        (HEADER + 12, 0),
    ] {
        let mut bad = bytes.clone();
        bad[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        refresh(&mut bad);
        assert!(config.decode(&bad).is_err(), "byte {offset}, value {value}");
    }
}

#[test]
fn strict_build_requires_complete_embedded_geometry_and_bound_materials() {
    let config = StaticSceneCookConfig::default();
    assert!(config.cook(&triangle_and_line_fixture_glb(), None).is_err());
    assert!(config.cook(&static_preview_fixture_glb(), None).is_err());
    let missing = ModelMaterialPolicy::new().remap_to_named([MeshPrimitiveRef::mesh(0)], "absent");
    assert!(config.cook(&valid_triangle_glb(), Some(&missing)).is_err());
    let external = br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"grid.bin","byteLength":4}]}"#;
    assert!(config.cook(external, None).is_err());
    let mut limited = config;
    limited.max_bytes = valid_triangle_glb().len() - 1;
    assert!(limited.cook(&valid_triangle_glb(), None).is_err());
}

#[test]
fn validate_all_hierarchies_before_writing_and_after_decoding() {
    let config = StaticSceneCookConfig::default();
    let source = crate::tests::scene_fixture_json(true, true);
    let bytes = config.cook(source.as_bytes(), None).unwrap();
    let (mut asset, _) = config.decode(&bytes).unwrap();
    assert_eq!(asset.scene.nodes().len(), 3);
    let external = source.replace(
        r#""meshes":["#,
        r#""images":[{"uri":"wall.png"}],"textures":[{"source":0}],"meshes":["#,
    );
    assert!(config.cook(external.as_bytes(), None).is_err());
    for (field, replacement) in [
        (r#""camera":0"#, r#""camera":0,"children":[0]"#),
        (r#""name":"SunNode""#, r#""name":"SunNode","children":[1]"#),
        (r#""name":"SunNode""#, r#""name":"SunNode","children":[2]"#),
    ] {
        let bad = source.replace(field, replacement);
        assert_ne!(bad, source);
        assert!(config.cook(bad.as_bytes(), None).is_err(), "{replacement}");
    }
    let rejected = |asset: &crate::ImportedAsset| {
        let mut invalid = bytes[..HEADER + 12].to_vec();
        invalid.extend(encode_imported_asset(asset).unwrap());
        refresh(&mut invalid);
        assert!(config.decode(&invalid).is_err());
    };
    asset.scene.nodes[2].children.push(crate::NodeIndex::new(2));
    rejected(&asset);
    asset.scene.nodes[2].children.clear();
    asset.scene.scenes[0].roots.push(crate::NodeIndex::new(0));
    rejected(&asset);
    asset.scene.scenes[0].roots.pop();
    let crate::LocalTransform::Matrix { column_major } = &mut asset.scene.nodes[0].local_transform
    else {
        panic!("missing matrix");
    };
    column_major[12] = f32::NAN;
    rejected(&asset);
}

#[test]
fn enforces_byte_image_and_mesh_limits_when_reading() {
    let config = StaticSceneCookConfig::default();
    let bytes = config
        .cook(&embedded_image_fixture_glb(false), None)
        .unwrap();
    let mut exact = config;
    exact.max_bytes = bytes.len();
    exact.import.max_embedded_image_bytes = 4;
    exact.split = MeshSplitLimits {
        max_parts: 1,
        max_bytes_per_part: 48,
        ..MeshSplitLimits::default()
    };
    assert!(exact.decode(&bytes).is_ok());
    let mut image = exact;
    image.import.max_embedded_image_bytes -= 1;
    assert!(image.decode(&bytes).is_err());
    let mut geometry = exact;
    geometry.split.max_bytes_per_part -= 1;
    assert!(geometry.decode(&bytes).is_err());
    let mut input = exact;
    input.import.max_vertices = 2;
    assert!(input.decode(&bytes).is_err());
    exact.max_bytes -= 1;
    assert!(exact.decode(&bytes).is_err());
}
