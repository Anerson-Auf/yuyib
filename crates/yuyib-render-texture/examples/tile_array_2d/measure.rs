//! Публикация 256 тайлов на одном устройстве. В очереди одна партия.

use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use yuyib_render_texture::{PreparedTextureUpload, TextureSampler};

use super::{
    CLEAR, OffscreenRenderer, PreparedTextureArrayUpload, Result, Texture, TextureArrayLimits,
    TextureSamplingPreset, TextureSize, TextureUploader, wgpu,
};

const WARMUP: usize = 4;
const SAMPLES: usize = 31;
const SIDE: u32 = 64;

fn report(label: &str, times: &mut [Duration]) {
    times.sort_unstable();
    let median = times[times.len() / 2].as_secs_f64() * 1e6;
    let p95 = times[(95 * times.len()).div_ceil(100) - 1].as_secs_f64() * 1e6;
    println!("{label} median_us={median:.2} p95_us={p95:.2}");
}

fn publish<T>(
    host: &OffscreenRenderer,
    label: &str,
    mut upload: impl FnMut() -> Result<T>,
) -> Result<()> {
    let mut record = Vec::with_capacity(SAMPLES);
    let mut submit = Vec::with_capacity(SAMPLES);
    let mut wait = Vec::with_capacity(SAMPLES);
    for i in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        let textures = upload()?;
        let recorded = Instant::now();
        let index = host.with_raw_gpu(|_, queue| queue.submit([]));
        let submitted = Instant::now();
        host.with_raw_gpu(|device, _| {
            device.poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: Some(Duration::from_secs(10)),
            })
        })?;
        let done = Instant::now();
        if i >= WARMUP {
            record.push(recorded - start);
            submit.push(submitted - recorded);
            wait.push(done - submitted);
        }
        drop(textures);
    }
    report(&format!("{label}/upload"), &mut record);
    report(&format!("{label}/submit"), &mut submit);
    report(&format!("{label}/wait"), &mut wait);
    Ok(())
}

pub fn run(host: &mut OffscreenRenderer) -> Result<()> {
    let mut pair = None;
    host.render_frame(CLEAR, |frame| {
        pair = Some((
            TextureUploader::for_frame(frame, 2),
            TextureUploader::for_frame(frame, 0),
        ));
    });
    let (mut cached, mut uncached) = pair.ok_or("initialization frame was skipped")?;
    let tile = Texture::new(TextureSize::new(SIDE, SIDE)?);
    let images: Vec<Vec<u8>> = (0..=u8::MAX)
        .map(|k| {
            (0..SIDE * SIDE)
                .flat_map(|i| {
                    [
                        i.to_le_bytes()[0],
                        k,
                        u8::try_from(i / SIDE * 3).unwrap(),
                        255,
                    ]
                })
                .collect()
        })
        .collect();
    let layers: Vec<_> = images
        .iter()
        .map(|pixels| (&tile, pixels.as_slice()))
        .collect();
    println!(
        "{}x{SIDE}x{SIDE} sRGB warmup={WARMUP} samples={SAMPLES}",
        layers.len()
    );
    let trilinear = TextureSampler::default().with_anisotropy_clamp(1);
    for (name, policy) in [
        ("pixel", TextureSamplingPreset::PixelArt.sampler()),
        ("trilinear", trilinear),
    ] {
        let prepare =
            || PreparedTextureArrayUpload::rgba8(&layers, policy, TextureArrayLimits::default());
        let mut times = Vec::with_capacity(SAMPLES);
        for i in 0..WARMUP + SAMPLES {
            let start = Instant::now();
            let batch = black_box(prepare()?);
            let elapsed = start.elapsed();
            if i >= WARMUP {
                times.push(elapsed);
            }
            drop(batch);
        }
        let prepared = prepare()?;
        println!(
            "{name} writes={} bytes={} aligned={}",
            prepared.mip_level_count(),
            prepared.resident_bytes(),
            prepared.aligned_bytes()
        );
        report(&format!("{name}/prepare"), &mut times);
        publish(host, name, || Ok(cached.upload_array(&prepared)?))?;
    }
    let singles = images
        .iter()
        .map(|pixels| PreparedTextureUpload::rgba8(&tile, pixels, trilinear))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    println!(
        "single writes={}",
        singles.len() * singles[0].mip_level_count() as usize
    );
    for (label, uploader) in [
        ("single-cached", &mut cached),
        ("single-uncached", &mut uncached),
    ] {
        publish(host, label, || {
            singles
                .iter()
                .map(|p| Ok(uploader.upload(p)?))
                .collect::<Result<Vec<_>>>()
        })?;
    }
    if cached.cached_sampler_count() != 2 || uncached.cached_sampler_count() != 0 {
        return Err("sampler cache capacity changed".into());
    }
    Ok(())
}
