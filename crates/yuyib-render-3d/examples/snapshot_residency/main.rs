//! Один бюджет на две камеры, сравнение с прямой отрисовкой на GPU.
//! `cargo run --release -p yuyib-render-3d --example snapshot_residency`

mod fixture;
mod pressure;
mod scale;
mod zones;

#[cfg(test)]
mod tests;

use std::{error::Error, time::Instant};

use yuyib_assets::Assets;
use yuyib_model::{Model, ModelHandle};
use yuyib_render::{
    CapturedFrameRgba8, ClearColor, OffscreenRenderer, RenderFrame, RenderViewport,
};
use yuyib_render_3d::{
    Game3dScene, Game3dSceneError, Game3dSceneStats, Game3dShading, ModelUploadBudget3d,
    SceneSnapshot3d, SnapshotUploadBudget3d, SnapshotUploadError3d as Fault,
    SnapshotUploadReport3d,
};

use fixture::{HEIGHT, Sample, WIDTHS, new_scene};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const BLACK: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 1.0);

// All models use generated textures. The executable can run without the source tree.
fn asset_root() -> Result<std::path::PathBuf> {
    let mut root = std::env::current_exe()?;
    if !root.pop() {
        return Err("cannot determine the example directory".into());
    }
    Ok(root)
}

fn viewport(i: usize) -> RenderViewport {
    RenderViewport::new(WIDTHS[..i].iter().sum(), 0, WIDTHS[i], HEIGHT).unwrap()
}

fn step<T>(target: &mut OffscreenRenderer, f: impl FnOnce(&mut RenderFrame<'_>) -> T) -> T {
    let mut result = None;
    target.render_frame(BLACK, |frame| result = Some(f(frame)));
    result.expect("offscreen callback")
}

fn budget() -> SnapshotUploadBudget3d {
    SnapshotUploadBudget3d {
        maximum_models: 2,
        maximum_resident_models: 6,
        target_upload_bytes: 1000,
        upload: ModelUploadBudget3d {
            maximum_texture_slots: 1,
            target_texture_bytes: 8,
            maximum_primitives: 2,
            target_geometry_bytes: 1000,
        },
    }
}

fn capture(
    target: &mut OffscreenRenderer,
    scene: &mut Game3dScene,
    models: &Assets<Model>,
    views: &[SceneSnapshot3d],
    order: [usize; 2],
) -> Result<(CapturedFrameRgba8, [Game3dSceneStats; 2])> {
    let stats = step(target, |frame| -> Result<_> {
        let mut stats = [Game3dSceneStats::default(); 2];
        for i in order {
            stats[i] = frame.with_viewport(viewport(i), |part| -> Result<_> {
                Ok(scene.draw_snapshot(part, models, &views[i])?)
            })??;
        }
        Ok(stats)
    })?;
    Ok((target.capture_rgba8()?, stats))
}

fn differences(a: &CapturedFrameRgba8, b: &CapturedFrameRgba8) -> usize {
    assert_eq!(a.pixels().len(), b.pixels().len());
    a.pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.pixels().as_chunks::<4>().0)
        .filter(|(left, right)| left != right)
        .count()
}

fn verify_coverage(image: &CapturedFrameRgba8) -> [usize; 2] {
    let mut coverage = [0; 2];
    let mut overlay = [0; 2];
    for (i, px) in image.pixels().as_chunks::<4>().0.iter().enumerate() {
        let camera = usize::from(i % image.width() as usize >= WIDTHS[0] as usize);
        if px[2 * camera] > 45 && px[2 * camera] > px[1].saturating_add(20) {
            coverage[camera] += 1;
        }
        if px[1] > px[0].saturating_add(20) && px[1] > px[2].saturating_add(20) {
            overlay[camera] += 1;
        }
    }
    assert!(coverage.iter().all(|n| *n > 500) && overlay.iter().all(|n| *n > 50));
    coverage
}

fn advance(
    target: &mut OffscreenRenderer,
    scene: &mut Game3dScene,
    models: &Assets<Model>,
    views: &[SceneSnapshot3d],
    limits: SnapshotUploadBudget3d,
) -> Result<SnapshotUploadReport3d> {
    step(target, |frame| {
        Ok(scene.prepare_snapshots_for_frame(frame, models, views, limits)?)
    })
}

fn prepare(
    target: &mut OffscreenRenderer,
    sample: &Sample,
    scene: &mut Game3dScene,
    views: &[SceneSnapshot3d],
) -> Result<Vec<SnapshotUploadReport3d>> {
    let models = &sample.models;
    let [left, right] = sample.panels;
    let ready = step(target, |frame| -> Result<_> {
        Ok(scene.prepare_model_for_frame_with_budget(
            frame,
            models,
            sample.warm,
            ModelUploadBudget3d::default(),
        )?)
    })?;
    assert!(ready.ready);
    let mut reports = Vec::new();

    // Камера справа начинает загрузку. До появления левой камеры работа
    // над её панелью запрещена, даже при попытке нарисовать преждевременно.
    let mut slots = budget();
    slots.upload.maximum_primitives = 0;
    let first = step(target, |frame| -> Result<_> {
        let report = scene.prepare_snapshots_for_frame(frame, models, &views[1..], slots)?;
        assert_eq!(report.first_pending, Some(right));
        assert_eq!(report.uploaded_texture_slots, 1);
        assert_eq!(report.uploaded_bytes(), 4);
        frame.with_viewport(viewport(0), |part| {
            assert!(matches!(scene.draw_snapshot(part, models, &views[0]),
                Err(Game3dSceneError::SnapshotUpload(Fault::NotResident(id))) if id == left));
            assert!(matches!(
                scene.prepare_snapshots_for_frame(part, models, views, budget()),
                Err(Game3dSceneError::SnapshotUpload(Fault::FrameInUse(_)))
            ));
        })?;
        Ok(report)
    })?;
    reports.push(first);
    let paused = scene.model_upload_progress(models, right)?;
    assert_eq!(paused.completed_texture_slots, 1);
    assert_eq!(scene.prepared_model_remaining(left), Some(2));

    // Теперь видна только левая камера. Правая продолжит с того же слота.
    reports.push(advance(target, scene, models, &views[..1], budget())?);
    assert_eq!(scene.model_upload_progress(models, right)?, paused);
    assert_eq!(scene.prepared_model_remaining(left), Some(1));
    assert!(scene.is_model_resident(models, sample.shared));
    assert!(!scene.evict_resident_model(right));

    // Обе камеры активны. На каждом кадре передаём весь актуальный набор.
    for _ in 0..10 {
        let report = advance(target, scene, models, views, budget())?;
        reports.push(report);
        if report.ready() {
            return Ok(reports);
        }
    }
    Err("snapshot publication made insufficient progress".into())
}

fn verify(target: &mut OffscreenRenderer, route: Game3dShading) -> Result<()> {
    let sample = Sample::new()?;
    let models = &sample.models;
    let mut scene = new_scene(route)?;
    let mut direct = new_scene(route)?;
    let views = sample.views(&mut scene, true)?;
    for model in [sample.panels[0], sample.panels[1], sample.hidden] {
        sample.queue(&mut scene, model)?;
    }
    let shadow = usize::from(route == Game3dShading::Pbr);
    let (reference, baseline) = capture(target, &mut direct, models, &views, [0, 1])?;
    let coverage = verify_coverage(&reference);
    let control = sample.views(&mut direct, false)?;
    let (without_caster, _) = capture(target, &mut direct, models, &control, [0, 1])?;
    let shadow_pixels = differences(&reference, &without_caster);
    if shadow == 1 {
        assert!(
            shadow_pixels > 50,
            "off-camera caster must shadow the panels"
        );
    } else {
        assert_eq!(shadow_pixels, 0);
    }

    let start = Instant::now();
    let reports = prepare(target, &sample, &mut scene, &views)?;
    let elapsed = start.elapsed();
    let mut totals = [0_u64; 4];
    for (i, report) in reports.iter().enumerate() {
        assert!(report.uploaded_bytes() <= budget().target_upload_bytes);
        assert!(report.touched_models <= budget().maximum_models);
        assert!(report.uploaded_primitives <= budget().upload.maximum_primitives);
        assert!(report.uploaded_texture_slots <= budget().upload.maximum_texture_slots);
        assert_eq!(
            (report.oversized_texture, report.oversized_primitive),
            (None, None)
        );
        totals[0] += report.uploaded_texture_slots as u64;
        totals[1] += report.uploaded_texture_bytes;
        totals[2] += report.uploaded_primitives as u64;
        totals[3] += report.uploaded_geometry_bytes;
        println!(
            "{route:?} frame={} required={} touched={} new={} occupied={} slots={} primitives={} bytes={} ready={}",
            i + 1,
            report.required_models,
            report.touched_models,
            report.published_models,
            report.occupied_models,
            report.uploaded_texture_slots,
            report.uploaded_primitives,
            report.uploaded_bytes(),
            report.ready()
        );
    }
    assert_eq!(
        totals,
        [4, 8, 6 + shadow as u64, 2688 + 912 * shadow as u64]
    );
    assert_eq!(
        reports.iter().map(|r| r.published_models).sum::<usize>(),
        4 + shadow
    );
    assert_eq!(scene.is_model_resident(models, sample.caster), shadow != 0);
    assert!(scene.is_model_resident(models, sample.overlay));
    assert!(!scene.is_model_resident(models, sample.hidden));
    assert_eq!(scene.prepared_model_remaining(sample.hidden), Some(2));

    let repeat = advance(target, &mut scene, models, &views, budget())?;
    assert!(repeat.ready());
    assert_eq!(repeat.draw_records, 12 + shadow * 10);
    assert_eq!(repeat.already_resident, 5 + shadow);
    assert_eq!(repeat.occupied_models, repeat.already_resident);
    assert_eq!(repeat.touched_models, 0);
    assert_eq!(repeat.uploaded_bytes(), 0);
    for order in [[0, 1], [1, 0]] {
        let (actual, stats) = capture(target, &mut scene, models, &views, order)?;
        assert_eq!(differences(&reference, &actual), 0);
        for (view, expected) in stats.iter().zip(baseline) {
            assert_eq!(view.draw.cache_misses, 0);
            assert_eq!(view.draw.material_bind_group_creations, 0);
            assert_eq!(view.draw.primitive_draws, expected.draw.primitive_draws);
            assert_eq!(view.shadow.primitive_draws, expected.shadow.primitive_draws);
        }
    }
    println!(
        "{route:?} pixels={} coverage={coverage:?} shadow_pixels={shadow_pixels} differences=0 warm_bytes=0 preparation={elapsed:?}",
        reference.width() * reference.height()
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let run: fn(&mut OffscreenRenderer, Game3dShading) -> Result<()> =
        match (args.next(), args.next()) {
            (None, None) => verify,
            (Some(flag), None) if flag == "--zones" => zones::verify,
            (Some(flag), None) if flag == "--pressure" => pressure::verify,
            (Some(flag), None) if flag == "--bench" => |gpu, route| {
                verify(gpu, route)?;
                zones::verify(gpu, route)?;
                scale::measure(gpu, route)
            },
            _ => return Err("usage: snapshot_residency [--bench | --zones | --pressure]".into()),
        };
    let mut target = OffscreenRenderer::new(WIDTHS.iter().sum(), HEIGHT)?;
    let info = target.with_raw_gpu(|device, _| device.adapter_info());
    println!("backend={:?} type={:?}", info.backend, info.device_type);
    for route in [Game3dShading::Lambert, Game3dShading::Pbr] {
        run(&mut target, route)?;
    }
    Ok(())
}
