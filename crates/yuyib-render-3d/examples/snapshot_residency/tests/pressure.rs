use super::snapshot;
use crate::{Result, Sample, new_scene, step};
use yuyib_render::OffscreenRenderer;
use yuyib_render_3d::{
    Game3dSceneError, Game3dShading, ManagedUploadError3d as Managed, ManagedUploadReport3d,
    ModelPrefetchZone3d as Zone, ModelReclaimPolicy3d, ModelUploadBudget3d, ReclaimedModel3d,
    SnapshotUploadBudget3d, SnapshotUploadError3d as Fault,
};

type Attempt = std::result::Result<ManagedUploadReport3d, Managed>;

fn rejection(result: Attempt) -> Game3dSceneError {
    let Managed::Scene { source, released } = result.unwrap_err() else {
        panic!("expected scene validation error");
    };
    assert!(released.is_empty());
    *source
}

fn assert_frame_in_use(result: Attempt) {
    assert!(matches!(
        rejection(result),
        Game3dSceneError::SnapshotUpload(Fault::FrameInUse(_))
    ));
}

fn policy(maximum_release_bytes: u64) -> ModelReclaimPolicy3d {
    ModelReclaimPolicy3d {
        reserve_models: 0,
        maximum_releases: 1,
        maximum_release_bytes,
    }
}

fn limits() -> SnapshotUploadBudget3d {
    SnapshotUploadBudget3d {
        maximum_models: 1,
        maximum_resident_models: 2,
        target_upload_bytes: 220,
        upload: ModelUploadBudget3d {
            maximum_texture_slots: 2,
            maximum_primitives: 1,
            target_texture_bytes: 4,
            target_geometry_bytes: 216,
        },
    }
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn explicit_policy_keeps_partial_uploads_at_capacity() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let sample = Sample::new()?;
        let mut scene = new_scene(route)?;
        let ids = [sample.panels[0], sample.panels[1], sample.hidden];
        let inactive = Zone::new([50.0; 3], [60.0; 3], 0.0, &ids)?;
        for (i, &id) in ids.iter().enumerate() {
            sample.queue(&mut scene, id)?;
            let views = snapshot(&mut scene, &sample.models, &[id])?;
            assert_eq!(
                scene.release_inactive_zone_models(&views, &[inactive], 1)?,
                0
            );
            let result = step(&mut gpu, |f| {
                scene.prepare_snapshots_with_zones_for_frame(
                    f,
                    &sample.models,
                    &views,
                    &[inactive],
                    limits(),
                    0,
                )
            });
            if i == 2 {
                assert!(matches!(
                    result,
                    Err(Game3dSceneError::SnapshotUpload(Fault::ResidencyLimit {
                        maximum: 2,
                        required: 3
                    }))
                ));
                assert_eq!(scene.prepared_model_remaining(id), Some(2));
                break;
            }
            let r = result?;
            assert_eq!(r.total.uploaded_bytes(), 220);
            assert!(!r.visible_ready());
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn same_frame_retry_does_not_spend_slots_or_cancel_protected_work() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let sample = Sample::new()?;
        let models = &sample.models;
        let mut scene = new_scene(route)?;
        let [a, b] = sample.panels;
        for id in [a, b, sample.hidden] {
            sample.queue(&mut scene, id)?;
        }
        let first = snapshot(&mut scene, models, &[a])?;
        let second = snapshot(&mut scene, models, &[b])?;
        let third = snapshot(&mut scene, models, &[sample.hidden])?;
        for views in [&first, &second] {
            let r = step(&mut gpu, |frame| {
                scene.prepare_managed_snapshots_for_frame(
                    frame,
                    models,
                    views,
                    &[],
                    limits(),
                    policy(220),
                )
            })?;
            assert!(r.released.is_empty());
            assert_eq!(r.upload.total.uploaded_bytes(), 220);
        }
        let both = Zone::new([-10.0; 3], [10.0; 3], 0.0, &sample.panels)?;
        let keep = [a];
        let protect = Zone::new([-10.0; 3], [10.0; 3], 0.0, &keep)?;
        step(&mut gpu, |frame| -> Result<()> {
            let mut attempt = |zones: &[Zone<'_>], p| {
                scene.prepare_managed_snapshots_for_frame(frame, models, &third, zones, limits(), p)
            };
            assert!(matches!(
                attempt(&[both], policy(220)),
                Err(Managed::Pressure {
                    maximum: 2,
                    required: 3,
                    reclaimable: 0,
                    minimum_release_bytes: None,
                    ..
                })
            ));
            assert!(matches!(
                attempt(&[], policy(219)),
                Err(Managed::Pressure {
                    reclaimable: 2,
                    minimum_release_bytes: Some(220),
                    paused: false,
                    ..
                })
            ));
            assert!(matches!(
                attempt(&[], policy(0)),
                Err(Managed::Pressure { paused: true, .. })
            ));
            let r = attempt(&[protect], policy(220))?;
            assert_eq!(
                r.released,
                [ReclaimedModel3d {
                    model: b,
                    bytes: 220,
                    was_ready: false
                }]
            );
            assert_eq!(r.upload.total.uploaded_bytes(), 220);
            assert!(!r.upload.visible_ready());
            assert_frame_in_use(attempt(&[], policy(220)));
            assert!(matches!(
                scene.prepare_snapshots_for_frame(frame, models, &third, limits()),
                Err(Game3dSceneError::SnapshotUpload(Fault::FrameInUse(_)))
            ));
            assert_eq!(
                scene.model_upload_progress(models, a)?.completed_primitives,
                1
            );
            assert!(matches!(
                scene.model_upload_progress(models, b),
                Err(Game3dSceneError::SnapshotUpload(Fault::MissingPreparation(id))) if id == b
            ));
            assert!(matches!(
                scene.draw_snapshot(frame, models, &third[0]),
                Err(Game3dSceneError::SnapshotUpload(Fault::NotResident(_)))
            ));
            Ok(())
        })?;
        let done = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(f, models, &third, &[], limits(), policy(220))
        })?;
        assert!(done.upload.visible_ready());
        assert_eq!(done.upload.total.uploaded_bytes(), 216);
        assert!(done.released.is_empty());
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn manual_publications_and_decoded_queues_are_not_owned() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let sample = Sample::new()?;
        let models = &sample.models;
        let mut scene = new_scene(route)?;
        let [manual, owned] = sample.panels;
        for id in [manual, owned, sample.hidden] {
            sample.queue(&mut scene, id)?;
        }
        let views = snapshot(&mut scene, models, &[manual])?;
        let progress = step(&mut gpu, |f| -> Result<_> {
            let progress =
                scene.prepare_model_for_frame_with_budget(f, models, manual, limits().upload)?;
            assert_frame_in_use(scene.prepare_managed_snapshots_for_frame(
                f,
                models,
                &views,
                &[],
                limits(),
                policy(436),
            ));
            Ok(progress)
        })?;
        assert_eq!(progress.completed_primitives, 1);
        let next = snapshot(&mut scene, models, &[owned])?;
        let other = snapshot(&mut scene, models, &[sample.shared])?;
        let _r = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(f, models, &next, &[], limits(), policy(436))
        })?;
        let mut budget = SnapshotUploadBudget3d {
            maximum_resident_models: 2,
            ..Default::default()
        };
        let r = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(f, models, &other, &[], budget, policy(436))
        })?;
        assert_eq!(
            r.released,
            [ReclaimedModel3d {
                model: owned,
                was_ready: false,
                bytes: 220
            }]
        );
        assert!(r.upload.visible_ready());
        assert_eq!(scene.prepared_model_remaining(sample.hidden), Some(2));
        let promoted = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(f, models, &views, &[], budget, policy(436))
        })?;
        assert!(promoted.upload.visible_ready());
        let again = snapshot(&mut scene, models, &[sample.hidden])?;
        budget.maximum_resident_models = 1;
        assert!(matches!(
            step(&mut gpu, |f| scene.prepare_managed_snapshots_for_frame(
                f,
                models,
                &again,
                &[],
                budget,
                policy(2048)
            )),
            Err(Managed::Pressure {
                required: 3,
                maximum: 1,
                reclaimable: 1,
                ..
            })
        ));
        assert!(scene.is_model_resident(models, manual));
        assert!(scene.is_model_resident(models, sample.shared));
        assert_eq!(scene.prepared_model_remaining(sample.hidden), Some(2));
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn drawing_a_resident_view_first_forbids_reclaiming_it_in_the_same_frame() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    let sample = Sample::new()?;
    let models = &sample.models;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let mut scene = new_scene(route)?;
        let a = snapshot(&mut scene, models, &[sample.shared])?;
        let b = snapshot(&mut scene, models, &[sample.warm])?;
        let budget = SnapshotUploadBudget3d {
            maximum_resident_models: 1,
            ..Default::default()
        };
        let first = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(f, models, &a, &[], budget, policy(912))
        })?;
        assert!(first.upload.visible_ready());
        step(&mut gpu, |f| -> Result<()> {
            assert_eq!(scene.draw_snapshot(f, models, &a[0])?.draw.cache_misses, 0);
            let result =
                scene.prepare_managed_snapshots_for_frame(f, models, &b, &[], budget, policy(912));
            assert_frame_in_use(result);
            assert!(scene.is_model_resident(models, sample.shared));
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn release_count_and_sum_of_bytes_bound_multiple_frames_in_fifo_order() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let sample = Sample::new()?;
        let models = &sample.models;
        for (maximum_releases, maximum_release_bytes) in [(1, 440), (2, 439), (2, 440)] {
            let mut scene = new_scene(route)?;
            for id in sample.panels {
                sample.queue(&mut scene, id)?;
                let view = snapshot(&mut scene, models, &[id])?;
                let r = step(&mut gpu, |f| {
                    scene.prepare_managed_snapshots_for_frame(
                        f,
                        models,
                        &view,
                        &[],
                        limits(),
                        policy(220),
                    )
                })?;
                assert_eq!(r.upload.total.uploaded_bytes(), 220);
            }
            let [left] = snapshot(&mut scene, models, &[sample.warm])?;
            let [right] = snapshot(&mut scene, models, &[sample.shared])?;
            let cameras = [left, right];
            let p = ModelReclaimPolicy3d {
                maximum_releases,
                maximum_release_bytes,
                reserve_models: 0,
            };
            let budget = SnapshotUploadBudget3d {
                maximum_resident_models: 2,
                ..Default::default()
            };
            let mut order = Vec::new();
            for tick in 0..2 {
                let r = step(&mut gpu, |f| -> Result<_> {
                    if tick == 0 {
                        for paused in [
                            SnapshotUploadBudget3d {
                                maximum_models: 0,
                                ..budget
                            },
                            SnapshotUploadBudget3d {
                                target_upload_bytes: 0,
                                ..budget
                            },
                        ] {
                            assert!(matches!(
                                scene.prepare_managed_snapshots_for_frame(
                                    f,
                                    models,
                                    &cameras,
                                    &[],
                                    paused,
                                    p
                                ),
                                Err(Managed::Pressure { paused: true, .. })
                            ));
                        }
                    }
                    let report = scene.prepare_managed_snapshots_for_frame(
                        f,
                        models,
                        &cameras,
                        &[],
                        budget,
                        p,
                    )?;
                    assert_frame_in_use(scene.prepare_managed_snapshots_for_frame(
                        f,
                        models,
                        &cameras,
                        &[],
                        budget,
                        p,
                    ));
                    Ok(report)
                })?;
                let single = maximum_releases == 1 || maximum_release_bytes == 439;
                assert_eq!(r.released.len(), if single { 1 } else { 2 });
                assert!(
                    r.released.iter().map(|old| old.bytes).sum::<u64>() <= maximum_release_bytes
                );
                order.extend(r.released.iter().map(|old| old.model));
                if r.remaining_releases == 0 {
                    assert!(r.upload.visible_ready());
                    assert_eq!(r.upload.total.uploaded_bytes(), 1824);
                    break;
                }
                assert!(single && tick == 0 && !r.upload.visible_ready());
                assert_eq!(r.remaining_releases, 1);
                assert_eq!(r.upload.total.uploaded_bytes(), 0);
            }
            assert_eq!(order, sample.panels);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn texture_phase_cancellation_keeps_authored_bounds_and_can_restart() -> Result<()> {
    use yuyib_game_3d::{LocalAabb3d, ModelBoundsRegistry3d};
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let sample = Sample::new()?;
        let models = &sample.models;
        let mut scene = new_scene(route)?;
        let [a, b] = sample.panels;
        for id in [a, b] {
            sample.queue(&mut scene, id)?;
        }
        let first = snapshot(&mut scene, models, &[a])?;
        let second = snapshot(&mut scene, models, &[b])?;
        let mut budget = limits();
        budget.maximum_resident_models = 1;
        budget.upload.maximum_texture_slots = 1;
        let r = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(f, models, &first, &[], budget, policy(4))
        })?;
        assert_eq!(r.upload.total.uploaded_bytes(), 4);
        assert_eq!(scene.prepared_model_remaining(a), Some(1));
        let mut bounds = ModelBoundsRegistry3d::new();
        let outside = LocalAabb3d::new([900.0; 3], [901.0; 3])?;
        bounds.insert_model(a, outside);
        for i in 0..2 {
            bounds.insert_mesh(a, i, outside);
        }
        scene.extend_model_bounds(bounds);
        let r = step(&mut gpu, |f| -> Result<_> {
            assert!(matches!(
                scene.prepare_managed_snapshots_for_frame(
                    f,
                    models,
                    &second,
                    &[],
                    budget,
                    policy(3)
                ),
                Err(Managed::Pressure {
                    minimum_release_bytes: Some(4),
                    ..
                })
            ));
            Ok(scene.prepare_managed_snapshots_for_frame(
                f,
                models,
                &second,
                &[],
                budget,
                policy(4),
            )?)
        })?;
        assert_eq!(
            r.released,
            [ReclaimedModel3d {
                model: a,
                bytes: 4,
                was_ready: false
            }]
        );
        assert_eq!(scene.prepared_model_remaining(a), None);
        assert_eq!(
            snapshot(&mut scene, models, &[a])?[0]
                .models()
                .model_count(),
            0
        );
        sample.queue(&mut scene, a)?;
        let r = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(f, models, &first, &[], budget, policy(4))
        })?;
        assert_eq!(r.upload.total.uploaded_bytes(), 4);
        assert_eq!(scene.prepared_model_remaining(a), Some(1));
        assert_eq!(r.released[0].model, b);
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn only_the_inactive_panel_can_leave_when_overlays_and_casters_share_views() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let sample = Sample::new()?;
        let mut scene = new_scene(route)?;
        for id in [sample.panels[0], sample.panels[1], sample.hidden] {
            sample.queue(&mut scene, id)?;
        }
        let models = &sample.models;
        let mut current = sample.views(&mut scene, true)?;
        let count = 5 + usize::from(route == Game3dShading::Pbr);
        let budget = SnapshotUploadBudget3d {
            maximum_resident_models: count,
            target_upload_bytes: u64::MAX,
            upload: ModelUploadBudget3d {
                target_texture_bytes: u64::MAX,
                ..Default::default()
            },
            ..Default::default()
        };
        let r = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(
                f,
                models,
                &current,
                &[],
                budget,
                policy(1024),
            )
        })?;
        assert!(r.upload.visible_ready());
        assert_eq!(r.upload.total.occupied_models, count);
        scene.set_view_mask(yuyib_ecs::ViewMask::BASE);
        let [new] = snapshot(&mut scene, models, &[sample.hidden])?;
        assert_eq!(new.models().model_count(), 1);
        current[1] = new;
        let r = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(
                f,
                models,
                &current,
                &[],
                budget,
                policy(1024),
            )
        })?;
        assert!(r.upload.visible_ready());
        assert_eq!(
            r.released,
            [ReclaimedModel3d {
                model: sample.panels[1],
                bytes: 436,
                was_ready: true
            }]
        );
        assert!(scene.is_model_resident(models, sample.overlay));
        assert!(scene.is_model_resident(models, sample.shared));
        assert_eq!(
            scene.is_model_resident(models, sample.caster),
            route == Game3dShading::Pbr
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn rapid_zone_changes_match_direct_readback() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(crate::WIDTHS.iter().sum(), crate::HEIGHT)?;
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        crate::pressure::verify(&mut gpu, route)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn invalid_replacements_leave_the_slot_and_frame_available() -> Result<()> {
    use yuyib_model::{Mesh, MeshPrimitive, Model};
    use yuyib_render_3d::{LitSceneRenderError, PbrSceneRenderError};

    let mut gpu = OffscreenRenderer::new(128, 128)?;
    let mut sample = Sample::new()?;
    let bad = sample.models.insert(Model::new(
        vec![Mesh::new(None, vec![MeshPrimitive::cube(0.5)?])?],
        vec![],
        vec![],
    )?);
    let models = &sample.models;
    let budget = SnapshotUploadBudget3d {
        maximum_resident_models: 1,
        ..Default::default()
    };
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let mut scene = new_scene(route)?;
        let first = snapshot(&mut scene, models, &[sample.shared])?;
        let unbound = snapshot(&mut scene, models, &[bad])?;
        let missing = snapshot(&mut scene, models, &[sample.hidden])?;
        let next = snapshot(&mut scene, models, &[sample.warm])?;
        let loaded = step(&mut gpu, |f| {
            let result = scene.prepare_managed_snapshots_for_frame(
                f,
                models,
                &missing,
                &[],
                budget,
                policy(2048),
            );
            assert!(matches!(
                rejection(result),
                Game3dSceneError::SnapshotUpload(Fault::MissingPreparation(id)) if id == sample.hidden
            ));
            assert!(matches!(
                scene.draw_snapshot(f, models, &first[0]),
                Err(Game3dSceneError::SnapshotUpload(Fault::NotResident(id))) if id == sample.shared
            ));
            scene.prepare_managed_snapshots_for_frame(f, models, &first, &[], budget, policy(2048))
        })?;
        assert!(loaded.upload.visible_ready());
        step(&mut gpu, |f| -> Result<()> {
            let mut replace = |views: &[_]| {
                scene.prepare_managed_snapshots_for_frame(
                    f,
                    models,
                    views,
                    &[],
                    budget,
                    policy(2048),
                )
            };
            assert!(matches!(
                rejection(replace(&unbound)),
                Game3dSceneError::Lambert(LitSceneRenderError::UnboundMaterial { model, .. })
                | Game3dSceneError::Pbr(PbrSceneRenderError::UnboundMaterial { model, .. }) if model == bad
            ));
            assert!(matches!(
                rejection(replace(&missing)),
                Game3dSceneError::SnapshotUpload(Fault::MissingPreparation(id)) if id == sample.hidden
            ));
            let r = replace(&next)?;
            assert_eq!(
                r.released,
                [ReclaimedModel3d {
                    model: sample.shared,
                    bytes: loaded.upload.total.uploaded_bytes(),
                    was_ready: true,
                }]
            );
            assert!(r.upload.visible_ready());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn manual_takeover_protects_only_the_current_shading_cache() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    let sample = Sample::new()?;
    let models = &sample.models;
    let mut scene = new_scene(Game3dShading::Lambert)?;
    let budget = SnapshotUploadBudget3d {
        maximum_resident_models: 1,
        ..Default::default()
    };
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        scene.set_shading(route);
        let views = snapshot(&mut scene, models, &[sample.shared])?;
        let r = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(f, models, &views, &[], budget, policy(2048))
        })?;
        assert!(r.upload.visible_ready());
    }
    assert!(step(&mut gpu, |f| scene.prepare_model_for_frame(
        f,
        models,
        sample.shared,
        1
    ))?);
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        scene.set_shading(route);
        let views = snapshot(&mut scene, models, &[sample.warm])?;
        let result = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(f, models, &views, &[], budget, policy(2048))
        });
        if route == Game3dShading::Lambert {
            let r = result?;
            assert_eq!(r.released[0].model, sample.shared);
            assert!(r.upload.visible_ready());
        } else {
            assert!(matches!(
                result,
                Err(Managed::Pressure { reclaimable: 0, .. })
            ));
            assert!(scene.is_model_resident(models, sample.shared));
            assert!(!scene.is_model_resident(models, sample.warm));
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn stale_upload_cannot_take_over_a_reused_asset_slot() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(128, 128)?;
    let budget = SnapshotUploadBudget3d {
        maximum_resident_models: 1,
        ..limits()
    };
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let mut sample = Sample::new()?;
        let mut scene = new_scene(route)?;
        let old = sample.panels[0];
        sample.queue(&mut scene, old)?;
        let before = snapshot(&mut scene, &sample.models, &[old])?;
        let first = step(&mut gpu, |f| {
            scene.prepare_managed_snapshots_for_frame(
                f,
                &sample.models,
                &before,
                &[],
                budget,
                policy(220),
            )
        })?;
        assert!(!first.upload.visible_ready());
        let source = sample.models.remove(old).ok_or("missing fixture")?;
        let new = sample.models.insert(source);
        assert_ne!(old, new);
        sample.queue(&mut scene, new)?;
        let models = &sample.models;
        let after = snapshot(&mut scene, models, &[new])?;
        let r = step(&mut gpu, |f| {
            let stale = scene.prepare_managed_snapshots_for_frame(
                f,
                models,
                &before,
                &[],
                budget,
                policy(220),
            );
            assert!(matches!(
                rejection(stale),
                Game3dSceneError::SnapshotUpload(Fault::Unavailable { model, state: None }) if model == old
            ));
            scene.prepare_managed_snapshots_for_frame(f, models, &after, &[], budget, policy(220))
        })?;
        assert_eq!(
            r.released,
            [ReclaimedModel3d {
                model: old,
                bytes: 220,
                was_ready: false
            }]
        );
        assert_eq!(r.upload.total.uploaded_bytes(), 220);
        scene.resume_eager_model_uploads();
        let other = snapshot(&mut scene, models, &[sample.shared])?;
        assert!(matches!(
            step(&mut gpu, |f| {
                scene.prepare_managed_snapshots_for_frame(
                    f,
                    models,
                    &other,
                    &[],
                    budget,
                    policy(220),
                )
            }),
            Err(Managed::Pressure { reclaimable: 0, .. })
        ));
        assert_eq!(
            scene
                .model_upload_progress(models, new)?
                .completed_primitives,
            1
        );
    }
    Ok(())
}
