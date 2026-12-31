//! Time command submission and hardware execution separately, with bounded in-flight frames.

use crate::{FULL, Result};
use std::time::{Duration, Instant};
use yuyib_render::{
    FrameTimePercentiles, GPU_TIMING_SLOTS, GpuTimingStatus, OffscreenRenderer, wgpu,
};

pub(super) const WARMUP: usize = 24;
pub(super) const SAMPLES: usize = 120;

pub(super) fn prepare(gpu: &mut OffscreenRenderer) -> Result<()> {
    // Drop completed setup and image-check timestamps before the first series.
    gpu.with_raw_gpu(|device, _| {
        device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(5)),
        })
    })?;
    while gpu.poll_gpu_timing()?.is_some() {}
    Ok(())
}

pub(super) fn series(
    gpu: &mut OffscreenRenderer,
    draw: impl Fn(&mut OffscreenRenderer) -> Result<u64>,
) -> Result<()> {
    gpu.reset_gpu_timings();
    let timed = matches!(
        gpu.gpu_timing_stats().status,
        GpuTimingStatus::Active { .. }
    );
    let mut cpu = Vec::with_capacity(SAMPLES);
    let mut hardware = Vec::with_capacity(SAMPLES);
    // Keep at most the available hardware slots in flight. Waiting and mapping
    // are outside both measurement intervals.
    for (count, measure) in [(WARMUP, false), (SAMPLES, true)] {
        for first in (0..count).step_by(GPU_TIMING_SLOTS) {
            let mut ids = [0; GPU_TIMING_SLOTS];
            let batch = &mut ids[..(count - first).min(GPU_TIMING_SLOTS)];
            for id in &mut *batch {
                let start = Instant::now();
                *id = draw(gpu)?;
                if measure {
                    cpu.push(start.elapsed());
                }
            }
            if !timed {
                continue;
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            for &serial in batch.iter() {
                let sample = loop {
                    if let Some(sample) = gpu.poll_gpu_timing()? {
                        break sample;
                    }
                    if Instant::now() >= deadline {
                        return Err("Истекло время ожидания GPU".into());
                    }
                    std::thread::yield_now();
                };
                if sample.frame_serial != serial
                    || sample.size != FULL
                    || sample.gpu_duration.is_zero()
                {
                    return Err(format!("Неверная выборка GPU {sample:?}").into());
                }
                if measure {
                    hardware.push(sample.gpu_duration);
                }
            }
        }
    }
    let stats = gpu.gpu_timing_stats();
    if stats.invalid_frames != 0 || stats.skipped_frames != 0 || stats.pending_frames != 0 {
        return Err(format!("Неполная серия {stats:?}").into());
    }
    for (label, samples) in [
        ("CPU render_frame", &mut cpu),
        ("GPU timestamps", &mut hardware),
    ] {
        if let Some(p) = FrameTimePercentiles::from_samples(samples) {
            println!(
                "  {label}  p50 {:.4} ms  p95 {:.4} ms  p99 {:.4} ms",
                p.p50.as_secs_f64() * 1000.0,
                p.p95.as_secs_f64() * 1000.0,
                p.p99.as_secs_f64() * 1000.0
            );
        } else {
            println!("  {label}  недоступно {:?}", stats.status);
        }
    }
    Ok(())
}
