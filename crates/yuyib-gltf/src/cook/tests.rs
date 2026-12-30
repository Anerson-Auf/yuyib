use super::{
    cook_key_for_gltf_source, decode_imported_asset, encode_imported_asset,
    import_scene_bytes_cached, import_scene_bytes_cached_at,
};
use crate::{
    GltfAssetImporter, ImportError, ImportOptions, ImportedAsset, ImportedScene,
    import_diagnostics, import_scene_bytes_embedded, import_scene_bytes_with_base_path,
    tests::triangle_and_line_fixture_glb,
};
use base64::Engine as _;
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};
use yuyib_assets::{
    AssetImporter, CookCache, CookCacheError, CookError, CookManifest, CookedArtifact,
    ImportDiagnosticSeverity, ImportSource,
};
use yuyib_model::Model;

fn triangle_gltf() -> String {
    let bytes = [
        0, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 0, 0,
    ];
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"uri":"data:application/octet-stream;base64,{encoded}","byteLength":44}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":6}},{{"buffer":0,"byteOffset":8,"byteLength":36}}],"accessors":[{{"bufferView":0,"componentType":5123,"count":3,"type":"SCALAR"}},{{"bufferView":1,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":1}},"indices":0}}]}}]}}"#
    )
}

fn temp_root(label: &str) -> std::path::PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time")
        .as_nanos();
    std::env::temp_dir().join(format!("yuyib_gltf_cook_{label}_{stamp}"))
}

#[test]
fn round_trip_preserves_cube_model_and_scene() {
    let asset = ImportedAsset {
        model: Model::cube(0.5).expect("cube"),
        scene: ImportedScene::default(),
        report: Default::default(),
    };
    let decoded =
        decode_imported_asset(&encode_imported_asset(&asset).expect("encode")).expect("decode");
    assert_eq!(decoded, asset);
}

#[test]
fn preview_report_survives_memory_and_both_disk_routes() {
    let source = triangle_and_line_fixture_glb();
    let options = ImportOptions::skeletal_preview();
    let direct = import_scene_bytes_embedded(&source, options).unwrap();
    assert_eq!(direct.model.meshes()[0].primitives().len(), 1);
    assert_eq!(direct.report().skipped_primitive_count(), 1);
    let original = GltfAssetImporter::new(options)
        .import(ImportSource::new("mixed.glb", &source))
        .unwrap();
    assert_eq!(original.asset, direct);
    assert!(
        original
            .diagnostics
            .iter()
            .any(|d| d.code == "gltf-skipped-primitives"
                && d.severity == ImportDiagnosticSeverity::Warning)
    );
    let bytes = encode_imported_asset(&direct).unwrap();
    let decoded = decode_imported_asset(&bytes).unwrap();
    assert_eq!(decoded.report(), direct.report());
    assert_eq!(import_diagnostics(&decoded), original.diagnostics);
    assert_eq!(decoded, direct);

    let root = temp_root("preview");
    fs::create_dir_all(&root).unwrap();
    for path_aware in [false, true] {
        let folder = root.join(if path_aware { "local" } else { "embedded" });
        for expected_hit in [false, true] {
            let cache = CookCache::new(&folder);
            let (asset, hit) = if path_aware {
                import_scene_bytes_cached_at(&source, &root, options, &cache)
            } else {
                import_scene_bytes_cached(&source, options, &cache)
            }
            .unwrap();
            assert_eq!(hit, expected_hit);
            assert_eq!(import_diagnostics(&asset), original.diagnostics);
            assert_eq!(asset, direct);
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn second_import_uses_disk_cache() {
    let root = temp_root("hit");
    let cache = CookCache::new(&root);
    let source = triangle_gltf();
    let options = ImportOptions::default();

    let (first, hit) =
        import_scene_bytes_cached(source.as_bytes(), options, &cache).expect("cache miss");
    assert!(!hit);
    let (second, hit) =
        import_scene_bytes_cached(source.as_bytes(), options, &cache).expect("cache hit");
    assert!(hit);
    assert_eq!(first, second);
    assert!(first.report().is_complete());
    assert_eq!(
        first,
        import_scene_bytes_embedded(source.as_bytes(), options).unwrap()
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn changing_one_dependency_only_rebuilds_its_own_entry() {
    let root = temp_root("deps");
    fs::create_dir_all(&root).expect("root");
    let cache = CookCache::new(root.join("cache"));
    let bin_path = root.join("geom.bin");
    let bin_v1 = [
        0_u8, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 0, 0,
    ];
    fs::write(&bin_path, bin_v1).expect("bin v1");

    let json = br#"{"asset":{"version":"2.0"},"images":[{"uri":"paint.png"}],"buffers":[{"uri":"geom.bin","byteLength":44}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":6},{"buffer":0,"byteOffset":8,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5123,"count":3,"type":"SCALAR"},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],"meshes":[{"primitives":[{"attributes":{"POSITION":1},"mode":0},{"attributes":{"POSITION":1},"indices":0}]}]}"#;
    let options = ImportOptions::skeletal_preview();
    let key = cook_key_for_gltf_source(json, &options);
    let load = |expected_hit| {
        let direct = import_scene_bytes_with_base_path(json, &root, options).unwrap();
        let (asset, hit) = import_scene_bytes_cached_at(json, &root, options, &cache).unwrap();
        assert_eq!(hit, expected_hit);
        assert_eq!(asset, direct);
        assert_eq!(asset.report().skipped_primitive_count(), 1);
        assert_eq!(
            asset.report().skipped_primitives()[0].mode(),
            gltf::mesh::Mode::Points
        );
        asset
    };

    let independent = triangle_and_line_fixture_glb();
    assert!(
        !import_scene_bytes_cached(&independent, options, &cache)
            .unwrap()
            .1
    );
    let first = load(false);
    assert_eq!(load(true), first);
    let before = cache.get(&key).unwrap().unwrap().manifest;
    assert_eq!(before.dependencies, ["geom.bin", "paint.png"]);

    let mut bin_v2 = bin_v1;
    bin_v2[22] = 64;
    fs::write(&bin_path, bin_v2).unwrap();
    let updated = load(false);
    assert_ne!(first.model, updated.model);
    assert_eq!(first.report(), updated.report());
    assert_eq!(load(true), updated);

    let image = root.join("paint.png");
    // Даже файл с прежним значением маркера отсутствия меняет зависимость.
    for bytes in [b"__yuyib_missing_optional__".as_slice(), b"second"] {
        fs::write(&image, bytes).unwrap();
        assert_eq!(load(false), updated);
        assert_eq!(load(true), updated);
    }
    fs::remove_file(image).unwrap();
    assert_eq!(load(false), updated);
    assert_eq!(load(true), updated);
    assert!(
        import_scene_bytes_cached(&independent, options, &cache)
            .unwrap()
            .1
    );

    // Для источника с внешним буфером нужен путь даже после заполнения кэша.
    assert!(import_scene_bytes_cached(json, options, &cache).is_err());
    fs::remove_file(bin_path).unwrap();
    let err = import_scene_bytes_cached_at(json, &root, options, &cache).unwrap_err();
    assert!(matches!(
        err.downcast_ref::<ImportError>(),
        Some(ImportError::ReadBuffer { .. })
    ));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn embedded_first_does_not_hide_unresolved_image_dependencies() {
    let source = triangle_gltf().replace(
        r#""meshes":"#,
        r#""images":[{"uri":"paint.png"}],"meshes":"#,
    );
    let options = ImportOptions::default();
    let root = temp_root("optional");
    fs::create_dir(&root).unwrap();
    let cache = CookCache::new(root.join("cache"));
    let (direct, first_hit) =
        import_scene_bytes_cached(source.as_bytes(), options, &cache).unwrap();
    assert!(!first_hit);
    assert!(
        import_scene_bytes_cached(source.as_bytes(), options, &cache)
            .unwrap()
            .1
    );
    let path_load =
        || import_scene_bytes_cached_at(source.as_bytes(), &root, options, &cache).unwrap();
    let (resolved, hit) = path_load();
    assert!(!hit);
    assert_eq!(resolved, direct);
    assert!(path_load().1);
    fs::write(root.join("paint.png"), b"image bytes").unwrap();
    let (updated, hit) = path_load();
    assert!(!hit);
    assert_eq!(updated, direct);
    assert_eq!(
        import_scene_bytes_cached(source.as_bytes(), options, &cache)
            .unwrap()
            .0,
        direct
    );
    assert!(path_load().1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn legacy_schema_has_a_separate_key_and_must_be_reimported() {
    let source = triangle_and_line_fixture_glb();
    let options = ImportOptions::skeletal_preview();
    let direct = import_scene_bytes_embedded(&source, options).unwrap();
    let key = cook_key_for_gltf_source(&source, &options);
    assert_eq!(key.schema_version, 2);
    let mut old = key.clone();
    old.schema_version = 1;
    assert_ne!(old.relative_path(), key.relative_path());
    let mut bytes = 1_u32.to_le_bytes().to_vec();
    bincode::serialize_into(&mut bytes, &direct).unwrap();
    assert_eq!(
        decode_imported_asset(&bytes).unwrap_err(),
        CookError::SchemaMismatch {
            found: 1,
            expected: 2
        }
    );
    let root = temp_root("legacy");
    let cache = CookCache::new(&root);
    let legacy = CookedArtifact {
        bytes,
        manifest: CookManifest {
            key: old,
            dependencies: vec![],
            dependency_fingerprints: vec![],
        },
    };
    cache.put(&legacy).unwrap();
    let (fresh, hit) = import_scene_bytes_cached(&source, options, &cache).unwrap();
    assert!(!hit);
    assert_eq!(fresh, direct);
    assert_eq!(cache.get(&legacy.manifest.key).unwrap().unwrap(), legacy);
    assert!(cache.get(&key).unwrap().is_some());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn verified_hit_does_not_parse_source_and_malformed_blobs_never_succeed() {
    let source = b"parser must not run on a hit";
    let options = ImportOptions::skeletal_preview();
    let root = temp_root("source_only");
    let cache = CookCache::new(&root);
    let direct = import_scene_bytes_embedded(&triangle_and_line_fixture_glb(), options).unwrap();
    let key = cook_key_for_gltf_source(source, &options);
    let mut artifact = CookedArtifact {
        bytes: encode_imported_asset(&direct).unwrap(),
        manifest: CookManifest {
            key,
            dependencies: vec![],
            dependency_fingerprints: vec![],
        },
    };
    cache.put(&artifact).unwrap();
    let load = |with_base| {
        if with_base {
            import_scene_bytes_cached_at(source, &root, options, &cache)
        } else {
            import_scene_bytes_cached(source, options, &cache)
        }
    };
    for with_base in [false, true] {
        let (asset, hit) = load(with_base).unwrap();
        assert!(hit);
        assert_eq!(asset, direct);
    }

    artifact.bytes.pop();
    fs::write(
        root.join(artifact.manifest.key.relative_path()),
        &artifact.bytes,
    )
    .unwrap();
    let err = load(false).unwrap_err();
    assert!(matches!(
        err.downcast_ref::<CookCacheError>(),
        Some(CookCacheError::ArtifactHashMismatch { .. })
    ));
    cache.put(&artifact).unwrap();
    for with_base in [false, true] {
        let err = load(with_base).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<CookError>(),
            Some(CookError::Decode(_))
        ));
    }
    artifact.bytes[..4].copy_from_slice(&1_u32.to_le_bytes());
    cache.put(&artifact).unwrap();
    let err = load(true).unwrap_err();
    assert!(matches!(
        err.downcast_ref::<CookError>(),
        Some(CookError::SchemaMismatch {
            found: 1,
            expected: 2
        })
    ));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unsupported_only_preview_never_caches_an_empty_success() {
    let source = triangle_gltf().replace(r#""indices":0"#, r#""indices":0,"mode":0"#);
    let bytes = source.as_bytes();
    let options = ImportOptions::skeletal_preview();
    let root = temp_root("only_points");
    fs::create_dir(&root).unwrap();
    let cache = CookCache::new(&root);
    let expected = import_scene_bytes_embedded(bytes, options).unwrap_err();
    assert!(matches!(
        expected,
        ImportError::NoRenderableTrianglePrimitives { skipped: 1 }
    ));
    let err = import_scene_bytes_cached(bytes, options, &cache).unwrap_err();
    assert!(
        matches!(err.downcast_ref::<CookCacheError>(), Some(CookCacheError::Cook(message)) if message == &expected.to_string())
    );
    let err = import_scene_bytes_cached_at(bytes, &root, options, &cache).unwrap_err();
    assert!(matches!(
        err.downcast_ref::<ImportError>(),
        Some(ImportError::NoRenderableTrianglePrimitives { skipped: 1 })
    ));
    assert!(
        cache
            .get(&cook_key_for_gltf_source(bytes, &options))
            .unwrap()
            .is_none()
    );
    fs::remove_dir(root).unwrap();
}

#[test]
fn a_preview_hit_cannot_bypass_strict_policy_or_tighter_import_limits() {
    let source = triangle_and_line_fixture_glb();
    let root = temp_root("limits");
    let cache = CookCache::new(&root);
    let options = ImportOptions::skeletal_preview();
    let (preview, hit) = import_scene_bytes_cached(&source, options, &cache).unwrap();
    assert!(!hit);
    assert!(!preview.report().is_complete());
    let mut smaller = options;
    smaller.limits.max_vertices = 2;
    for forbidden in [ImportOptions::default(), smaller] {
        let denied_key = cook_key_for_gltf_source(&source, &forbidden);
        assert_ne!(denied_key, cook_key_for_gltf_source(&source, &options));
        assert!(import_scene_bytes_cached(&source, forbidden, &cache).is_err());
        let err = import_scene_bytes_cached_at(&source, &root, forbidden, &cache).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ImportError>(),
            Some(ImportError::UnsupportedPrimitiveMode { .. } | ImportError::LimitExceeded { .. })
        ));
        assert!(cache.get(&denied_key).unwrap().is_none());
    }
    assert!(
        import_scene_bytes_cached(&source, options, &cache)
            .unwrap()
            .1
    );
    fs::remove_dir_all(root).unwrap();
}
