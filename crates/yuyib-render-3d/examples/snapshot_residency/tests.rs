mod prefetch;
mod pressure;

use super::*;
use yuyib_ecs::prelude::World;
use yuyib_game_3d::{Model3d, Transform3d};
use yuyib_model::{Mesh, MeshPrimitive};
use yuyib_render_3d::{LitSceneRenderError, PbrSceneRenderError};

#[test]
fn generated_panels_load_beside_the_executable() -> Result<()> {
    let root = asset_root()?;
    assert_eq!(std::env::current_exe()?.parent(), Some(root.as_path()));
    let sample = Sample::new()?;
    let mut scene = new_scene(Game3dShading::Lambert)?;
    sample.queue(&mut scene, sample.panels[0])
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn lambert_must_not_report_ready_for_unusable_vertex_streams() -> Result<()> {
    use yuyib_model::{Material, MaterialIndex, ModelTexture, ModelTextureIndex, TextureBinding};
    use yuyib_render_3d::StandardRenderError;

    let mut target = OffscreenRenderer::new(128, 128)?;
    for textured in [false, true] {
        let mut sample = Sample::new()?;
        let mut primitive = MeshPrimitive::new(
            vec![[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 0.5, 0.0]],
            vec![0, 1, 2],
        )?
        .with_material(MaterialIndex::new(0));
        let mut material = Material::new();
        let mut textures = Vec::new();
        if textured {
            primitive = primitive.with_normals(vec![[0.0, 0.0, 1.0]; 3])?;
            material =
                material.with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0));
            textures.push(ModelTexture::decoded_rgba8(1, 1, [255; 4])?);
        }
        let id = sample.models.insert(Model::new(
            vec![Mesh::new(None, vec![primitive])?],
            vec![material],
            textures,
        )?);
        let mut scene = new_scene(Game3dShading::Lambert)?;
        if textured {
            sample.queue(&mut scene, id)?;
        }
        let views = snapshot(&mut scene, &sample.models, &[id])?;
        step(&mut target, |frame| {
            let result = scene.prepare_snapshots_for_frame(
                frame,
                &sample.models,
                &views,
                Default::default(),
            );
            if let Ok(report) = result {
                let draw = scene.draw_snapshot(frame, &sample.models, &views[0]);
                panic!("unexpected ready={} draw={draw:?}", report.ready());
            }
            let Err(Game3dSceneError::Lambert(LitSceneRenderError::StandardRender(error))) = result
            else {
                panic!("unexpected error {result:?}");
            };
            assert!(matches!(
                (textured, error),
                (true, StandardRenderError::MissingTexCoords0)
                    | (false, StandardRenderError::MissingNormals)
            ));
        });
        assert!(!scene.is_model_resident(&sample.models, id));
    }
    Ok(())
}

fn snapshot(
    scene: &mut Game3dScene,
    models: &Assets<Model>,
    ids: &[ModelHandle],
) -> Result<[SceneSnapshot3d; 1]> {
    let mut world = World::new();
    for (i, &id) in ids.iter().enumerate() {
        world.spawn((
            Model3d::new(id).with_render_order(i as i32),
            Transform3d::default(),
        ));
    }
    Ok([scene.extract_snapshot(&mut world, models, [128, 128])?])
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn both_routes_match_immediate_readback_with_changing_views() -> Result<()> {
    let mut target = OffscreenRenderer::new(WIDTHS.iter().sum(), HEIGHT)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        verify(&mut target, route)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn ready_view_does_not_authorize_late_overlay_or_shadow_uploads() -> Result<()> {
    let mut target = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let sample = Sample::new()?;
        let models = &sample.models;
        let mut scene = new_scene(route)?;
        let mut world = World::new();
        world.spawn((Model3d::new(sample.shared), Transform3d::default()));
        let original = scene.extract_snapshot(&mut world, models, [128, 128])?;
        let limits = SnapshotUploadBudget3d {
            maximum_models: 1,
            ..Default::default()
        };
        step(&mut target, |frame| -> Result<()> {
            let report = scene.prepare_snapshots_for_frame(frame, models, &[original], limits)?;
            assert!(report.ready());
            assert_eq!(report.published_models, 1);
            world.spawn((
                Model3d::new(sample.caster),
                Transform3d::from_translation([8.0, 0.0, 0.0]),
            ));
            let changed = scene.render(frame, &mut world, models);
            if route == Game3dShading::Pbr {
                assert!(matches!(changed,
                    Err(Game3dSceneError::SnapshotUpload(Fault::NotResident(id))) if id == sample.caster));
            } else {
                assert_eq!(changed?.draw.cache_misses, 0);
            }
            world.spawn((
                Model3d::new(sample.overlay).with_overlay(true),
                Transform3d::default(),
            ));
            scene.resume_eager_model_uploads();
            assert!(matches!(scene.render(frame, &mut world, models),
                Err(Game3dSceneError::SnapshotUpload(Fault::NotResident(id))) if id == sample.overlay));
            Ok(())
        })?;
        assert!(!scene.is_model_resident(models, sample.caster));
        assert!(!scene.is_model_resident(models, sample.overlay));
        let updated = [scene.extract_snapshot(&mut world, models, [128, 128])?];
        let next = advance(&mut target, &mut scene, models, &updated, limits)?;
        assert_eq!(next.published_models, 1);
        assert!(scene.is_model_resident(models, sample.overlay));
        let shadows = route == Game3dShading::Pbr;
        assert_eq!(next.first_pending, shadows.then_some(sample.caster));
        let last = advance(&mut target, &mut scene, models, &updated, limits)?;
        assert!(last.ready());
        assert_eq!(last.published_models, usize::from(shadows));
        let drawn = step(&mut target, |frame| scene.render(frame, &mut world, models))?;
        assert_eq!(drawn.draw.cache_misses, 0);
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn one_budget_across_models_and_viewports() -> Result<()> {
    let mut target = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let mut scene = new_scene(route)?;
        let mut models = Assets::new();
        let ids = [0; 5].map(|_| models.insert(Model::cube(0.5).unwrap()));
        let views = snapshot(&mut scene, &models, &ids)?;
        let mut limits = SnapshotUploadBudget3d {
            maximum_resident_models: 4,
            ..Default::default()
        };
        let mut advance = |limits| {
            step(&mut target, |frame| {
                scene.prepare_snapshots_for_frame(frame, &models, &views, limits)
            })
        };
        assert!(matches!(
            advance(limits),
            Err(Game3dSceneError::SnapshotUpload(Fault::ResidencyLimit {
                maximum: 4,
                required: 5
            }))
        ));
        limits.maximum_resident_models = 5;
        limits.maximum_models = 0;
        let idle = advance(limits)?;
        assert_eq!((idle.touched_models, idle.occupied_models), (0, 0));
        assert_eq!(idle.first_pending, Some(ids[0]));
        limits.maximum_models = 5;
        limits.target_upload_bytes = 1823;
        let short = advance(limits)?;
        assert_eq!(
            (short.uploaded_bytes(), short.first_pending),
            (912, Some(ids[1]))
        );
        assert_eq!(short.oversized_primitive, None);
        limits.target_upload_bytes = 1824;
        let exact = advance(limits)?;
        assert_eq!(
            (exact.uploaded_primitives, exact.uploaded_bytes()),
            (2, 1824)
        );
        assert_eq!(exact.first_pending, Some(ids[3]));
        limits.upload.target_geometry_bytes = 1;
        let oversized = advance(limits)?;
        assert_eq!(oversized.oversized_primitive, Some(ids[3]));
        assert_eq!(
            (oversized.touched_models, oversized.uploaded_bytes()),
            (1, 912)
        );
        assert_eq!(oversized.first_pending, Some(ids[4]));
        let done = advance(limits)?;
        assert!(done.ready());
        assert_eq!(done.oversized_primitive, Some(ids[4]));
        assert_eq!(advance(limits)?.uploaded_bytes(), 0);

        step(&mut target, |frame| -> Result<()> {
            let ready = scene.prepare_snapshots_for_frame(frame, &models, &views, limits)?;
            assert!(ready.ready());
            assert!(matches!(
                scene.prepare_model_for_frame(frame, &models, ids[0], 4),
                Err(Game3dSceneError::SnapshotUpload(Fault::FrameInUse(_)))
            ));
            assert_eq!(
                scene
                    .draw_snapshot(frame, &models, &views[0])?
                    .draw
                    .cache_misses,
                0
            );
            Ok(())
        })?;

        models.remove(ids[0]).unwrap();
        let replacement = models.insert(Model::cube(0.3)?);
        assert_ne!(replacement, ids[0]);
        assert!(!scene.is_model_resident(&models, ids[0]));
        assert!(!scene.is_model_resident(&models, replacement));
        step(&mut target, |frame| {
            assert!(matches!(
                scene.prepare_snapshots_for_frame(frame, &models, &views, limits),
                Err(Game3dSceneError::SnapshotUpload(Fault::Unavailable {
                    state: None,
                    ..
                }))
            ));
            assert!(matches!(
                scene.draw_snapshot(frame, &models, &views[0]),
                Err(Game3dSceneError::SnapshotUpload(Fault::Unavailable {
                    state: None,
                    ..
                }))
            ));
        });
        let new_view = snapshot(&mut scene, &models, &[replacement])?;
        assert!(matches!(
            step(&mut target, |f| scene
                .prepare_snapshots_for_frame(f, &models, &new_view, limits)),
            Err(Game3dSceneError::SnapshotUpload(Fault::ResidencyLimit {
                required: 6,
                ..
            }))
        ));
        assert!(scene.evict_resident_model(ids[0]));
        assert!(!scene.evict_resident_model(ids[0]));
        assert!(
            step(&mut target, |f| scene
                .prepare_snapshots_for_frame(f, &models, &new_view, limits))?
            .ready()
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn texture_targets_and_slot_counts_are_scene_wide() -> Result<()> {
    let mut target = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let sample = Sample::new()?;
        let mut scene = new_scene(route)?;
        let models = &sample.models;
        let views = snapshot(&mut scene, models, &sample.panels)?;
        for id in sample.panels {
            sample.queue(&mut scene, id)?;
        }
        let mut limits = SnapshotUploadBudget3d {
            target_upload_bytes: 7,
            upload: ModelUploadBudget3d {
                maximum_primitives: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let first = advance(&mut target, &mut scene, models, &views, limits)?;
        assert_eq!(
            (first.uploaded_texture_slots, first.uploaded_bytes()),
            (2, 4)
        );
        assert_eq!(first.touched_models, 1);
        assert_eq!(scene.prepared_model_remaining(sample.panels[1]), Some(2));
        assert_eq!(first.oversized_texture, None);
        for id in sample.panels {
            sample.queue(&mut scene, id)?;
        }
        limits.upload.maximum_texture_slots = 3;
        limits.upload.target_texture_bytes = u64::MAX;
        limits.target_upload_bytes = u64::MAX;
        let warm = advance(&mut target, &mut scene, models, &views, limits)?;
        assert_eq!((warm.uploaded_texture_slots, warm.uploaded_bytes()), (3, 8));
        assert_eq!(warm.touched_models, 2);
        assert_eq!(scene.prepared_model_remaining(sample.panels[1]), Some(1));
        limits.upload.maximum_primitives = 3;
        let partial = advance(&mut target, &mut scene, models, &views, limits)?;
        assert_eq!(
            (partial.uploaded_primitives, partial.uploaded_texture_slots),
            (3, 1)
        );
        assert_eq!(partial.uploaded_texture_bytes, 0);
        assert_eq!(partial.first_pending, Some(sample.panels[1]));
        let done = advance(&mut target, &mut scene, models, &views, limits)?;
        assert!(done.ready());
        assert_eq!((done.uploaded_primitives, done.uploaded_bytes()), (1, 216));
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn duplicate_slots_partial_geometry_and_explicit_eviction() -> Result<()> {
    let mut target = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let sample = Sample::new()?;
        let models = &sample.models;
        let [first, second] = sample.panels;
        let mut scene = new_scene(route)?;
        let views = snapshot(&mut scene, models, &[first, second, sample.shared])?;
        sample.queue(&mut scene, first)?;
        let mut limits = SnapshotUploadBudget3d {
            maximum_resident_models: 3,
            target_upload_bytes: 3,
            ..Default::default()
        };
        let prepare = |target: &mut OffscreenRenderer, scene: &mut Game3dScene, budget| {
            step(target, |frame| {
                scene.prepare_snapshots_for_frame(frame, models, &views, budget)
            })
        };
        assert!(matches!(prepare(&mut target, &mut scene, limits),
            Err(Game3dSceneError::SnapshotUpload(Fault::MissingPreparation(id))) if id == second));
        assert_eq!(scene.prepared_model_remaining(first), Some(2));
        sample.queue(&mut scene, second)?;
        let first_upload = prepare(&mut target, &mut scene, limits)?;
        assert_eq!(first_upload.oversized_texture, Some(first));
        assert_eq!(first_upload.uploaded_texture_slots, 2);
        assert_eq!(first_upload.uploaded_bytes(), 4);
        assert_eq!(first_upload.uploaded_primitives, 0);
        assert_eq!(first_upload.occupied_models, 1);
        assert!(!scene.evict_resident_model(first));
        assert_eq!(scene.prepared_model_remaining(second), Some(2));

        limits.upload.target_texture_bytes = 0;
        limits.target_upload_bytes = 216;
        let partial = prepare(&mut target, &mut scene, limits)?;
        assert_eq!(
            (partial.uploaded_primitives, partial.uploaded_bytes()),
            (1, 216)
        );
        let progress = scene.model_upload_progress(models, first)?;
        assert_eq!(
            (
                progress.completed_primitives,
                progress.completed_texture_slots
            ),
            (1, 2)
        );
        assert!(!progress.ready);
        let next = prepare(&mut target, &mut scene, limits)?;
        assert_eq!(
            (
                next.already_resident,
                next.published_models,
                next.uploaded_bytes()
            ),
            (0, 1, 216)
        );
        assert!(scene.is_model_resident(models, first));
        assert!(scene.evict_resident_model(first));
        assert_eq!(scene.prepared_model_remaining(second), Some(2));
        assert!(matches!(prepare(&mut target, &mut scene, limits),
            Err(Game3dSceneError::SnapshotUpload(Fault::MissingPreparation(id))) if id == first));
        sample.queue(&mut scene, first)?;

        limits = SnapshotUploadBudget3d::default();
        limits.maximum_models = 1;
        limits.target_upload_bytes = 435;
        let together = prepare(&mut target, &mut scene, limits)?;
        assert_eq!(together.uploaded_texture_slots, 2);
        assert_eq!(together.uploaded_bytes(), 220);
        assert_eq!(together.uploaded_primitives, 1);
        assert_eq!(together.touched_models, 1);
        assert_eq!(together.oversized_primitive, None);
        assert_eq!(scene.prepared_model_remaining(second), Some(2));
        limits.target_upload_bytes = 4096;
        for _ in 0..3 {
            let part = prepare(&mut target, &mut scene, limits)?;
            assert_eq!(part.touched_models, 1);
            assert_eq!(part.published_models, 1);
        }
        let done = prepare(&mut target, &mut scene, limits)?;
        assert!(done.ready());
        assert_eq!(done.occupied_models, 3);
        assert_eq!(done.uploaded_bytes(), 0);
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn material_failure_stops_draw_and_retains_prior_models() -> Result<()> {
    let mut target = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let mut scene = new_scene(route)?;
        let mut models = Assets::new();
        let good = models.insert(Model::cube(0.4)?);
        let bad = models.insert(Model::new(
            vec![Mesh::new(None, vec![MeshPrimitive::cube(0.5)?])?],
            vec![],
            vec![],
        )?);
        let later = models.insert(Model::cube(0.3)?);
        let views = snapshot(&mut scene, &models, &[good, bad, later])?;
        let failure = step(&mut target, |f| {
            scene.prepare_snapshots_for_frame(f, &models, &views, Default::default())
        })
        .unwrap_err();
        assert!(matches!(failure,
            Game3dSceneError::Lambert(LitSceneRenderError::UnboundMaterial { model, .. })
            | Game3dSceneError::Pbr(PbrSceneRenderError::UnboundMaterial { model, .. }) if model == bad));
        assert!(scene.is_model_resident(&models, good));
        assert!(!scene.is_model_resident(&models, bad));
        assert!(!scene.is_model_resident(&models, later));
        assert!(
            matches!(step(&mut target, |f| scene.draw_snapshot(f, &models, &views[0])),
            Err(Game3dSceneError::SnapshotUpload(Fault::NotResident(id))) if id == bad)
        );
        assert!(scene.invalidate_model(bad));
        let replacement = snapshot(&mut scene, &models, &[good, later])?;
        scene.resume_eager_model_uploads();
        let eager = step(&mut target, |f| {
            scene.draw_snapshot(f, &models, &replacement[0])
        })?;
        assert_eq!(eager.draw.cache_misses, 1);
        assert!(scene.is_model_resident(&models, later));
    }
    Ok(())
}
