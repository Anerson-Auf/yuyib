mod geometry;
mod golden;
mod measure;
#[cfg(test)]
mod resize;
mod scenes;
mod visual;

use std::{
    ffi::OsString,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use yuyib::{
    image::encode_png_rgba8,
    render::{
        CapturedFrameRgba8, GpuTimingMode, OffscreenBackend, OffscreenRenderer, wgpu::Backend,
    },
};

use scenes::Shot;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const FULL: [u32; 2] = [1920, 1080];
const SMALL: [u32; 2] = [960, 540];
const ODD: [u32; 2] = [1001, 641];

#[derive(Default)]
struct Options {
    backend: OffscreenBackend,
    output: Option<PathBuf>,
    require_timestamps: bool,
}

fn options(mut args: impl Iterator<Item = OsString>) -> Result<Options> {
    const USAGE: &str = "[--dx12 | --vulkan] [--require-timestamps] [--output-dir PATH]";
    let mut opts = Options::default();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--dx12" | "--vulkan") if opts.backend == OffscreenBackend::Automatic => {
                opts.backend = if arg == "--dx12" {
                    OffscreenBackend::Dx12
                } else {
                    OffscreenBackend::Vulkan
                };
            }
            Some("--output-dir") if opts.output.is_none() => {
                let path = args
                    .next()
                    .filter(|v| !v.is_empty() && !v.to_string_lossy().starts_with("--"))
                    .ok_or("Укажите новый каталог после --output-dir")?;
                opts.output = Some(path.into());
            }
            Some("--require-timestamps") if !opts.require_timestamps => {
                opts.require_timestamps = true;
            }
            _ => {
                let value = arg.to_string_lossy();
                return Err(format!(
                    "Недопустимый или повторный аргумент \"{}\". Формат {USAGE}",
                    value.escape_debug()
                )
                .into());
            }
        }
    }
    Ok(opts)
}

fn save(output: Option<&Path>, shot: Shot, frame: &CapturedFrameRgba8) -> Result<()> {
    if let Some(dir) = output {
        let path = dir.join(format!("{shot:?}-{}x{}.png", frame.width(), frame.height()));
        let png = encode_png_rgba8(frame.width(), frame.height(), frame.pixels())?;
        fs::File::create_new(path)?.write_all(&png)?;
    }
    Ok(())
}

pub(super) fn run() -> Result<()> {
    execute(&options(std::env::args_os().skip(1))?)
}

fn renderer(backend: OffscreenBackend) -> Result<OffscreenRenderer> {
    let gpu = tokio::runtime::Builder::new_current_thread()
        .build()?
        .block_on(OffscreenRenderer::new_async_with_backend(
            FULL[0],
            FULL[1],
            GpuTimingMode::Frame,
            backend,
        ))?;
    let adapter = gpu.with_raw_gpu(|device, _| device.adapter_info());
    if !matches!(
        (backend, adapter.backend),
        (OffscreenBackend::Automatic, Backend::Vulkan | Backend::Dx12)
            | (OffscreenBackend::Vulkan, Backend::Vulkan)
            | (OffscreenBackend::Dx12, Backend::Dx12)
    ) {
        return Err(format!("Запрошен {backend:?}, выбран {:?}", adapter.backend).into());
    }
    println!(
        "{}  {:?}  {:?}  {} × {}",
        adapter.name, adapter.backend, adapter.device_type, FULL[0], FULL[1]
    );
    println!(
        "Драйвер {} {}  {:?}",
        adapter.driver,
        adapter.driver_info,
        gpu.gpu_timing_stats().status
    );
    Ok(gpu)
}

fn execute(opts: &Options) -> Result<()> {
    let mut gpu = renderer(opts.backend)?;
    let mut recorder =
        measure::Recorder::new(gpu.gpu_timing_stats().status, opts.require_timestamps)?;
    if let Some(dir) = &opts.output {
        fs::create_dir(dir).map_err(|e| format!("Нужен новый каталог {}. {e}", dir.display()))?;
    }
    for shot in Shot::SCENES {
        println!("{shot:?}  прогрев {} кадров", measure::WARMUP);
        run_scene(&mut gpu, &mut recorder, shot, opts.output.as_deref())
            .map_err(|e| format!("{shot:?}. {e}"))?;
    }
    println!("Все три сцены прошли проверку.");
    Ok(())
}

fn run_scene(
    gpu: &mut OffscreenRenderer,
    recorder: &mut measure::Recorder,
    shot: Shot,
    output: Option<&Path>,
) -> Result<()> {
    let mut scene = shot.build()?;
    let reference = recorder.measure(gpu, &mut scene, shot)?;
    save(output, shot, &reference)?;
    visual::verify(shot, &reference)?;
    for size in [SMALL, ODD, FULL] {
        let image = recorder.capture(gpu, &mut scene, shot, size, false)?;
        if size == FULL {
            visual::restored(reference.pixels(), image.pixels())?;
        } else {
            save(output, shot, &image)?;
            visual::verify(shot, &image).map_err(|e| format!("{size:?}. {e}"))?;
        }
    }
    drop(scene);
    drop(reference);
    println!("  Возврат к 1920 × 1080 с точным совпадением RGBA8");
    for &variant in shot.controls() {
        let mut control = variant.build()?;
        let image = recorder.capture(gpu, &mut control, variant, FULL, true)?;
        save(output, variant, &image)?;
        visual::negative(variant, &image)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_and_output_are_unambiguous() {
        let parse = |s: &str| options(s.split_whitespace().map(OsString::from));
        let default = parse("").unwrap();
        assert!(default.output.is_none());
        assert_eq!(default.backend, OffscreenBackend::Automatic);
        let explicit = parse("--require-timestamps --output-dir снимки --vulkan").unwrap();
        assert_eq!(explicit.backend, OffscreenBackend::Vulkan);
        assert!(explicit.require_timestamps);
        assert_eq!(explicit.output, Some("снимки".into()));
        for invalid in [
            "--vulkan --dx12",
            "--dx12 --dx12",
            "--invalid",
            "--output-dir",
            "--output-dir --dx12",
            "--output-dir a --output-dir b",
            "--require-timestamps --require-timestamps",
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    #[ignore = "requires a Vulkan adapter with frame timestamps"]
    fn vulkan_reference() -> Result<()> {
        execute(&Options {
            backend: OffscreenBackend::Vulkan,
            output: None,
            require_timestamps: true,
        })
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires a DirectX 12 adapter with frame timestamps"]
    fn dx12_reference() -> Result<()> {
        execute(&Options {
            backend: OffscreenBackend::Dx12,
            output: None,
            require_timestamps: true,
        })
    }
}
