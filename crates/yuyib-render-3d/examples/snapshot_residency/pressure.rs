//! Две камеры и три места в кэше. Быстрые переходы прерывают загрузку геометрии.

use std::time::{Duration, Instant};

use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_game_3d::{Model3d, Transform3d};
use yuyib_model::ModelHandle;
use yuyib_render::OffscreenRenderer;
use yuyib_render_3d::{
    Game3dScene, Game3dSceneConfig, Game3dShading, ManagedUploadReport3d,
    ModelPrefetchZone3d as Zone, ModelReclaimPolicy3d, ModelUploadBudget3d, ReclaimedModel3d,
    SceneSnapshot3d, SnapshotUploadBudget3d,
};

use super::{
    HEIGHT, Result, Sample, WIDTHS, capture, differences, fixture::panel, step, zones::right_image,
};

const LIMITS: SnapshotUploadBudget3d = SnapshotUploadBudget3d {
    maximum_models: 1,
    maximum_resident_models: 3,
    target_upload_bytes: 220,
    upload: ModelUploadBudget3d {
        maximum_texture_slots: 2,
        maximum_primitives: 1,
        target_texture_bytes: 4,
        target_geometry_bytes: 216,
    },
};

const POLICY: ModelReclaimPolicy3d = ModelReclaimPolicy3d {
    reserve_models: 0,
    maximum_releases: 1,
    maximum_release_bytes: 436,
};

struct Track {
    world: World,
    sample: Sample,
    stops: Vec<(f32, [ModelHandle; 2])>,
}

impl Track {
    fn new() -> Result<Self> {
        let mut sample = Sample::new()?;
        let mut world = World::new();
        let [shared, fixed] = sample.panels;
        world.spawn((
            Model3d::new(fixed),
            Transform3d::from_translation([-8.0, 0.0, 0.0]),
            ViewMask::from_bits(2),
        ));
        let mut stops = Vec::new();
        for n in 0..=16_u8 {
            let x = f32::from(n) * 8.0;
            let model = sample
                .models
                .insert(panel([210 - n * 8, 24 + n * 12, 72, 255])?);
            world.spawn((
                Model3d::new(model),
                Transform3d::from_translation([x, 0.0, 0.0]),
                ViewMask::from_bits(1),
            ));
            stops.push((x, [model, shared]));
        }
        Ok(Self {
            world,
            sample,
            stops,
        })
    }
}

fn views(
    scene: &mut Game3dScene,
    world: &mut World,
    sample: &Sample,
    position: f32,
) -> Result<Vec<SceneSnapshot3d>> {
    let mut views = Vec::new();
    for (i, x) in [position, -8.0].into_iter().enumerate() {
        scene.set_view_mask(ViewMask::from_bits(1 << i));
        scene.camera_mut().position = [x, 0.0, 3.0];
        scene.camera_mut().target = [x, 0.0, 0.0];
        let view = scene.extract_snapshot(world, &sample.models, [WIDTHS[i], HEIGHT])?;
        assert_eq!(view.models().model_count(), 1);
        views.push(view);
    }
    Ok(views)
}

#[derive(Default)]
struct Totals {
    times: Vec<Duration>,
    bytes: u64,
    released_bytes: u64,
    cancellations: usize,
    evictions: usize,
}

impl Totals {
    fn record(&mut self, r: &ManagedUploadReport3d, elapsed: Duration) {
        let upload = r.upload.total;
        assert_eq!(
            (
                r.upload.visible_models,
                r.upload.active_zones,
                upload.required_models
            ),
            (2, 1, 3)
        );
        assert_eq!((r.upload.blocked_models, r.remaining_releases), (0, 0));
        assert_eq!((upload.touched_models, upload.uploaded_primitives), (1, 1));
        assert_eq!(upload.uploaded_geometry_bytes, 216);
        assert!(upload.uploaded_bytes() <= LIMITS.target_upload_bytes);
        assert!(upload.occupied_models <= LIMITS.maximum_resident_models);
        assert!(r.released.len() <= POLICY.maximum_releases);
        self.times.push(elapsed);
        self.bytes += upload.uploaded_bytes();
        for old in &r.released {
            assert!(old.bytes <= POLICY.maximum_release_bytes);
            self.released_bytes += old.bytes;
            self.cancellations += usize::from(!old.was_ready);
            self.evictions += usize::from(old.was_ready);
        }
    }

    fn finish(mut self, route: Game3dShading) {
        assert_eq!(
            (self.times.len(), self.cancellations, self.evictions),
            (46, 24, 8)
        );
        assert_eq!((self.bytes, self.released_bytes), (10_076, 8_768));
        self.times.sort_unstable();
        println!(
            "{route:?} steps=32 cameras=2 frames={} cancelled={} evicted={} peak_models=3 bytes={} released_bytes={} paired_images=9 fixed_only=24 misses=0 differences=0 median={:?} p95={:?}",
            self.times.len(),
            self.cancellations,
            self.evictions,
            self.bytes,
            self.released_bytes,
            (self.times[22] + self.times[23]) / 2,
            self.times[43],
        );
    }
}

fn compare(
    gpu: &mut OffscreenRenderer,
    scene: &mut Game3dScene,
    direct: &mut Game3dScene,
    sample: &Sample,
    views: &[SceneSnapshot3d],
    index: usize,
) -> Result<()> {
    let models = &sample.models;
    let (reference, actual) = if index.is_multiple_of(4) {
        let (reference, _) = capture(gpu, direct, models, views, [0, 1])?;
        let order = if index.is_multiple_of(8) {
            [0, 1]
        } else {
            [1, 0]
        };
        let (actual, stats) = capture(gpu, scene, models, views, order)?;
        assert!(stats.iter().all(|s| s.draw.cache_misses == 0));
        (reference, actual)
    } else {
        // Пока первая камера ждёт второй примитив, вторая должна продолжать рисовать.
        let (reference, _) = right_image(gpu, direct, models, &views[1])?;
        let (actual, misses) = right_image(gpu, scene, models, &views[1])?;
        assert_eq!(misses, 0);
        (reference, actual)
    };
    assert_eq!(differences(&reference, &actual), 0);
    let mut coverage = [0; 2];
    for (i, pixel) in actual.pixels().as_chunks::<4>().0.iter().enumerate() {
        if pixel[..3].iter().any(|&v| v > 8) {
            coverage[usize::from(i % actual.width() as usize >= WIDTHS[0] as usize)] += 1;
        }
    }
    assert!(coverage[1] > 500);
    assert_eq!(coverage[0] > 500, index.is_multiple_of(4));
    Ok(())
}

pub fn verify(gpu: &mut OffscreenRenderer, route: Game3dShading) -> Result<()> {
    let Track {
        mut world,
        sample,
        stops,
    } = Track::new()?;
    let config = Game3dSceneConfig::default().with_shading(route);
    let mut scene = Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config)?;
    let mut direct = Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config)?;
    let zones = stops
        .iter()
        .map(|(x, ids)| {
            let at = [*x, 0.0, 3.0];
            Zone::new(at, at, 0.0, ids).map(|zone| zone.with_view_mask(ViewMask::from_bits(1)))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let [shared, fixed] = sample.panels;
    for id in [shared, fixed, sample.hidden] {
        sample.queue(&mut scene, id)?;
    }
    let mut totals = Totals::default();
    let mut old = None;
    for (index, stop) in stops.iter().chain(stops[..16].iter().rev()).enumerate() {
        let id = stop.1[0];
        sample.queue(&mut scene, id)?;
        let current = views(&mut scene, &mut world, &sample, stop.0)?;
        let settle = index.is_multiple_of(4);
        let ticks = if index == 0 {
            6
        } else {
            1 + usize::from(settle)
        };
        for tick in 0..ticks {
            let (r, elapsed) = step(gpu, |frame| {
                let start = Instant::now();
                let result = scene.prepare_managed_snapshots_for_frame(
                    frame,
                    &sample.models,
                    &current,
                    &zones,
                    LIMITS,
                    POLICY,
                );
                (result, start.elapsed())
            });
            let r = r?;
            assert_eq!(r.released.as_slice(), old.take().as_slice());
            totals.record(&r, elapsed);
            if tick + 1 == ticks {
                assert_eq!(r.upload.visible_ready(), settle);
                assert_eq!(r.upload.total.ready(), settle);
                assert_eq!(r.upload.total.occupied_models, 3);
            }
        }
        assert!(scene.is_model_resident(&sample.models, shared));
        assert!(scene.is_model_resident(&sample.models, fixed));
        assert_eq!(scene.prepared_model_remaining(sample.hidden), Some(2));
        compare(gpu, &mut scene, &mut direct, &sample, &current, index)?;
        old = Some(ReclaimedModel3d {
            model: id,
            bytes: if settle { 436 } else { 220 },
            was_ready: settle,
        });
    }
    totals.finish(route);
    Ok(())
}
