use yuyib_assets::Assets;
use yuyib_ecs::ViewMask;
use yuyib_model::Model;
use yuyib_render::{CapturedFrameRgba8, OffscreenRenderer};
use yuyib_render_3d::{
    Game3dScene, Game3dShading, ModelPrefetchZone3d as Zone, SceneSnapshot3d,
    SnapshotUploadBudget3d, ZoneUploadReport3d,
};

use super::{Result, Sample, budget, differences, new_scene, step, viewport};

pub(super) fn right_image(
    gpu: &mut OffscreenRenderer,
    scene: &mut Game3dScene,
    models: &Assets<Model>,
    view: &SceneSnapshot3d,
) -> Result<(CapturedFrameRgba8, u64)> {
    let stats = step(gpu, |frame| -> Result<_> {
        frame.with_viewport(viewport(1), |part| -> Result<_> {
            Ok(scene.draw_snapshot(part, models, view)?)
        })?
    })?;
    Ok((gpu.capture_rgba8()?, stats.draw.cache_misses))
}

fn advance(
    gpu: &mut OffscreenRenderer,
    scene: &mut Game3dScene,
    models: &Assets<Model>,
    views: &[SceneSnapshot3d],
    zones: &[Zone<'_>],
    limits: SnapshotUploadBudget3d,
) -> Result<ZoneUploadReport3d> {
    step(gpu, |frame| -> Result<_> {
        Ok(scene.prepare_snapshots_with_zones_for_frame(frame, models, views, zones, limits, 1)?)
    })
}

pub fn verify(gpu: &mut OffscreenRenderer, route: Game3dShading) -> Result<()> {
    let sample = Sample::new()?;
    let models = &sample.models;
    let [left, right] = sample.panels;
    let mut scene = new_scene(route)?;
    let views = sample.views(&mut scene, true)?;
    let mut direct = new_scene(route)?;
    let (reference, misses) = right_image(gpu, &mut direct, models, &views[1])?;
    assert!(misses > 0);
    for id in [left, right, sample.hidden] {
        sample.queue(&mut scene, id)?;
    }
    let next = [sample.shared, right, right];
    let past = [
        left,
        right,
        sample.overlay,
        sample.warm,
        sample.caster,
        sample.hidden,
    ];
    let zones = [
        Zone::new([2.0, -1.0, 2.0], [3.0, 1.0, 4.0], 2.0, &next)?
            .with_view_mask(ViewMask::from_bits(1)),
        Zone::new([10.0; 3], [20.0; 3], 0.0, &past)?,
    ];
    let mut limits = budget();
    limits.maximum_resident_models = 7;
    let mut visible_tick = None;
    let mut ready_tick = None;
    let mut started = false;
    for tick in 1..=16 {
        let report = advance(gpu, &mut scene, models, &views[..1], &zones, limits)?;
        assert_eq!(report.active_zones, 1);
        assert_eq!(report.blocked_models, 0);
        assert_eq!(report.total.required_models, report.visible_models + 1);
        assert!(report.total.uploaded_bytes() <= limits.target_upload_bytes);
        assert!(report.total.touched_models <= limits.maximum_models);
        assert!(report.total.uploaded_texture_slots <= limits.upload.maximum_texture_slots);
        assert!(report.total.uploaded_primitives <= limits.upload.maximum_primitives);
        if !report.visible_ready() {
            assert_eq!(scene.prepared_model_remaining(right), Some(2));
            continue;
        }
        visible_tick.get_or_insert(tick);
        if scene.prepared_model_remaining(right) == Some(1) {
            started = true;
            let ids = [right];
            let abandoned = Zone::new([9.0; 3], [9.0; 3], 0.0, &ids)?;
            assert_eq!(scene.release_inactive_zone_models(&[], &[abandoned], 1)?, 0);
            assert_eq!(scene.prepared_model_remaining(right), Some(1));
        }
        if report.total.ready() {
            ready_tick = Some(tick);
            break;
        }
        assert_eq!(report.total.first_pending, Some(right));
    }
    let visible = visible_tick.ok_or("first camera not ready")?;
    let ready = ready_tick.ok_or("prefetch did not finish")?;
    assert!(started && visible < ready);
    assert_eq!(
        scene.release_inactive_zone_models(&views[..1], &zones, 8)?,
        0
    );
    assert_eq!(
        scene.release_inactive_zone_models(&views[1..], &zones, 0)?,
        0
    );
    assert_eq!(
        scene.release_inactive_zone_models(&views[1..], &zones, 1)?,
        1
    );
    assert!(!scene.is_model_resident(models, left));
    assert_eq!(scene.prepared_model_remaining(sample.hidden), Some(2));
    let paused = SnapshotUploadBudget3d {
        maximum_models: 0,
        ..limits
    };
    let switched = advance(gpu, &mut scene, models, &views[1..], &zones, paused)?;
    assert_eq!(switched.active_zones, 0);
    assert!(switched.total.ready());
    assert_eq!(switched.total.uploaded_bytes(), 0);
    let (actual, misses) = right_image(gpu, &mut scene, models, &views[1])?;
    assert_eq!(misses, 0);
    assert_eq!(differences(&reference, &actual), 0);
    let colored = actual
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[2] > 40)
        .count();
    assert!(colored > 500);
    println!(
        "{route:?} visible_frame={visible} zone_frame={ready} released=1 switch_bytes=0 misses=0 colored={colored} differences=0"
    );
    Ok(())
}
