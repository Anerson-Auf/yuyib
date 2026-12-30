//! Offscreen FXAA on a 3D camera beside unfiltered pixel sprites.

#[path = "fxaa_views/scene.rs"]
mod scene;
#[cfg(test)]
#[path = "fxaa_views/tests.rs"]
mod tests;
#[path = "support/frame_measure.rs"]
mod timing;
#[path = "fxaa_views/verify.rs"]
mod verify;

use scene::{BACKGROUND, Scene};
use yuyib_render::{
    CapturedFrameRgba8, ColorPostProcess, FxaaConfig, GpuTimingMode, OffscreenBackend,
    OffscreenRenderer, RenderViewport,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const FULL: [u32; 2] = [1920, 1080];
const BASE: ColorPostProcess = ColorPostProcess::filmic().with_alpha_preservation(true);
const FILTER: ColorPostProcess = BASE.with_fxaa(FxaaConfig::street_city());

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pattern {
    Normal,
    HideBeams,
    InvertSprites,
}

fn split([width, height]: [u32; 2]) -> Result<[RenderViewport; 2]> {
    let edge = width / 2;
    Ok([
        RenderViewport::new(0, 0, edge, height)?,
        RenderViewport::new(edge, 0, width - edge, height)?,
    ])
}

fn quarters([width, height]: [u32; 2]) -> Result<[RenderViewport; 4]> {
    let (x, y) = (width / 2, height / 2);
    Ok([
        RenderViewport::new(0, 0, x, y)?,
        RenderViewport::new(0, y, x, height - y)?,
        RenderViewport::new(x, 0, width - x, y)?,
        RenderViewport::new(x, y, width - x, height - y)?,
    ])
}

fn record(
    gpu: &mut OffscreenRenderer,
    scene: &Scene,
    regions: &[RenderViewport],
    pattern: Pattern,
) -> Result<u64> {
    let [left, right] = split(gpu.size())?;
    let mut result = Err("Кадр пропущен".into());
    gpu.render_frame(BACKGROUND, |frame| {
        result = (|| {
            if pattern != Pattern::HideBeams {
                frame.with_viewport(left, |view| scene.beams(view))?;
            }
            frame.with_viewport(right, |view| {
                scene.sprites(view, pattern == Pattern::InvertSprites);
            })?;
            for &area in regions {
                frame.add_fxaa_region(area)?;
            }
            Ok(frame.frame_serial())
        })();
    });
    result
}

fn capture(
    gpu: &mut OffscreenRenderer,
    scene: &Scene,
    post: ColorPostProcess,
    regions: &[RenderViewport],
    pattern: Pattern,
) -> Result<CapturedFrameRgba8> {
    gpu.set_color_post_process(Some(post));
    record(gpu, scene, regions, pattern)?;
    let image = gpu.capture_rgba8()?;
    if [image.width(), image.height()] != gpu.size() {
        return Err("Неверный размер снимка".into());
    }
    Ok(image)
}

fn measure(gpu: &mut OffscreenRenderer, scene: &Scene) -> Result<()> {
    gpu.resize(FULL[0], FULL[1])?;
    timing::prepare(gpu)?;
    let halves = split(FULL)?;
    let quarters = quarters(FULL)?;
    println!(
        "1920 × 1080  прогрев {}  замеров {}",
        timing::WARMUP,
        timing::SAMPLES
    );
    for (name, policy, regions) in [
        ("без FXAA", BASE, &[][..]),
        ("весь кадр", FILTER, &[][..]),
        ("только 3D", FILTER, &halves[..1]),
        ("2 области", FILTER, &halves[..]),
        ("4 области", FILTER, &quarters[..]),
    ] {
        println!("{name}");
        gpu.set_color_post_process(Some(policy));
        timing::series(gpu, |gpu| record(gpu, scene, regions, Pattern::Normal))?;
    }
    Ok(())
}

fn renderer(
    backend: OffscreenBackend,
    [width, height]: [u32; 2],
    timing: GpuTimingMode,
) -> Result<OffscreenRenderer> {
    let mut gpu = pollster::block_on(OffscreenRenderer::new_async_with_backend(
        width, height, timing, backend,
    ))?;
    gpu.set_color_post_process(Some(BASE));
    Ok(gpu)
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
    let scene = Scene::new(&gpu);
    for [width, height] in [FULL, [1001, 641]] {
        gpu.resize(width, height)?;
        verify::split_frame(&mut gpu, &scene)?;
    }
    measure(&mut gpu, &scene)
}
