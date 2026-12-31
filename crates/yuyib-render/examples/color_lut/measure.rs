use std::time::{Duration, Instant};
use yuyib_render::{FrameTimePercentiles, GpuTimingStatus, OffscreenRenderer, wgpu};

use super::{FULL, Result, draw};

pub(super) fn series(gpu: &mut OffscreenRenderer, pipeline: &wgpu::RenderPipeline) -> Result<()> {
    const WARMUP: usize = 24;
    const SAMPLES: usize = 120;

    gpu.reset_gpu_timings();
    let timed = matches!(
        gpu.gpu_timing_stats().status,
        GpuTimingStatus::Active { .. }
    );
    let mut cpu = Vec::with_capacity(SAMPLES);
    let mut hardware = Vec::with_capacity(SAMPLES);
    for i in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        let serial = draw(gpu, pipeline);
        if i >= WARMUP {
            cpu.push(start.elapsed());
        }
        if timed {
            // Retire one submission outside both intervals. No image copy here.
            let deadline = Instant::now() + Duration::from_secs(5);
            let sample = loop {
                if let Some(sample) = gpu.poll_gpu_timing()? {
                    break sample;
                }
                if Instant::now() >= deadline {
                    return Err("Истекло время ожидания меток GPU".into());
                }
                std::thread::yield_now();
            };
            if sample.frame_serial != serial || sample.size != FULL || sample.gpu_duration.is_zero()
            {
                return Err(format!("Некорректная выборка GPU {sample:?}").into());
            }
            if i >= WARMUP {
                hardware.push(sample.gpu_duration);
            }
        }
    }
    let stats = gpu.gpu_timing_stats();
    if stats.invalid_frames != 0 || stats.skipped_frames != 0 || stats.pending_frames != 0 {
        return Err(format!("Неполная серия {stats:?}").into());
    }
    println!("  1920 × 1080  прогрев {WARMUP}  кадров {SAMPLES}");
    for (name, samples) in [
        ("CPU render_frame", &mut cpu),
        ("GPU timestamps", &mut hardware),
    ] {
        if let Some(p) = FrameTimePercentiles::from_samples(samples) {
            println!(
                "  {name}  p50 {:.4} ms  p95 {:.4} ms  p99 {:.4} ms",
                p.p50.as_secs_f64() * 1000.0,
                p.p95.as_secs_f64() * 1000.0,
                p.p99.as_secs_f64() * 1000.0,
            );
        } else {
            println!("  {name}  недоступно {:?}", stats.status);
        }
    }
    Ok(())
}
