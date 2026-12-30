//! Offscreen HDR bloom. Compare bright-pass behaviour, independent views and GPU costs.

#[path = "hdr_bloom/measure.rs"]
mod measure;
#[path = "hdr_bloom/scene.rs"]
mod scene;
#[cfg(test)]
#[path = "hdr_bloom/tests.rs"]
mod tests;

use scene::{Patch, pipeline};
use yuyib_render::{
    BloomConfig, BloomThresholdMode, CapturedFrameRgba8, ClearColor, ColorPostProcess,
    GpuTimingMode, OffscreenBackend, OffscreenRenderer, RenderViewport, ToneMapping, wgpu,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const FULL: [u32; 2] = [1920, 1080];
const ADAPTIVE: BloomThresholdMode = BloomThresholdMode::Adaptive {
    multiplier: 3.0,
    maximum: 4.0,
};
const LIGHT: Patch = Patch::center(4, 8 * 256);
const SPLIT: [Patch; 2] = [
    Patch {
        edge: true,
        ..LIGHT
    },
    Patch::center(128, 352),
];

fn policies() -> Result<[ColorPostProcess; 3]> {
    let base = ColorPostProcess::new(0.0, ToneMapping::LinearClamp)?.with_alpha_preservation(true);
    let fixed = BloomConfig::new(1.0, 0.0, 0.15)?.with_threshold_mode(BloomThresholdMode::Fixed)?;
    Ok([
        base,
        base.with_bloom(fixed),
        base.with_bloom(fixed.with_threshold_mode(ADAPTIVE)?),
    ])
}

fn renderer(
    backend: OffscreenBackend,
    [w, h]: [u32; 2],
    mode: GpuTimingMode,
) -> Result<OffscreenRenderer> {
    let mut gpu = pollster::block_on(OffscreenRenderer::new_async_with_backend(
        w, h, mode, backend,
    ))?;
    gpu.set_color_post_process(Some(policies()?[0]));
    Ok(gpu)
}

fn record(gpu: &mut OffscreenRenderer, pipeline: &wgpu::RenderPipeline, patch: Patch) -> u64 {
    let mut serial = 0;
    gpu.render_frame(ClearColor::default(), |frame| {
        serial = frame.frame_serial();
        patch.draw(frame, pipeline);
    });
    serial
}

fn pair(
    gpu: &mut OffscreenRenderer,
    pipeline: &wgpu::RenderPipeline,
    patches: [Patch; 2],
    isolated: bool,
    reverse: bool,
) -> Result<u64> {
    let [width, height] = gpu.size();
    let split = width / 2;
    let views = [
        RenderViewport::new(0, 0, split, height)?,
        RenderViewport::new(split, 0, width - split, height)?,
    ];
    let mut result = Err("Кадр пропущен".into());
    gpu.render_frame(ClearColor::default(), |frame| {
        result = (|| {
            for index in if reverse { [1, 0] } else { [0, 1] } {
                frame.with_viewport(views[index], |view| -> Result<()> {
                    patches[index].draw(view, pipeline);
                    if isolated {
                        view.add_bloom_view()?;
                    }
                    Ok(())
                })??;
            }
            Ok(frame.frame_serial())
        })();
    });
    result
}

fn capture(
    gpu: &mut OffscreenRenderer,
    pipeline: &wgpu::RenderPipeline,
    config: ColorPostProcess,
    patch: Patch,
) -> Result<CapturedFrameRgba8> {
    gpu.set_color_post_process(Some(config));
    record(gpu, pipeline, patch);
    let image = gpu.capture_rgba8()?;
    if [image.width(), image.height()] != gpu.size() {
        return Err("Неверный размер снимка".into());
    }
    Ok(image)
}

fn max_delta(
    reference: &CapturedFrameRgba8,
    actual: &CapturedFrameRgba8,
    [x, y, width, height]: [u32; 4],
) -> u8 {
    assert_eq!(reference.width(), actual.width());
    assert_eq!(reference.height(), actual.height());
    assert!(
        width > 0 && height > 0 && x + width <= actual.width() && y + height <= actual.height()
    );
    let mut worst = 0;
    for row in y..y + height {
        let offset = ((row * actual.width() + x) * 4) as usize;
        let end = offset + width as usize * 4;
        let expected = &reference.pixels()[offset..end];
        for (&lhs, &rhs) in expected.iter().zip(&actual.pixels()[offset..end]) {
            worst = worst.max(lhs.abs_diff(rhs));
        }
    }
    worst
}

fn check_signals(gpu: &mut OffscreenRenderer, pipeline: &wgpu::RenderPipeline) -> Result<()> {
    let [off, fixed, adaptive] = policies()?;
    let [w, h] = gpu.size();
    let [x, y, _, height] = LIGHT.rect(w, h);
    let neighbours = [x - 6, y, 6, height];
    let mut values = [(0, 0); 4];
    for (index, patch) in [
        Patch::center(4, 128),
        LIGHT,
        Patch::center(4, 352),
        Patch::center(128, 352),
    ]
    .into_iter()
    .enumerate()
    {
        let original = capture(gpu, pipeline, off, patch)?;
        let constant = capture(gpu, pipeline, fixed, patch)?;
        let metered = capture(gpu, pipeline, adaptive, patch)?;
        let delta = |image| max_delta(&original, image, neighbours);
        values[index] = (delta(&constant), delta(&metered));
        if index == 0 && (constant != original || metered != original) {
            return Err("Слабый сигнал изменил кадр".into());
        }
        if metered != capture(gpu, pipeline, adaptive, patch)?
            || original != capture(gpu, pipeline, off, patch)?
        {
            return Err("Повтор кадра или отключение эффекта изменило результат".into());
        }
    }
    println!("{w} × {h}  максимум ΔRGBA8 рядом с источником  фиксированный и адаптивный");
    for (name, &(a, b)) in ["Слабый", "Яркий", "Тёмный фон", "Светлый фон"]
        .iter()
        .zip(&values)
    {
        println!("  {name}  {a}  {b}");
    }
    if values[1].0 < 16
        || values[1].1 < 16
        || values[2].1 < 2
        || values[3].0 < 2
        || values[3].1 != 0
    {
        return Err("Неверное рассеивание или порог не реагирует на яркость".into());
    }
    Ok(())
}

fn check_seam(gpu: &mut OffscreenRenderer, pipeline: &wgpu::RenderPipeline) -> Result<()> {
    let [w, h] = gpu.size();
    let right = [w / 2, 0, w - w / 2, h];
    let dim = [Patch::center(4, 4), SPLIT[1]];
    gpu.set_color_post_process(Some(policies()?[2]));
    let mut snapshot = |patches, isolated, reverse| -> Result<_> {
        pair(gpu, pipeline, patches, isolated, reverse)?;
        Ok(gpu.capture_rgba8()?)
    };
    let normal = snapshot(SPLIT, true, false)?;
    let isolated = max_delta(&normal, &snapshot(dim, true, false)?, right);
    let shared = max_delta(
        &snapshot(SPLIT, false, false)?,
        &snapshot(dim, false, false)?,
        right,
    );
    println!("  Влияние левого вида на правый  общий {shared}  раздельный {isolated}");
    if shared == 0 || isolated != 0 || normal != snapshot(SPLIT, true, true)? {
        return Err("Ошибка изоляции областей bloom".into());
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let backend = match (args.next(), args.next()) {
        (None, None) => OffscreenBackend::Automatic,
        (Some(arg), None) if arg == "--vulkan" => OffscreenBackend::Vulkan,
        (Some(arg), None) if arg == "--dx12" => OffscreenBackend::Dx12,
        _ => return Err("Укажите --dx12 или --vulkan".into()),
    };
    let mut gpu = renderer(backend, FULL, GpuTimingMode::Frame)?;
    let adapter = gpu.with_raw_gpu(|device, _| device.adapter_info());
    println!(
        "{}  {:?}  {}",
        adapter.name, adapter.backend, adapter.driver_info
    );
    let pipeline = pipeline(&gpu);
    for [w, h] in [FULL, [1001, 641]] {
        gpu.resize(w, h)?;
        check_signals(&mut gpu, &pipeline)?;
        check_seam(&mut gpu, &pipeline)?;
    }
    gpu.resize(FULL[0], FULL[1])?;
    measure::compare(&mut gpu, &pipeline)
}
