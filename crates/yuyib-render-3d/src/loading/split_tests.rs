use super::*;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use yuyib_model::{MeshPrimitiveRef, MeshSplitError};

const JSON: &str = r#"{
    "asset":{"version":"2.0"},
    "buffers":[{"byteLength":78}],
    "bufferViews":[{"buffer":0,"byteLength":60},{"buffer":0,"byteOffset":60,"byteLength":18}],
    "accessors":[
        {"bufferView":0,"componentType":5126,"count":5,"type":"VEC3","min":[0,0,0],"max":[2,1,0]},
        {"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"},
        {"bufferView":1,"byteOffset":12,"componentType":5123,"count":3,"type":"SCALAR"}
    ],
    "materials":[{"name":"base"},{"name":"edge"},{"name":"surface"}],
    "meshes":[{"name":"tile","primitives":[
        {"attributes":{"POSITION":0},"indices":1,"material":0},
        {"attributes":{"POSITION":0},"indices":2,"material":0}
    ]}],
    "nodes":[{"name":"parent","children":[1]},{"name":"child","mesh":0}],
    "scenes":[{"nodes":[0]}],"scene":0
}"#;

fn fixture_glb(json: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for [x, y] in [[0_f32, 0.], [1., 0.], [0., 1.], [1., 1.], [2., 0.]] {
        bytes.extend([x, y, 0.].into_iter().flat_map(f32::to_le_bytes));
    }
    bytes.extend(
        [0_u16, 1, 2, 2, 1, 3, 1, 4, 3]
            .into_iter()
            .flat_map(u16::to_le_bytes),
    );
    tests::glb(json.as_bytes(), bytes)
}

fn finish(json: &str, config: GltfSceneLoadConfig) -> GltfSceneLoad {
    let path = temporary_path().with_extension("glb");
    std::fs::write(&path, fixture_glb(json)).unwrap();
    wait(GltfSceneLoad::start(&path, config).unwrap(), &path)
}

fn finish_cooked(bytes: &[u8], config: GltfSceneLoadConfig) -> GltfSceneLoad {
    let path = temporary_path().with_extension("y3sp");
    std::fs::write(&path, bytes).unwrap();
    wait(
        GltfSceneLoad::start_cooked_static(&path, config).unwrap(),
        &path,
    )
}

fn wait(mut load: GltfSceneLoad, path: &Path) -> GltfSceneLoad {
    let start = Instant::now();
    while !matches!(
        load.update().stage,
        GltfSceneLoadStage::Ready | GltfSceneLoadStage::Failed
    ) {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(1));
    }
    std::fs::remove_file(path).unwrap();
    load
}

fn temporary_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "yuyib-split-{}-{:?}-{nanos}",
        std::process::id(),
        std::thread::current().id()
    ))
}

fn rejected(json: &str, config: GltfSceneLoadConfig) -> GltfSceneLoad {
    let mut load = finish(json, config);
    assert!(matches!(load.take_ready(), Err(AssetLoadTakeError::Failed)));
    assert_eq!(load.progress().stage, GltfSceneLoadStage::Failed);
    assert!(
        matches!(load.failure(), Some(AssetLoadFailure::Loader(_))),
        "{:?}",
        load.failure()
    );
    load
}

fn limits() -> MeshSplitLimits {
    MeshSplitLimits {
        max_indices_per_part: 3,
        ..Default::default()
    }
}

fn layer_id(name: &str) -> GltfSceneColliderLayerId3d {
    GltfSceneColliderLayerId3d::new(name).unwrap()
}

fn semantic_config() -> GltfSceneCollisionConfig3d {
    use GltfSceneCollisionPredicate3d::{MaterialName, MeshName, NodeName, NodeOrAncestorName};
    let exact = |name: &str| GltfSceneCollisionNameMatch3d::exact(name).unwrap();
    let edge = GltfSceneCollisionSelector3d::all([MaterialName(exact("edge"))]);
    GltfSceneCollisionConfig3d::new([
        GltfSceneColliderLayer3d::new(
            layer_id("surface"),
            GltfSceneCollisionSelector3d::all([
                MeshName(exact("tile")),
                NodeName(exact("child")),
                NodeOrAncestorName(exact("parent")),
            ]),
        )
        .excluding(edge.clone()),
        GltfSceneColliderLayer3d::new(layer_id("edge"), edge),
    ])
    .unwrap()
}

fn policy() -> ModelMaterialPolicy {
    ModelMaterialPolicy::new()
        .remap_to_named([MeshPrimitiveRef::new(0, 0)], "surface")
        .remap_to_named([MeshPrimitiveRef::new(0, 1)], "edge")
}

#[test]
fn material_rules_address_source_primitives_and_all_parts_reach_collision_layers() {
    let config = GltfSceneLoadConfig::default()
        .with_semantic_collision(semantic_config())
        .with_material_policy(policy());
    let original = finish(JSON, config.clone()).take_ready().unwrap();
    assert!(original.static_mesh_split().is_none());
    assert!(
        !original
            .diagnostics_summary()
            .contains("gltf-static-mesh-split")
    );
    let mut load = finish(JSON, config.with_static_mesh_split(limits()));
    assert!(load.failure().is_none(), "{:?}", load.failure());
    let scene = load.take_ready().unwrap();
    assert_eq!(scene.bounds(), original.bounds());
    for model in [&original, &scene] {
        assert_eq!(model.collider().unwrap().triangle_count(), 3);
        assert_eq!(
            model
                .collider_layer(&layer_id("surface"))
                .unwrap()
                .triangle_count(),
            2
        );
        assert_eq!(
            model
                .collider_layer(&layer_id("edge"))
                .unwrap()
                .triangle_count(),
            1
        );
    }
    let report = scene.static_mesh_split().unwrap();
    assert_eq!((report.source_primitives, report.parts().len()), (2, 3));
    let source = MeshPrimitiveRef::new(0, 0);
    let next = MeshPrimitiveRef::new(0, 1);
    let last = MeshPrimitiveRef::new(0, 2);
    assert_eq!(report.parts_for(source).len(), 2);
    assert_eq!(report.part(next).unwrap().triangles, 1..2);
    assert_eq!(report.part(last).unwrap().source, next);
    let usage = scene.material_usage().unwrap();
    assert_eq!(usage.users_of_named("surface").unwrap(), &[source, next]);
    assert_eq!(usage.users_of_named("edge").unwrap(), &[last]);
    assert_eq!(
        scene
            .diagnostics()
            .iter()
            .filter(|d| d.code == "gltf-static-mesh-split")
            .count(),
        1
    );
    assert!(matches!(
        load.take_ready(),
        Err(AssetLoadTakeError::AlreadyPublished)
    ));
}

#[test]
fn cooked_parts_preserve_original_material_addresses_and_semantic_layers() {
    let config = GltfSceneLoadConfig::default().with_semantic_collision(semantic_config());
    let mut direct = finish(
        JSON,
        config
            .clone()
            .with_static_mesh_split(limits())
            .with_material_policy(policy()),
    );
    let scene = direct.take_ready().unwrap();
    let cook = yuyib_gltf::StaticSceneCookConfig {
        split: limits(),
        ..Default::default()
    };
    let bytes = cook.cook(&fixture_glb(JSON), Some(&policy())).unwrap();
    // В исходном лимите шесть индексов не помещались. При чтении без
    // лимита повторное разбиение потеряло бы исходные адреса второй части.
    let mut request = finish_cooked(&bytes, config);
    let cooked = request.take_ready().unwrap();
    assert!(matches!(
        request.take_ready(),
        Err(AssetLoadTakeError::AlreadyPublished)
    ));
    assert_eq!(cooked.static_mesh_split(), scene.static_mesh_split());
    assert_eq!(cooked.bounds(), scene.bounds());
    assert_eq!(
        cooked.material_usage().unwrap(),
        scene.material_usage().unwrap()
    );
    assert_eq!(cooked.collider().unwrap().triangle_count(), 3);
    for (name, count) in [("surface", 2), ("edge", 1)] {
        assert_eq!(
            cooked
                .collider_layer(&layer_id(name))
                .unwrap()
                .triangle_count(),
            count
        );
    }
    let codes: Vec<_> = cooked
        .diagnostics()
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert_eq!(codes, ["gltf-static-cooked"]);
}

#[test]
fn cooked_input_rejects_source_options_before_submission() {
    for config in [
        GltfSceneLoadConfig::default().with_material_policy(policy()),
        GltfSceneLoadConfig::default().with_import_options(ImportOptions::static_preview()),
        GltfSceneLoadConfig::default().with_cook_cache(CookCache::new(temporary_path())),
    ] {
        assert!(matches!(
            GltfSceneLoad::start_cooked_static("unused", config),
            Err(GltfSceneLoadStartError::CookedOption(_))
        ));
    }
}

#[test]
fn corrupt_oversized_or_unsuitable_cooked_files_cannot_spawn() {
    let cook = yuyib_gltf::StaticSceneCookConfig::default();
    let bytes = cook.cook(&fixture_glb(JSON), None).unwrap();
    let config = GltfSceneLoadConfig::default();
    let mut limited = finish_cooked(
        &bytes,
        config
            .clone()
            .with_importer_registry_limits(ImporterRegistryLimits {
                max_source_bytes: bytes.len() - 1,
                ..ImporterRegistryLimits::default()
            }),
    );
    assert!(matches!(
        limited.take_ready(),
        Err(AssetLoadTakeError::Failed)
    ));
    assert!(matches!(
        limited.failure(),
        Some(AssetLoadFailure::Loader(GltfSceneLoadError::Import(
            RegistryImportError::SourceTooLarge { .. }
        )))
    ));
    for mut bad in [
        finish_cooked(&bytes, config.clone().with_static_mesh_split(limits())),
        finish_cooked(&bytes[..bytes.len() - 1], config.clone()),
        finish_cooked(&fixture_glb(JSON), config),
    ] {
        assert!(matches!(bad.take_ready(), Err(AssetLoadTakeError::Failed)));
        assert!(matches!(
            bad.failure(),
            Some(AssetLoadFailure::Loader(
                GltfSceneLoadError::StaticArtifact(_)
            ))
        ));
    }
}

#[test]
fn split_fails_on_last_primitive_before_spawn_or_publication() {
    let config = GltfSceneLoadConfig::default()
        .with_static_mesh_split(MeshSplitLimits {
            max_parts: 2,
            ..limits()
        })
        .with_scene_selection(SceneSelection::Index(yuyib_gltf::SceneIndex::new(1)));
    let load = rejected(JSON, config);
    let Some(AssetLoadFailure::Loader(GltfSceneLoadError::StaticMeshSplit(
        StaticMeshSplitError::Geometry(MeshSplitError::LimitExceeded {
            primitive,
            resource,
            required,
            limit,
        }),
    ))) = load.failure()
    else {
        panic!("{:?}", load.failure());
    };
    assert_eq!(*primitive, MeshPrimitiveRef::new(0, 1));
    assert_eq!((*resource, *required, *limit), ("max_parts", 3, 2));
}

#[test]
fn preview_cannot_hide_unsupported_geometry() {
    let config = GltfSceneLoadConfig::default().with_static_mesh_split(limits());
    assert!(matches!(
        GltfSceneLoad::start(
            "unused.glb",
            config
                .clone()
                .with_import_options(ImportOptions::static_preview())
        ),
        Err(GltfSceneLoadStartError::StaticPreviewWithSplit)
    ));
    let config = config.with_import_options(ImportOptions::skeletal_preview());
    let partial = JSON.replace(r#""indices":2"#, r#""indices":2,"mode":0"#);
    let morph = JSON.replace(
        r#""material":0"#,
        r#""material":0,"targets":[{"POSITION":0}]"#,
    );
    for (json, error) in [
        (
            partial,
            StaticMeshSplitError::IncompleteImport { skipped: 1 },
        ),
        (morph, StaticMeshSplitError::Morph),
    ] {
        let load = rejected(&json, config.clone());
        let Some(AssetLoadFailure::Loader(GltfSceneLoadError::StaticMeshSplit(actual))) =
            load.failure()
        else {
            panic!("{:?}", load.failure());
        };
        assert_eq!(*actual, error);
    }
}

#[test]
fn cached_preview_keeps_skipped_indices_and_rejects_split() {
    let root = temporary_path();
    std::fs::create_dir(&root).unwrap();
    let partial = JSON.replace(r#""indices":2"#, r#""indices":2,"mode":0"#);
    let config = GltfSceneLoadConfig::default()
        .with_import_options(ImportOptions::skeletal_preview())
        .with_cook_cache(CookCache::new(&root));
    let mut first = finish(&partial, config.clone());
    assert!(first.take_ready().is_ok(), "{:?}", first.failure());
    let hit = finish(&partial, config.clone()).take_ready().unwrap();
    assert!(
        hit.diagnostics()
            .iter()
            .any(|d| d.code == "gltf-cook-cache-hit")
    );
    let load = rejected(&partial, config.with_static_mesh_split(limits()));
    std::fs::remove_dir_all(&root).unwrap();
    assert!(matches!(
        load.failure(),
        Some(AssetLoadFailure::Loader(
            GltfSceneLoadError::StaticMeshSplit(StaticMeshSplitError::IncompleteImport {
                skipped: 1
            })
        ))
    ));
}

#[test]
fn corrupt_texture_referenced_only_by_a_remap_rejects_the_whole_split_scene() {
    use yuyib_model::{Material, ModelTextureIndex, TextureBinding};
    let json = JSON.replace(
        r#""materials":"#,
        r#""images":[{"bufferView":0,"mimeType":"image/png"}],"textures":[{"source":0}],"materials":"#,
    );
    let config = GltfSceneLoadConfig::default().with_static_mesh_split(limits());
    let mut unreferenced = finish(&json, config.clone());
    assert!(
        unreferenced.take_ready().is_ok(),
        "{:?}",
        unreferenced.failure()
    );
    let material =
        Material::new().with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0));
    let policy = ModelMaterialPolicy::new().add_and_remap(material, [MeshPrimitiveRef::mesh(0)]);
    let load = rejected(&json, config.with_material_policy(policy));
    assert!(
        matches!(
            load.failure(),
            Some(AssetLoadFailure::Loader(GltfSceneLoadError::Textures(
                ModelTextureLoadError::DecodeEmbeddedImage { .. }
            )))
        ),
        "{:?}",
        load.failure()
    );
}

#[test]
fn failed_material_or_late_collision_layer_never_releases_a_partial_scene() {
    let config = GltfSceneLoadConfig::default().with_static_mesh_split(limits());
    let invalid = policy().remap_to_named([MeshPrimitiveRef::new(0, 2)], "base");
    let load = rejected(JSON, config.clone().with_material_policy(invalid));
    assert!(matches!(
        load.failure(),
        Some(AssetLoadFailure::Loader(
            GltfSceneLoadError::MaterialPolicy(_)
        ))
    ));

    let layers = semantic_config()
        .with_limits(GltfSceneCollisionLimits3d {
            maximum_total_triangles: 2,
            ..Default::default()
        })
        .unwrap();
    let load = rejected(
        JSON,
        config
            .with_material_policy(policy())
            .with_semantic_collision(layers),
    );
    assert!(
        matches!(
            load.failure(),
            Some(AssetLoadFailure::Loader(
                GltfSceneLoadError::SemanticCollisionTotalTriangles { limit: 2 }
            ))
        ),
        "{:?}",
        load.failure()
    );
}
