use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use yuyib::{
    render::{
        CapturedFrameRgba8, ClearColor, GPU_TIMING_SLOTS, GpuTimingMode, GpuTimingStatus,
        OffscreenRenderer, RenderDeviceId,
    },
    render_3d::{Game3dSceneStats, Game3dShading, SceneDrawStats},
};

use super::{
    FULL, ODD, Result,
    scenes::{MODEL_LIMIT, Scene, Shot},
};

pub(super) const WARMUP: usize = 24;
const FRAMES: usize = 120;
const READBACKS: usize = 20;
const TIMEOUT: Duration = Duration::from_secs(30);

fn check_work(shot: Shot, size: [u32; 2], stats: &Game3dSceneStats, cold: bool) -> Result<()> {
    let (visible, triangles, models) = match shot {
        Shot::Courtyard | Shot::NoShadow => (26, 6444, 5),
        Shot::Gallery | Shot::NoReflection if size == ODD => (29, 13560, 9),
        Shot::Gallery | Shot::NoReflection => (30, 13572, 9),
        Shot::Lightbox | Shot::NoEmission => (19, 6350, 6),
        Shot::NoPane => (18, 6348, 5),
    };
    let sky = u64::from(matches!(shot, Shot::Courtyard | Shot::NoShadow));
    let draw = stats.draw;
    let uploads = if cold { models } else { 0 };
    if stats.shading != Game3dShading::Pbr || stats.visible_models > MODEL_LIMIT {
        return Err(
            format!("Ожидался PBR с лимитом {MODEL_LIMIT} моделей, получено {stats:?}").into(),
        );
    }
    let bindings = u64::from(cold && shot != Shot::NoPane);
    for (field, actual, expected) in [
        ("visible_models", stats.visible_models as u64, visible),
        ("model_instances", draw.model_instances, visible),
        ("primitive_draws", draw.primitive_draws, visible),
        ("triangles", draw.triangles, triangles),
        ("promoted_blend_draws", draw.promoted_blend_draws, 0),
        ("cache_misses", draw.cache_misses, uploads),
        (
            "material_bind_group_creations",
            draw.material_bind_group_creations,
            bindings,
        ),
        (
            "transient_uniform_buffer_allocations",
            draw.transient_uniform_buffer_allocations,
            0,
        ),
    ] {
        if actual != expected {
            return Err(format!(
                "{shot:?} {size:?} cold={cold}, {field}={actual}, ожидалось {expected}"
            )
            .into());
        }
    }
    let limit = visible + sky;
    for (field, value) in [
        ("draw_calls", draw.draw_calls),
        ("render_passes", draw.render_passes),
    ] {
        if !(1..=limit).contains(&value) {
            return Err(
                format!("{shot:?} {size:?}, {field}={value}, ожидалось 1..={limit}").into(),
            );
        }
    }
    Ok(())
}

pub(super) struct Recorder {
    status: GpuTimingStatus,
    last: Option<(RenderDeviceId, u64)>,
}

struct Batch {
    cpu: Vec<Duration>,
    gpu: Vec<Duration>,
    draw: SceneDrawStats,
}

impl Recorder {
    pub(super) fn new(status: GpuTimingStatus, required: bool) -> Result<Self> {
        match status {
            GpuTimingStatus::Active {
                mode: GpuTimingMode::Frame,
                period_ns,
            } if period_ns.is_finite() && period_ns > 0.0 => {}
            GpuTimingStatus::Unavailable(_) if !required => {}
            _ => {
                return Err(
                    format!("Нужны исправные аппаратные метки кадра, получено {status:?}").into(),
                );
            }
        }
        Ok(Self { status, last: None })
    }

    fn batch(
        &mut self,
        gpu: &mut OffscreenRenderer,
        scene: &mut Scene,
        shot: Shot,
        count: usize,
        cold: bool,
    ) -> Result<Batch> {
        let start = gpu.gpu_timing_stats();
        if start.status != self.status || start.pending_frames != 0 {
            return Err(format!("Некорректное начало серии GPU {start:?}").into());
        }
        let timed = matches!(self.status, GpuTimingStatus::Active { .. });
        let mut batch = Batch {
            cpu: Vec::with_capacity(count),
            gpu: Vec::with_capacity(count),
            draw: SceneDrawStats::default(),
        };
        let size = gpu.size();
        let mut pending = VecDeque::with_capacity(GPU_TIMING_SLOTS);
        let deadline = Instant::now() + TIMEOUT;
        while batch.cpu.len() < count || !pending.is_empty() {
            if Instant::now() >= deadline {
                return Err(format!(
                    "Истекло время ожидания {shot:?}, {:?}",
                    gpu.gpu_timing_stats()
                )
                .into());
            }
            if batch.cpu.len() < count && pending.len() < GPU_TIMING_SLOTS {
                let mut output = None;
                let begin = Instant::now();
                gpu.render_frame(ClearColor::default(), |frame| {
                    output = Some(((frame.device_id(), frame.frame_serial()), scene.draw(frame)));
                });
                let elapsed = begin.elapsed();
                let (key, result) = output.ok_or("Кадр пропущен")?;
                if self
                    .last
                    .is_some_and(|(device, serial)| key != (device, serial + 1))
                {
                    return Err(format!(
                        "Нарушена последовательность кадров {:?} -> {key:?}",
                        self.last
                    )
                    .into());
                }
                self.last = Some(key);
                let stats = result?;
                check_work(shot, size, &stats, cold && batch.cpu.is_empty())?;
                batch.draw = stats.draw;
                batch.cpu.push(elapsed);
                if timed {
                    pending.push_back(key);
                }
            }
            if !pending.is_empty() {
                if let Some(sample) = gpu.poll_gpu_timing()? {
                    if pending.pop_front() != Some((sample.device_id, sample.frame_serial))
                        || sample.size != size
                        || sample.elapsed_ticks == 0
                        || sample.gpu_duration.is_zero()
                    {
                        return Err(format!("Неверная выборка GPU {sample:?}").into());
                    }
                    batch.gpu.push(sample.gpu_duration);
                } else if pending.len() == GPU_TIMING_SLOTS || batch.cpu.len() == count {
                    std::thread::yield_now();
                }
            }
        }
        let stats = gpu.gpu_timing_stats();
        if stats.pending_frames != 0
            || stats.invalid_frames != 0
            || stats.skipped_frames != 0
            || stats.status != start.status
            || (timed && batch.gpu.len() != count)
        {
            return Err(format!("Неполная серия GPU {stats:?}").into());
        }
        Ok(batch)
    }

    pub(super) fn measure(
        &mut self,
        gpu: &mut OffscreenRenderer,
        scene: &mut Scene,
        shot: Shot,
    ) -> Result<CapturedFrameRgba8> {
        self.batch(gpu, scene, shot, WARMUP, true)?;
        let mut batch = self.batch(gpu, scene, shot, FRAMES, false)?;
        println!(
            "  моделей {}  треугольников {}  вызовов {}  проходов {}",
            batch.draw.model_instances,
            batch.draw.triangles,
            batch.draw.draw_calls,
            batch.draw.render_passes
        );
        report("GPU timestamps", &mut batch.gpu);
        report("CPU render_frame", &mut batch.cpu);

        // Drain even on devices without queries. Only the subsequent copies are timed.
        let reference = gpu.capture_rgba8()?;
        if [reference.width(), reference.height()] != FULL {
            return Err("Неожиданный размер кадра 1080p".into());
        }
        let mut times = Vec::with_capacity(READBACKS);
        for _ in 0..READBACKS {
            let begin = Instant::now();
            let image = gpu.capture_rgba8()?;
            times.push(begin.elapsed());
            if image.pixels() != reference.pixels() {
                return Err("Повторное чтение одного кадра вернуло другие данные".into());
            }
        }
        report("CPU capture_rgba8", &mut times);
        Ok(reference)
    }

    pub(super) fn capture(
        &mut self,
        gpu: &mut OffscreenRenderer,
        scene: &mut Scene,
        shot: Shot,
        size: [u32; 2],
        cold: bool,
    ) -> Result<CapturedFrameRgba8> {
        gpu.resize(size[0], size[1])?;
        self.batch(gpu, scene, shot, 1, cold)?;
        let image = gpu.capture_rgba8()?;
        if [image.width(), image.height()] != size {
            return Err(format!("Ожидался размер {size:?} после resize").into());
        }
        Ok(image)
    }
}

fn percentiles(data: &mut [Duration]) -> Option<(f64, f64)> {
    let n = data.len();
    if n == 0 {
        return None;
    }
    data.sort_unstable();
    let ms = |i: usize| data[i].as_secs_f64() * 1000.0;
    Some((
        f64::midpoint(ms((n - 1) / 2), ms(n / 2)),
        ms((n * 95).div_ceil(100) - 1),
    ))
}

fn report(label: &str, data: &mut [Duration]) {
    if let Some((median, p95)) = percentiles(data) {
        println!(
            "  {label:<18} n={:<3}  median {median:.4} ms  p95 {p95:.4} ms",
            data.len()
        );
    } else {
        println!("  {label:<18} n=0  аппаратные метки недоступны");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yuyib::render::GpuTimingUnavailable;

    #[test]
    fn unavailable_never_becomes_a_zero_millisecond_sample() {
        let missing = GpuTimingStatus::Unavailable(GpuTimingUnavailable::MissingTimestampQuery);
        assert!(Recorder::new(missing, false).is_ok());
        assert!(Recorder::new(missing, true).is_err());
        assert!(Recorder::new(GpuTimingStatus::Disabled, false).is_err());
        let invalid = GpuTimingStatus::Active {
            mode: GpuTimingMode::Frame,
            period_ns: f32::NAN,
        };
        assert!(Recorder::new(invalid, true).is_err());
        assert_eq!(percentiles(&mut []), None);
    }

    #[test]
    fn even_median_and_nearest_rank_p95_exclude_the_largest_six_of_120() {
        let mut frames: Vec<_> = (1..=120).rev().map(Duration::from_millis).collect();
        assert_eq!(percentiles(&mut frames), Some((60.5, 114.0)));
        assert_eq!(
            percentiles(&mut [Duration::from_micros(250)]),
            Some((0.25, 0.25))
        );
    }

    #[test]
    fn warm_frame_must_reuse_resources_and_preserve_blending() {
        let mut stats = Game3dSceneStats {
            shading: Game3dShading::Pbr,
            visible_models: 19,
            draw: SceneDrawStats {
                model_instances: 19,
                primitive_draws: 19,
                triangles: 6350,
                draw_calls: 19,
                render_passes: 19,
                ..Default::default()
            },
            ..Default::default()
        };
        let check = |s: &Game3dSceneStats| check_work(Shot::Lightbox, FULL, s, false);
        assert!(check(&stats).is_ok());
        for changes in [
            SceneDrawStats {
                cache_misses: 1,
                ..stats.draw
            },
            SceneDrawStats {
                material_bind_group_creations: 1,
                ..stats.draw
            },
            SceneDrawStats {
                transient_uniform_buffer_allocations: 1,
                ..stats.draw
            },
            SceneDrawStats {
                promoted_blend_draws: 1,
                ..stats.draw
            },
            SceneDrawStats {
                draw_calls: 20,
                ..stats.draw
            },
            SceneDrawStats {
                triangles: 0,
                ..stats.draw
            },
        ] {
            assert!(
                check(&Game3dSceneStats {
                    draw: changes,
                    ..stats
                })
                .is_err()
            );
        }
        stats.draw.cache_misses = 6;
        stats.draw.material_bind_group_creations = 1;
        assert!(check_work(Shot::Lightbox, FULL, &stats, true).is_ok());
    }
}
