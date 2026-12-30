use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};

use super::*;
use crate::{
    AnimationClipIndex, ImportOptions, decode_imported_asset, encode_imported_asset,
    import_scene_bytes_cached, import_scene_bytes_cached_at, import_scene_bytes_embedded,
    sample_animation,
    tests::{glb_from_json_and_binary, static_preview_fixture_glb, triangle_and_line_fixture_glb},
};
use yuyib_assets::CookCache;
use yuyib_model::MeshPrimitiveRef;

fn animated_glb(morph: bool) -> Vec<u8> {
    let mut binary = Vec::new();
    for p in [[0_f32, 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]] {
        binary.extend(p.into_iter().flat_map(f32::to_le_bytes));
    }
    binary.extend(
        [0_u32, 1, 2, 2, 1, 3]
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    binary.extend(
        [0_f32, 1., 0., 0., 0., 1., 2., 3.]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    assert_eq!(binary.len(), 104);
    let json = r#"{
        "asset":{"version":"2.0"},
        "buffers":[{"byteLength":104}],
        "bufferViews":[
            {"buffer":0,"byteLength":48},
            {"buffer":0,"byteOffset":48,"byteLength":24},
            {"buffer":0,"byteOffset":72,"byteLength":8},
            {"buffer":0,"byteOffset":80,"byteLength":24}
        ],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5125,"count":6,"type":"SCALAR"},
            {"bufferView":2,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]},
            {"bufferView":3,"componentType":5126,"count":2,"type":"VEC3"},
            {"bufferView":1,"componentType":5125,"count":3,"type":"SCALAR"}
        ],
        "materials":[{"name":"edge"},{"name":"face"}],
        "meshes":[{"name":"tile","primitives":[
            {"attributes":{"POSITION":0},"indices":1,"material":1$targets},
            {"attributes":{"POSITION":0},"indices":4,"material":0$targets}
        ]}],
        "nodes":[
            {"translation":[2,0,0],"children":[1,2]},
            {"mesh":0,"matrix":[-1,0,0,0,0,1,0,0,0,0,1,0,3,0,0,1]},
            {"mesh":0},{"mesh":0}
        ],
        "scenes":[{"nodes":[0]},{"nodes":[3]}],"scene":0,
        "animations":[{"samplers":[{"input":2,"output":3},{"input":2,"output":2}],
            "channels":[{"sampler":0,"target":{"node":2,"path":"translation"}}$weights]}]
    }"#.replace("$targets", if morph { r#","targets":[{"POSITION":0}]"# } else { "" })
        .replace("$weights", if morph { r#",{"sampler":1,"target":{"node":2,"path":"weights"}}"# } else { "" });
    glb_from_json_and_binary(json.as_bytes(), binary)
}

fn limits() -> MeshSplitLimits {
    MeshSplitLimits {
        max_indices_per_part: 3,
        ..MeshSplitLimits::default()
    }
}

#[test]
fn shared_mesh_preserves_rigid_animation_instances_matrix_and_materials() {
    let source = animated_glb(false);
    let mut asset = import_scene_bytes_embedded(&source, ImportOptions::skeletal()).unwrap();
    let original = asset.clone();
    let pose = |asset: &ImportedAsset| {
        sample_animation(&asset.scene, AnimationClipIndex::new(0), 0.5).unwrap()
    };
    assert_eq!(original.model.meshes()[0].primitives().len(), 2);
    assert_eq!(original.scene.scenes().len(), 2);
    assert_eq!(original.scene.animations()[0].tracks().len(), 1);
    let report = asset.split_static_primitives(limits()).unwrap();
    assert_eq!(asset.scene, original.scene);
    assert_eq!(pose(&asset), pose(&original));
    assert_eq!(asset.report(), original.report());
    assert_eq!(asset.model.materials(), original.model.materials());
    assert_eq!(asset.model.meshes().len(), 1);
    let output = asset.model.meshes()[0].primitives();
    assert_eq!(output.len(), 3);
    assert_eq!(report.parts_for(MeshPrimitiveRef::mesh(0)).len(), 2);
    for (i, p) in output.iter().enumerate() {
        let part = report.part(MeshPrimitiveRef::new(0, i)).unwrap();
        let input = &original.model.meshes()[0].primitives()[part.source.primitive];
        assert_eq!(p.material(), input.material());
        let src = &input.indices().as_chunks::<3>().0[part.triangles.start];
        for (&old, &new) in src.iter().zip(p.indices()) {
            assert_eq!(input.positions()[old as usize], p.positions()[new as usize]);
        }
    }
    let bytes = encode_imported_asset(&asset).unwrap();
    assert_eq!(decode_imported_asset(&bytes).unwrap(), asset);
}

#[test]
fn cached_import_stays_unsplit_and_each_caller_selects_its_own_budget() {
    let source = animated_glb(false);
    let options = ImportOptions::skeletal();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("yuyib_split_{}_{stamp}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let cache = CookCache::new(&root);
    let (mut original, hit) = import_scene_bytes_cached(&source, options, &cache).unwrap();
    assert!(!hit);
    let unsplit = encode_imported_asset(&original).unwrap();
    let expected = original.split_static_primitives(limits()).unwrap();
    let (mut from_disk, hit) =
        import_scene_bytes_cached_at(&source, &root, options, &cache).unwrap();
    assert!(hit);
    assert_eq!(encode_imported_asset(&from_disk).unwrap(), unsplit);
    assert_eq!(
        from_disk.split_static_primitives(limits()).unwrap(),
        expected
    );
    assert_eq!(original, from_disk);
    let (mut next, hit) = import_scene_bytes_cached(&source, options, &cache).unwrap();
    assert!(hit);
    assert_eq!(
        next.split_static_primitives(MeshSplitLimits::default())
            .unwrap()
            .parts()
            .len(),
        2
    );
    assert_eq!(encode_imported_asset(&next).unwrap(), unsplit);
    fs::remove_dir_all(root).unwrap();
}

fn rejected(mut asset: ImportedAsset, expected: StaticMeshSplitError) {
    let before = encode_imported_asset(&asset).unwrap();
    assert_eq!(
        asset.split_static_primitives(limits()).unwrap_err(),
        expected
    );
    assert_eq!(encode_imported_asset(&asset).unwrap(), before);
}

#[test]
fn neither_deformation_nor_partial_preview_silently_loses_data() {
    let skinned =
        import_scene_bytes_embedded(&static_preview_fixture_glb(), ImportOptions::skeletal())
            .unwrap();
    assert_eq!(skinned.scene.skinned_primitives().len(), 1);
    rejected(skinned, StaticMeshSplitError::Skin);

    let mut morph =
        import_scene_bytes_embedded(&animated_glb(true), ImportOptions::skeletal_preview())
            .unwrap();
    assert_eq!(morph.scene.morph_primitives().len(), 2);
    assert_eq!(morph.scene.animations()[0].morph_tracks().len(), 1);
    rejected(morph.clone(), StaticMeshSplitError::Morph);
    morph.scene.morph_primitives.clear();
    for node in &mut morph.scene.nodes {
        node.morph_weights.clear();
    }
    rejected(morph, StaticMeshSplitError::Morph);

    let partial = import_scene_bytes_embedded(
        &triangle_and_line_fixture_glb(),
        ImportOptions::skeletal_preview(),
    )
    .unwrap();
    rejected(
        partial,
        StaticMeshSplitError::IncompleteImport { skipped: 1 },
    );
}

#[test]
fn bad_mesh_reference_and_late_geometry_error_preserve_the_scene() {
    let mut asset =
        import_scene_bytes_embedded(&animated_glb(false), ImportOptions::skeletal()).unwrap();
    let before = asset.clone();
    assert!(matches!(
        asset.split_static_primitives(MeshSplitLimits {
            max_parts: 2,
            ..limits()
        }),
        Err(StaticMeshSplitError::Geometry(
            MeshSplitError::LimitExceeded {
                primitive: MeshPrimitiveRef {
                    mesh: 0,
                    primitive: 1
                },
                resource: "max_parts",
                ..
            }
        ))
    ));
    assert_eq!(asset, before);
    asset.scene.nodes[1].mesh = Some(8);
    rejected(
        asset,
        StaticMeshSplitError::MissingMesh {
            node: NodeIndex::new(1),
            mesh: 8,
        },
    );
}
