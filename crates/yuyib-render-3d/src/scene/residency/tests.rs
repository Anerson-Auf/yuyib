use super::*;
use crate::{DirectionalShadowPolicy, Game3dSceneConfig};
use SnapshotUploadError3d as Fault;
use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_game_3d::{LodGroup3d, LodLevel3d, Model3d, RenderFlags3d, Transform3d};
use yuyib_model::{Material, Mesh, MeshPrimitive, ModelTexture, ModelTextureIndex, TextureBinding};

fn scene(route: Game3dShading) -> Game3dScene {
    Game3dScene::new(".", Game3dSceneConfig::default().with_shading(route)).unwrap()
}

fn cube(models: &mut Assets<Model>) -> ModelHandle {
    models.insert(Model::cube(0.35).unwrap())
}

fn insert(world: &mut World, handle: ModelHandle, order: i32, mask: u64, x: f32, overlay: bool) {
    world.spawn((
        Model3d::new(handle)
            .with_render_order(order)
            .with_overlay(overlay),
        Transform3d::from_translation([x, 0.0, 0.0]),
        ViewMask::from_bits(mask),
    ));
}

fn capture(
    scene: &mut Game3dScene,
    world: &mut World,
    models: &Assets<Model>,
    mask: u64,
) -> SceneSnapshot3d {
    scene.set_view_mask(ViewMask::from_bits(mask));
    scene.extract_snapshot(world, models, [128, 128]).unwrap()
}

fn ordered(
    scene: &Game3dScene,
    models: &Assets<Model>,
    views: &[SceneSnapshot3d],
) -> Vec<ModelHandle> {
    scene
        .plan_snapshots(models, views, 20)
        .unwrap()
        .pending
        .iter()
        .map(|r| r.model)
        .collect()
}

#[test]
fn primitive_limit_is_checked_before_creating_an_upload_state() {
    let mut scene = Game3dScene::new(
        ".",
        Game3dSceneConfig::default()
            .with_shading(Game3dShading::Pbr)
            .with_frustum_culling(false),
    )
    .unwrap();
    let mut models = Assets::new();
    let mut world = World::new();
    let primitive = MeshPrimitive::new(
        vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![0, 1, 2],
    )
    .unwrap();
    for n in [plan::MAX_MODEL_PRIMITIVES, plan::MAX_MODEL_PRIMITIVES + 1] {
        let mesh = Mesh::new(None, vec![primitive.clone(); n]).unwrap();
        let id = models.insert(Model::new(vec![mesh], vec![], vec![]).unwrap());
        insert(&mut world, id, 0, 1, 0.0, false);
        let views = [capture(&mut scene, &mut world, &models, 1)];
        let result = scene.plan_snapshots(&models, &views, 1);
        if n == plan::MAX_MODEL_PRIMITIVES {
            assert_eq!(result.unwrap().pending.len(), 1);
        } else {
            assert!(matches!(result, Err(Game3dSceneError::SnapshotUpload(
                Fault::TooManyPrimitives { model, actual })) if model == id && actual == n));
        }
        assert_eq!(scene.occupied_models(), 0);
        world.clear_entities();
        models.remove(id).unwrap();
    }
}

#[test]
fn vertex_and_index_limits_use_device_bytes_not_the_soft_transfer_target() {
    let mut models = Assets::new();
    let model = cube(&mut models);
    let mut world = World::new();
    insert(&mut world, model, 0, 1, 0.0, false);
    for (route, bytes) in [(Game3dShading::Lambert, 768), (Game3dShading::Pbr, 576)] {
        let mut scene = scene(route);
        let views = [capture(&mut scene, &mut world, &models, 1)];
        let plan = scene.plan_snapshots(&models, &views, 1).unwrap();
        plan.check_buffers(&models, route, bytes).unwrap();
        assert_eq!(
            plan.check_buffers(&models, route, bytes - 1),
            Err(Fault::BufferLimit {
                model,
                mesh: 0,
                primitive: 0,
                maximum: bytes - 1,
                required: bytes,
            })
        );
    }
    let triangle = MeshPrimitive::new(
        vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        [0, 1, 2].repeat(100),
    )
    .unwrap()
    .with_normals(vec![[0.0, 0.0, 1.0]; 3])
    .unwrap();
    *models.get_mut(model).unwrap() = Model::new(
        vec![Mesh::new(None, vec![MeshPrimitive::cube(0.5).unwrap(), triangle]).unwrap()],
        vec![],
        vec![],
    )
    .unwrap();
    let mut scene = scene(Game3dShading::Pbr);
    let views = [capture(&mut scene, &mut world, &models, 1)];
    let plan = scene.plan_snapshots(&models, &views, 1).unwrap();
    assert_eq!(
        plan.check_buffers(&models, scene.shading(), 1199),
        Err(Fault::BufferLimit {
            model,
            mesh: 0,
            primitive: 1,
            maximum: 1199,
            required: 1200,
        })
    );
}

#[test]
fn missing_lambert_stream_in_an_unselected_mesh_does_not_block_the_view() {
    let mut source = Model::cube(0.5).unwrap();
    let mut meshes = source.meshes().to_vec();
    let no_normals = MeshPrimitive::new(
        vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![0, 1, 2],
    )
    .unwrap()
    .with_material(yuyib_model::MaterialIndex::new(0));
    meshes.push(Mesh::new(None, vec![no_normals]).unwrap());
    source = Model::new(meshes, source.materials().to_vec(), vec![]).unwrap();
    let mut models = Assets::new();
    let id = models.insert(source);
    let mut scene = scene(Game3dShading::Lambert);
    let mut world = World::new();
    for i in [0, 1] {
        world.spawn((
            Model3d::new(id).with_mesh(i),
            Transform3d::default(),
            ViewMask::from_bits(1 << i),
        ));
    }
    let views = [1, 2].map(|mask| capture(&mut scene, &mut world, &models, mask));
    assert_eq!(ordered(&scene, &models, &views[..1]), [id]);
    assert!(matches!(
        scene.plan_snapshots(&models, &views, 1),
        Err(Game3dSceneError::Lambert(
            crate::LitSceneRenderError::StandardRender(crate::StandardRenderError::MissingNormals)
        ))
    ));
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn eviction_retains_computed_bounds_and_separate_model_queues() {
    use yuyib_render::{ClearColor, OffscreenRenderer};
    let mut target = OffscreenRenderer::new(128, 128).unwrap();
    let mut models = Assets::new();
    let ready = cube(&mut models);
    let outside = cube(&mut models);
    let mut world = World::new();
    insert(&mut world, ready, 0, 1, 0.0, false);
    insert(&mut world, outside, 0, 2, 0.0, false);
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let mut scene = scene(route);
        let queued = scene
            .texture_loader
            .prepare(models.get(outside).unwrap())
            .unwrap();
        scene.queue_prepared_model(outside, queued);
        let views = [capture(&mut scene, &mut world, &models, 1)];
        target.render_frame(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            assert!(
                scene
                    .prepare_snapshots_for_frame(frame, &models, &views, Default::default())
                    .unwrap()
                    .ready()
            );
        });
        assert!(scene.model_bounds.contains_model(ready));
        assert!(scene.evict_resident_model(ready));
        assert!(scene.model_bounds.contains_model(ready));
        assert_eq!(scene.prepared_model_remaining(outside), Some(0));
        assert!(scene.invalidate_model(ready));
        assert!(!scene.model_bounds.contains_model(ready));
    }
}

#[test]
fn plans_real_views_before_overlays_and_casters_once_per_handle() {
    let mut models = Assets::new();
    let [a, b, common, off_camera, overlay, hidden] = std::array::from_fn(|_| cube(&mut models));
    let mut world = World::new();
    insert(&mut world, off_camera, -2, 1, 18.0, false);
    insert(&mut world, overlay, -1, 3, 17.0, true);
    insert(&mut world, a, 0, 1, 0.4, false);
    insert(&mut world, b, 0, 2, 0.6, false);
    insert(&mut world, common, 1, 3, 0.0, false);
    insert(&mut world, a, 2, 1, -0.5, false);
    insert(&mut world, common, 3, 3, 0.0, true);
    insert(&mut world, hidden, 4, 4, 0.0, false);
    world.spawn((
        Model3d::new(hidden).with_visible(false),
        Transform3d::default(),
    ));
    world.spawn((
        Model3d::new(hidden),
        Transform3d::default(),
        RenderFlags3d::NODRAW,
    ));

    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let mut scene = scene(route);
        scene.set_directional_shadow(
            DirectionalShadowPolicy::new(256, [32.0; 3], 0.001, 0.0).unwrap(),
        );
        let mut views = [1, 2].map(|mask| capture(&mut scene, &mut world, &models, mask));
        let mut expected = vec![a, common, b, overlay];
        if route == Game3dShading::Pbr {
            expected.push(off_camera);
        }
        assert_eq!(ordered(&scene, &models, &views), expected);
        views.reverse();
        expected.swap(0, 2);
        assert_eq!(ordered(&scene, &models, &views), expected);
    }
}

#[test]
fn new_camera_replaces_lod_and_preserves_a_still_active_view() {
    let mut scene = scene(Game3dShading::Lambert);
    let mut models = Assets::new();
    let [near, far] = std::array::from_fn(|_| cube(&mut models));
    let mut world = World::new();
    let lod = LodGroup3d::new(vec![
        LodLevel3d {
            model: near,
            max_distance: 4.0,
        },
        LodLevel3d {
            model: far,
            max_distance: 10.0,
        },
    ])
    .unwrap();
    world.spawn((Model3d::new(near), Transform3d::default(), lod));
    let close = capture(&mut scene, &mut world, &models, 1);
    scene.camera_mut().position[2] = 9.0;
    let distant = capture(&mut scene, &mut world, &models, 1);
    let views = [close, distant];
    assert_eq!(ordered(&scene, &models, &views[..1]), [near]);
    assert_eq!(ordered(&scene, &models, &views[1..]), [far]);
    assert_eq!(ordered(&scene, &models, &views), [near, far]);
}

#[test]
fn handle_generation_is_checked_before_capacity_and_draw() {
    let mut scene = scene(Game3dShading::Pbr);
    let mut models = Assets::new();
    let model = cube(&mut models);
    let mut world = World::new();
    insert(&mut world, model, 0, 1, 0.0, false);
    let views = [capture(&mut scene, &mut world, &models, 1)];
    models.remove(model).unwrap();
    let replacement = cube(&mut models);
    assert_ne!(replacement, model);
    assert!(matches!(scene.plan_snapshots(&models, &views, 0),
        Err(Game3dSceneError::SnapshotUpload(Fault::Unavailable { model: id, state: None })) if id == model));
    scene.publication.begin(1).unwrap();
    assert!(matches!(
        scene.check_draw_residency(2, &models, &views[0]),
        Err(Game3dSceneError::SnapshotUpload(Fault::Unavailable {
            state: None,
            ..
        }))
    ));
    assert!(matches!(
        scene.model_upload_progress(&models, model),
        Err(Game3dSceneError::SnapshotUpload(Fault::Unavailable {
            state: None,
            ..
        }))
    ));
}

#[test]
fn loading_failed_and_invalid_overlay_mesh_are_distinct_errors() {
    let mut scene = scene(Game3dShading::Lambert);
    let mut models = Assets::new();
    let model = models.reserve(Default::default());
    let mut world = World::new();
    world.spawn((
        Model3d::new(model).with_overlay(true).with_mesh(4),
        Transform3d::default(),
    ));
    let views = [capture(&mut scene, &mut world, &models, 1)];
    for expected in [AssetState::Loading, AssetState::Failed] {
        assert!(matches!(scene.plan_snapshots(&models, &views, 1),
            Err(Game3dSceneError::SnapshotUpload(Fault::Unavailable { state: Some(state), .. })) if state == expected));
        models.mark_failed(model).unwrap();
    }
    models.publish(model, Model::cube(0.5).unwrap()).unwrap();
    assert!(matches!(
        scene.plan_snapshots(&models, &views, 1),
        Err(Game3dSceneError::SnapshotUpload(Fault::MissingMesh {
            mesh: 4,
            ..
        }))
    ));
}

#[test]
fn incompatible_policies_and_unlit_reject_even_empty_work() {
    let mut lambert = scene(Game3dShading::Lambert);
    let models = Assets::new();
    let views = [capture(&mut lambert, &mut World::new(), &models, 1)];
    assert!(ordered(&lambert, &models, &views).is_empty());
    assert!(matches!(
        scene(Game3dShading::Pbr).plan_snapshots(&models, &views, 1),
        Err(Game3dSceneError::IncompatibleSnapshot)
    ));
    assert!(matches!(
        scene(Game3dShading::Unlit).plan_snapshots(&models, &[], 1),
        Err(Game3dSceneError::PreparedShadingUnsupported { .. })
    ));
}

#[test]
fn view_and_residency_limits_count_the_right_units() {
    let mut scene = scene(Game3dShading::Lambert);
    let mut world = World::new();
    let mut models = Assets::new();
    let selected = cube(&mut models);
    insert(&mut world, selected, 0, 1, 0.0, false);
    let views: Vec<_> = (0..=plan::MAX_VIEWS)
        .map(|_| capture(&mut scene, &mut world, &models, 1))
        .collect();
    assert!(matches!(
        scene.plan_snapshots(&models, &views, 1),
        Err(Game3dSceneError::SnapshotUpload(Fault::TooManyViews(65)))
    ));
    assert_eq!(
        scene
            .plan_snapshots(&models, &views[..64], 1)
            .unwrap()
            .required
            .len(),
        1
    );
    assert!(matches!(
        scene.plan_snapshots(&models, &views[..64], 0),
        Err(Game3dSceneError::SnapshotUpload(Fault::ResidencyLimit {
            maximum: 0,
            required: 1
        }))
    ));
}

#[test]
fn repeated_frame_cannot_replenish_slots_or_switch_paths() {
    let mut scene = scene(Game3dShading::Lambert);
    scene.publication.manual(3).unwrap();
    scene.publication.manual(3).unwrap();
    assert_eq!(scene.publication.begin(3), Err(Fault::FrameInUse(3)));
    scene.publication.begin(4).unwrap();
    scene.resume_eager_model_uploads();
    assert_eq!(scene.publication.begin(4), Err(Fault::FrameInUse(4)));
    assert_eq!(scene.publication.manual(4), Err(Fault::FrameInUse(4)));
    scene.publication.manual(5).unwrap();
}

#[test]
fn queue_uses_referenced_slots_and_rejects_mismatched_texture_count() {
    let mut models = Assets::new();
    let plain = cube(&mut models);
    let mesh = Mesh::new(None, vec![MeshPrimitive::cube(0.4).unwrap()]).unwrap();
    let binding = TextureBinding::new(ModelTextureIndex::new(0), 0);
    let image = ModelTexture::decoded_rgba8(1, 1, [255, 0, 0, 255]).unwrap();
    let textured = models.insert(
        Model::new(
            vec![mesh],
            vec![Material::new().with_base_color_texture(binding)],
            vec![image.clone(), image],
        )
        .unwrap(),
    );
    let mut scene = scene(Game3dShading::Lambert);
    let mut world = World::new();
    insert(&mut world, textured, 0, 1, 0.0, false);
    insert(&mut world, plain, 1, 2, 0.0, false);
    let views = [1, 2].map(|mask| capture(&mut scene, &mut world, &models, mask));
    assert!(matches!(scene.plan_snapshots(&models, &views, 2),
        Err(Game3dSceneError::SnapshotUpload(Fault::MissingPreparation(id))) if id == textured));
    for id in [plain, textured] {
        let prepared = scene
            .texture_loader
            .prepare(models.get(textured).unwrap())
            .unwrap();
        scene.queue_prepared_model(id, prepared);
    }
    let pending = scene.model_upload_progress(&models, textured).unwrap();
    assert_eq!(pending.total_texture_slots, 1);
    assert!(!pending.ready);
    assert!(!scene.evict_resident_model(textured));
    assert_eq!(scene.prepared_model_remaining(textured), Some(1));
    assert!(matches!(scene.plan_snapshots(&models, &views, 2),
        Err(Game3dSceneError::SnapshotUpload(Fault::InvalidPreparation(id))) if id == plain));
}
