use std::time::Instant;

use yuyib_assets::Assets;
use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_game_3d::{Model3d, Transform3d};
use yuyib_model::Model;
use yuyib_render::OffscreenRenderer;
use yuyib_render_3d::{
    Game3dScene, Game3dSceneConfig, Game3dShading, ModelUploadBudget3d, SnapshotUploadBudget3d,
};

use super::{HEIGHT, Result, WIDTHS, capture, step};

const TOTAL: usize = 4096;
const VISIBLE: usize = 256;
const PER_FRAME: usize = 32;

pub fn measure(target: &mut OffscreenRenderer, route: Game3dShading) -> Result<()> {
    let mut scene = Game3dScene::new(
        env!("CARGO_MANIFEST_DIR"),
        Game3dSceneConfig::default().with_shading(route),
    )?;
    let mut models = Assets::new();
    let mut world = World::new();
    let mut handles = Vec::with_capacity(TOTAL);
    for id in 0..TOTAL {
        let handle = models.insert(Model::cube(0.018)?);
        if id >= VISIBLE {
            // Половина отсечена фрустумом, половина исключена маской.
            let (x, mask) = if id % 2 == 0 { (80.0, 3) } else { (0.0, 4) };
            world.spawn((
                Model3d::new(handle),
                Transform3d::from_translation([x, 0.0, 0.0]),
                ViewMask::from_bits(mask),
            ));
        }
        handles.push(handle);
    }
    for i in 0..4096_u16 {
        let id = usize::from(i) % VISIBLE;
        let x = (f32::from(i % 64) - 31.5) * 0.045;
        let y = (f32::from(i / 64) - 31.5) * 0.045;
        world.spawn((
            Model3d::new(handles[id]).with_render_order(i32::try_from(id)?),
            Transform3d::from_translation([x, y, 0.0]),
            ViewMask::from_bits(3),
        ));
    }
    let mut views = Vec::new();
    for (i, width) in WIDTHS.into_iter().enumerate() {
        scene.set_view_mask(ViewMask::from_bits(1 << i));
        scene.camera_mut().position[0] = if i == 0 { -0.15 } else { 0.15 };
        views.push(scene.extract_snapshot(&mut world, &models, [width, HEIGHT])?);
    }

    let limits = SnapshotUploadBudget3d {
        maximum_models: PER_FRAME,
        maximum_resident_models: VISIBLE,
        target_upload_bytes: 912 * PER_FRAME as u64,
        upload: ModelUploadBudget3d {
            maximum_primitives: PER_FRAME,
            ..Default::default()
        },
    };
    let mut times = Vec::new();
    for i in 0..(VISIBLE / PER_FRAME + 31) {
        let (report, elapsed) = step(target, |frame| {
            let start = Instant::now();
            let report = scene.prepare_snapshots_for_frame(frame, &models, &views, limits);
            (report, start.elapsed())
        });
        let report = report?;
        assert_eq!(report.required_models, VISIBLE);
        assert_eq!(report.draw_records, 8192);
        if i < VISIBLE / PER_FRAME {
            assert_eq!(report.published_models, PER_FRAME);
            assert_eq!(report.occupied_models, (i + 1) * PER_FRAME);
            assert_eq!(report.uploaded_bytes(), limits.target_upload_bytes);
            assert_eq!(report.ready(), i + 1 == VISIBLE / PER_FRAME);
        } else {
            assert!(report.ready());
            assert_eq!(report.already_resident, VISIBLE);
            assert_eq!((report.touched_models, report.uploaded_bytes()), (0, 0));
        }
        times.push(elapsed);
    }
    for (i, &id) in handles.iter().enumerate() {
        assert_eq!(scene.is_model_resident(&models, id), i < VISIBLE);
    }
    let (capture, stats) = capture(target, &mut scene, &models, &views, [0, 1])?;
    for view in stats {
        assert_eq!(view.draw.cache_misses, 0);
        assert_eq!(view.draw.primitive_draws, 4096);
    }
    let pixels = capture
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 4)
        .count();
    assert!(pixels > 4096);
    let (cold, hot) = times.split_at_mut(VISIBLE / PER_FRAME);
    let cold_total: std::time::Duration = cold.iter().sum();
    hot.sort_unstable();
    println!(
        "{route:?} models={TOTAL} resident={VISIBLE} records=8192 pixels={pixels} peak_bytes={} frames={} prepare_cpu={cold_total:?} warm_n=31 median={:?} p95={:?} hidden_uploads=0",
        limits.target_upload_bytes,
        cold.len(),
        hot[15],
        hot[29]
    );
    Ok(())
}
