use yuyib_assets::Assets;
use yuyib_model::Model;
use yuyib_render::OffscreenRenderer;
use yuyib_render_3d::{
    Game3dSceneError::SnapshotUpload, Game3dShading, ModelPrefetchZone3d as Zone,
    SnapshotUploadBudget3d, SnapshotUploadError3d as Fault,
};

use super::snapshot;
use crate::{HEIGHT, Result, Sample, WIDTHS, budget, new_scene, step, zones};

const ROUTES: [Game3dShading; 2] = [Game3dShading::Lambert, Game3dShading::Pbr];

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn optional_material_errors_leave_the_camera_drawable_and_do_not_claim_slots() -> Result<()> {
    use yuyib_model::{Material, MaterialIndex, Mesh, MeshPrimitive, SpecularGlossinessMaterial};
    use yuyib_render_3d::{
        Game3dScene, Game3dSceneConfig, Game3dSceneError, LitSceneRenderError, PbrSceneRenderError,
        UnboundMaterialPolicy3d,
    };

    let mut gpu = OffscreenRenderer::new(128, 128)?;
    let mut models = Assets::new();
    let visible = models.insert(Model::cube(0.5)?);
    let missing = models.insert(Model::new(
        vec![Mesh::new(None, vec![MeshPrimitive::cube(0.4)?])?],
        vec![],
        vec![],
    )?);
    let specular = models.insert(Model::new(
        vec![Mesh::new(
            None,
            vec![MeshPrimitive::cube(0.4)?.with_material(MaterialIndex::new(0))],
        )?],
        vec![
            Material::new()
                .with_specular_glossiness(SpecularGlossinessMaterial::new([1.0; 4], [0.5; 3], 0.8)),
        ],
        vec![],
    )?);
    let valid = models.insert(Model::cube(0.25)?);
    let ids = [missing, specular, valid];
    let zones = [Zone::new([-10.0; 3], [10.0; 3], 0.0, &ids)?];
    for route in ROUTES {
        for debug in [false, true] {
            let mut config = Game3dSceneConfig::default().with_shading(route);
            if debug {
                config = config.with_unbound_material_policy(UnboundMaterialPolicy3d::DebugMagenta);
            }
            let mut scene = Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config)?;
            let views = snapshot(&mut scene, &models, &[visible])?;
            let count = 2 + usize::from(debug);
            let limits = SnapshotUploadBudget3d {
                maximum_resident_models: count,
                ..Default::default()
            };
            step(&mut gpu, |frame| -> Result<()> {
                let report = scene.prepare_snapshots_with_zones_for_frame(
                    frame, &models, &views, &zones, limits, 0,
                )?;
                assert!(report.visible_ready() && !report.total.ready());
                assert_eq!(report.blocked_models, 4 - count);
                assert_eq!(report.total.occupied_models, count);
                assert_eq!(report.total.published_models, count);
                assert_eq!(scene.is_model_resident(&models, missing), debug);
                assert!(scene.is_model_resident(&models, valid));
                let (id, reason) = report.first_blocked.unwrap();
                if debug {
                    assert_eq!(id, specular);
                    assert!(matches!(
                        *reason,
                        Game3dSceneError::Lambert(LitSceneRenderError::Material { .. })
                            | Game3dSceneError::Pbr(
                                PbrSceneRenderError::SpecularGlossinessUnsupported { .. }
                            )
                    ));
                } else {
                    assert_eq!(id, missing);
                    assert!(matches!(
                        *reason,
                        Game3dSceneError::Lambert(LitSceneRenderError::UnboundMaterial { .. })
                            | Game3dSceneError::Pbr(PbrSceneRenderError::UnboundMaterial { .. })
                    ));
                }
                assert_eq!(
                    scene
                        .draw_snapshot(frame, &models, &views[0])?
                        .draw
                        .cache_misses,
                    0
                );
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn prefetched_view_matches_direct_draw_without_uploads() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(WIDTHS.iter().sum(), HEIGHT)?;
    for route in ROUTES {
        zones::verify(&mut gpu, route)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn zone_shares_bytes_and_reserves_room_for_an_unexpected_camera() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    for route in ROUTES {
        let mut scene = new_scene(route)?;
        let mut models = Assets::new();
        let ids = [0; 4].map(|_| models.insert(Model::cube(0.5).unwrap()));
        let views = snapshot(&mut scene, &models, &ids[..1])?;
        let next = snapshot(&mut scene, &models, &ids[3..])?;
        let near = Zone::new([-10.0; 3], [10.0; 3], 0.0, &ids[..3])?;
        let far = Zone::new([50.0; 3], [60.0; 3], 0.0, &ids[1..])?;
        let zones = [far, near, near];
        let mut limits = SnapshotUploadBudget3d {
            maximum_resident_models: 3,
            target_upload_bytes: 1823,
            ..Default::default()
        };
        let mut advance = |views: &[_], limits| {
            step(&mut gpu, |frame| -> Result<_> {
                Ok(scene.prepare_snapshots_with_zones_for_frame(
                    frame, &models, views, &zones, limits, 1,
                )?)
            })
        };
        let short = advance(&views, limits)?;
        assert!(short.visible_ready() && !short.total.ready());
        assert_eq!((short.active_zones, short.total.required_models), (2, 3));
        assert_eq!(
            (
                short.total.uploaded_bytes(),
                short.total.oversized_primitive
            ),
            (912, None)
        );
        assert_eq!(short.total.first_pending, Some(ids[1]));

        limits.target_upload_bytes = 1;
        let oversized = advance(&views, limits)?;
        assert_eq!(oversized.total.oversized_primitive, Some(ids[1]));
        assert_eq!(
            (
                oversized.total.touched_models,
                oversized.total.uploaded_bytes()
            ),
            (1, 912)
        );
        limits.target_upload_bytes = 1824;
        let full = advance(&views, limits)?;
        assert!(full.visible_ready() && !full.total.ready());
        assert_eq!((full.blocked_models, full.total.occupied_models), (1, 2));
        let (id, reason) = full.first_blocked.unwrap();
        assert_eq!(id, ids[2]);
        assert!(matches!(
            *reason,
            SnapshotUpload(Fault::ResidencyLimit {
                maximum: 2,
                required: 3
            })
        ));

        let switched = advance(&next, limits)?;
        assert!(switched.visible_ready());
        assert_eq!(
            (
                switched.total.published_models,
                switched.total.occupied_models
            ),
            (1, 3)
        );
        assert!(scene.is_model_resident(&models, ids[3]));
        assert!(!scene.is_model_resident(&models, ids[2]));
        assert_eq!(scene.release_inactive_zone_models(&next, &zones, 8)?, 0);
        assert_eq!(scene.release_inactive_zone_models(&next, &[far], 8)?, 1);
        assert!(scene.is_model_resident(&models, ids[3]));
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn partial_prefetch_becomes_visible_without_repeating_the_texture() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    for route in ROUTES {
        let sample = Sample::new()?;
        let models = &sample.models;
        let mut scene = new_scene(route)?;
        let id = sample.panels[0];
        sample.queue(&mut scene, id)?;
        let empty = snapshot(&mut scene, models, &[])?;
        let visible = snapshot(&mut scene, models, &[id])?;
        let zones = [Zone::new([-10.0; 3], [10.0; 3], 0.0, &sample.panels)?];
        let limits = SnapshotUploadBudget3d {
            maximum_resident_models: 1,
            ..budget()
        };
        let first = step(&mut gpu, |frame| -> Result<_> {
            Ok(scene
                .prepare_snapshots_with_zones_for_frame(frame, models, &empty, &zones, limits, 0)?)
        })?;
        assert!(first.visible_ready() && !first.total.ready());
        assert_eq!(first.total.occupied_models, 1);
        assert_eq!(
            (
                first.total.uploaded_texture_slots,
                first.total.uploaded_bytes()
            ),
            (1, 4)
        );
        assert_eq!(scene.release_inactive_zone_models(&[], &zones, 8)?, 0);
        assert_eq!(scene.prepared_model_remaining(id), Some(1));

        step(&mut gpu, |frame| -> Result<()> {
            let promoted = scene.prepare_snapshots_with_zones_for_frame(
                frame, models, &visible, &zones, limits, 1,
            )?;
            assert!(promoted.visible_ready() && !promoted.total.ready());
            assert_eq!(promoted.visible_models, 1);
            assert_eq!(
                (
                    promoted.total.uploaded_texture_slots,
                    promoted.total.uploaded_texture_bytes
                ),
                (1, 0)
            );
            assert_eq!(
                (
                    promoted.total.uploaded_primitives,
                    promoted.total.uploaded_bytes()
                ),
                (2, 432)
            );
            assert_eq!(
                scene
                    .draw_snapshot(frame, models, &visible[0])?
                    .draw
                    .cache_misses,
                0
            );
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn invalid_zone_lists_fail_before_mutation_and_bad_handles_do_not_block_later_models() -> Result<()>
{
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    for route in ROUTES {
        let mut scene = new_scene(route)?;
        let mut sample = Sample::new()?;
        let models = &mut sample.models;
        let stale = models.insert(Model::cube(0.5)?);
        models.remove(stale).unwrap();
        let replacement = models.insert(Model::cube(0.25)?);
        let visible = models.insert(Model::cube(0.5)?);
        let views = snapshot(&mut scene, models, &[visible])?;
        let near = [stale, sample.panels[0], stale, replacement, visible];
        let zone = Zone::new([-10.0; 3], [10.0; 3], 0.0, &near)?;
        let limits = SnapshotUploadBudget3d::default();
        step(&mut gpu, |frame| {
            assert!(matches!(
                scene.prepare_snapshots_with_zones_for_frame(
                    frame,
                    models,
                    &views,
                    &[zone; 257],
                    limits,
                    0
                ),
                Err(SnapshotUpload(Fault::TooManyZones(257)))
            ));
        });
        assert!(!scene.is_model_resident(models, visible));
        let report = step(&mut gpu, |frame| -> Result<_> {
            Ok(scene.prepare_snapshots_with_zones_for_frame(
                frame,
                models,
                &views,
                &[zone],
                limits,
                0,
            )?)
        })?;
        assert!(report.visible_ready() && !report.total.ready());
        assert_eq!(
            (report.total.required_models, report.blocked_models),
            (4, 2)
        );
        let (id, reason) = report.first_blocked.unwrap();
        assert_eq!(id, stale);
        assert!(matches!(
            *reason,
            SnapshotUpload(Fault::Unavailable { state: None, .. })
        ));
        assert_eq!(report.total.published_models, 2);
        let entries = vec![replacement; 65_537];
        let oversized = Zone::new([50.0; 3], [60.0; 3], 0.0, &entries)?;
        assert!(matches!(
            scene.release_inactive_zone_models(&views, &[oversized], 1),
            Err(SnapshotUpload(Fault::TooManyZoneEntries(65_537)))
        ));
        assert!(scene.is_model_resident(models, replacement));
        assert!(scene.is_model_resident(models, visible));
    }
    Ok(())
}
