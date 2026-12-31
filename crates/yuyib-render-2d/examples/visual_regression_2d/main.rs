//! Проверка спрайтов, света, clip и повторного создания цели на реальном GPU.
//! `cargo run --release -p yuyib-render-2d --example visual_regression_2d`

#![forbid(unsafe_code)]

mod measure;
mod reference;
mod scene;

use std::{error::Error, fs::File, io::Write, path::Path};

use yuyib_image::encode_png_rgba8;
use yuyib_render::{
    FrameRenderTargetError, OffscreenRenderer, TextureReadbackFormat, read_texture_rgba8, wgpu,
};
use yuyib_render_2d::{SpriteTarget2d, SpriteTargetError2d};

use scene::{Control, Counts, FULL, HOME, LIMIT, PAN, SMALL, Scene, Shot, clear};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn init(host: &mut OffscreenRenderer) -> Result<(SpriteTarget2d, Scene)> {
    let adapter = host.with_raw_gpu(|device, _| device.adapter_info());
    println!(
        "{} {:?} {:?} vendor={:04x} device={:04x} driver={} {}",
        adapter.name,
        adapter.backend,
        adapter.device_type,
        adapter.vendor,
        adapter.device,
        adapter.driver,
        adapter.driver_info
    );
    if !matches!(
        adapter.device_type,
        wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
    ) {
        return Err("нужен физический дискретный или встроенный GPU".into());
    }
    let mut created = None;
    host.render_frame(clear(), |frame| {
        created = Some((
            SpriteTarget2d::new_for_frame(frame, FULL, LIMIT),
            Scene::new(frame),
        ));
    });
    let (target, scene) = created.ok_or("initialization frame was skipped")?;
    host.with_raw_gpu(|device, _| measure::wait(device))?;
    Ok((target?, scene?))
}

fn read(host: &OffscreenRenderer, target: &SpriteTarget2d) -> Result<Vec<u8>> {
    let [width, height] = target.size();
    if target.texture().format() != wgpu::TextureFormat::Rgba8Unorm {
        return Err("reference requires linear RGBA8".into());
    }
    Ok(host.with_raw_gpu(|device, queue| {
        read_texture_rgba8(
            device,
            queue,
            target.texture(),
            width,
            height,
            TextureReadbackFormat::Rgba8,
        )
    })?)
}

fn check_rejection(
    host: &OffscreenRenderer,
    target: &mut SpriteTarget2d,
    initial: &[u8],
) -> Result<()> {
    let view = target.view().clone();
    if target.resize(FULL)?
        || target.resize([0, 0])
            != Err(SpriteTargetError2d::Frame(FrameRenderTargetError::Empty {
                size: [0, 0],
            }))
        || target.resize([1921, 1080])
            != Err(SpriteTargetError2d::PixelLimit {
                required: 1921 * 1080,
                limit: LIMIT,
            })
        || target.view() != &view
        || read(host, target)? != initial
    {
        return Err("same-size or rejected resize changed the 1080p target".into());
    }
    Ok(())
}

fn controls(
    host: &mut OffscreenRenderer,
    target: &SpriteTarget2d,
    scene: &mut Scene,
) -> Result<()> {
    for case in [Control::NoShadows, Control::NoClip, Control::WrongOrder] {
        let (work, _) = measure::render(host, target, scene, HOME, case)?;
        let diff = reference::compare(HOME, &read(host, target)?)?;
        let detected = match case {
            Control::NoShadows => {
                work.lights.shadow_pairs == 0 && diff.bad >= 20_000 && diff.leaks == 0
            }
            Control::NoClip => diff.leaks >= 100_000 && diff.leaks == diff.bad,
            Control::WrongOrder => {
                check_visibility(HOME, work)?;
                diff.bad >= 20_000 && diff.leaks == 0
            }
            Control::Normal => false,
        };
        if !detected || diff.require_match("control").is_ok() {
            return Err(format!("negative control {case:?} missed, {diff:?}").into());
        }
        println!(
            "rejected {case:?} pixels={} border={}",
            diff.bad, diff.leaks
        );
    }
    Ok(())
}

fn check_visibility(shot: Shot, work: Counts) -> Result<()> {
    if work.world.sprites != shot.visible
        || work.world.draw_calls != 1
        || work.lights.visible_lights != shot.lights
        || work.lights.shadow_pairs != 4
        || work.lights.draw_calls != 1
        || work.overlay.sprites != 1
        || work.overlay.draw_calls != 1
    {
        return Err(format!(
            "{} expected {} sprites and {} lights, got {work:?}",
            shot.name, shot.visible, shot.lights
        )
        .into());
    }
    Ok(())
}

fn run(benchmark: bool) -> Result<Vec<u8>> {
    let mut host = Box::new(OffscreenRenderer::new(1, 1)?);
    let (mut target, mut scene) = init(&mut host)?;
    let mut initial = Vec::new();
    let restored = Shot {
        name: "restored",
        ..HOME
    };
    for (i, shot) in [HOME, PAN, SMALL, restored].into_iter().enumerate() {
        if target.resize(shot.size)? != (i >= 2) {
            return Err(format!("{} unexpected target recreation", shot.name).into());
        }
        let (work, _) = measure::render(&mut host, &target, &mut scene, shot, Control::Normal)?;
        check_visibility(shot, work)?;
        let pixels = read(&host, &target)?;
        let diff = reference::compare(shot, &pixels)?;
        diff.require_match(shot.name)?;
        println!(
            "{} {}x{} world={} lights={} tests={} pixels={} max_delta={} bad={} border={}",
            shot.name,
            shot.size[0],
            shot.size[1],
            work.world.sprites,
            work.lights.visible_lights,
            work.lights.pixel_tests,
            pixels.len() / 4,
            diff.max_delta,
            diff.bad,
            diff.leaks
        );
        if i == 3 && pixels != initial {
            return Err("restored frame differs from initial frame".into());
        }
        if benchmark {
            measure::benchmark(&mut host, &target, &mut scene, shot, work, &pixels)?;
        }
        if i == 0 {
            initial = pixels;
            check_rejection(&host, &mut target, &initial)?;
            controls(&mut host, &target, &mut scene)?;
        }
    }
    Ok(initial)
}

fn save_preview(path: &Path, mut pixels: Vec<u8>) -> Result<()> {
    // Только для просмотра. Сравнение всегда использует линейный RGBA8.
    let lut: [u8; 256] = std::array::from_fn(|i| {
        let c = i as f64 / 255.0;
        let s = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    });
    for pixel in pixels.as_chunks_mut::<4>().0 {
        for channel in &mut pixel[..3] {
            *channel = lut[usize::from(*channel)];
        }
    }
    let png = encode_png_rgba8(FULL[0], FULL[1], &pixels)?;
    File::create_new(path)?.write_all(&png)?;
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => {
            run(true)?;
        }
        [mode] if mode == "--check" => {
            run(false)?;
        }
        [mode, file]
            if mode == "--png"
                && Path::new(file)
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("png")) =>
        {
            save_preview(Path::new(file), run(true)?)?;
        }
        _ => return Err("visual_regression_2d [--check | --png new-file.png]".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a physical DX12 or Vulkan adapter"]
    fn real_1080p_camera_resize_and_negative_controls() -> Result<()> {
        run(false)?;
        Ok(())
    }
}
