mod geometry;
mod golden;
mod measure;
mod options;
mod report;
#[cfg(test)]
mod resize;
mod scenes;
mod visual;

use std::{fs, io::Write, path::Path, process::ExitCode};

use yuyib::{
    image::encode_png_rgba8,
    render::{
        CapturedFrameRgba8, GpuTimingMode, OffscreenBackend, OffscreenRenderer, wgpu::Backend,
    },
};

use options::Options;
use report::{Report, Sample};
use scenes::Shot;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const FULL: [u32; 2] = [1920, 1080];
const SMALL: [u32; 2] = [960, 540];
const ODD: [u32; 2] = [1001, 641];

fn save(output: Option<&Path>, shot: Shot, frame: &CapturedFrameRgba8) -> Result<()> {
    if let Some(dir) = output {
        let path = dir.join(format!("{shot:?}-{}x{}.png", frame.width(), frame.height()));
        let png = encode_png_rgba8(frame.width(), frame.height(), frame.pixels())?;
        fs::File::create_new(path)?.write_all(&png)?;
    }
    Ok(())
}

pub(super) fn run() -> ExitCode {
    let opts = match options::parse(std::env::args_os().skip(1)) {
        Ok(opts) => opts,
        Err(e) => {
            return report::invalid_arguments(
                &e.to_string(),
                std::env::args_os().skip(1).any(|s| s == "--json"),
            );
        }
    };
    let mut report = Report::default();
    let result = execute(&opts, &mut report);
    report.finish(&opts, result)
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
    Ok(gpu)
}

fn execute(opts: &Options, report: &mut Report) -> Result<()> {
    let mut gpu = renderer(opts.backend)?;
    let status = gpu.gpu_timing_stats().status;
    report.start(
        &gpu.with_raw_gpu(|device, _| device.adapter_info()),
        status,
        opts,
    );
    let mut recorder = measure::Recorder::new(status, opts.needs_gpu())?;
    if let Some(dir) = &opts.output {
        fs::create_dir(dir).map_err(|e| format!("Нужен новый каталог {}. {e}", dir.display()))?;
    }
    for shot in Shot::SCENES {
        let mut baseline: Option<Vec<u8>> = None;
        for run in 1..=opts.runs() {
            if !opts.json {
                if opts.runs() > 1 {
                    println!("Прогон {run} из {}", opts.runs());
                }
                println!("{shot:?}  прогрев {} кадров", measure::WARMUP);
            }
            let output = opts.output.as_deref().filter(|_| run == 1);
            let (sample, reference) = run_scene(&mut gpu, &mut recorder, shot, run, output)
                .map_err(|e| {
                    report.timestamps = Some(gpu.gpu_timing_stats().status);
                    format!("{shot:?}, прогон {run}. {e}")
                })?;
            if let Some(first) = &baseline {
                visual::restored(first, reference.pixels())
                    .map_err(|e| format!("{shot:?}, прогон {run} отличается от первого. {e}"))?;
            } else if opts.runs() > 1 {
                baseline = Some(reference.into_pixels());
            }
            report.record(opts, &sample)?;
        }
    }
    Ok(())
}

fn run_scene(
    gpu: &mut OffscreenRenderer,
    recorder: &mut measure::Recorder,
    shot: Shot,
    run: u8,
    output: Option<&Path>,
) -> Result<(Sample, CapturedFrameRgba8)> {
    let mut scene = shot.build()?;
    let (reference, measured) = recorder.measure(gpu, &mut scene, shot)?;
    save(output, shot, &reference)?;
    let mut grids = vec![visual::verify(shot, &reference)?];
    for size in [SMALL, ODD, FULL] {
        let image = recorder.capture(gpu, &mut scene, shot, size, false)?;
        if size == FULL {
            visual::restored(reference.pixels(), image.pixels())
                .map_err(|e| format!("После resize. {e}"))?;
        } else {
            save(output, shot, &image)?;
            grids.push(visual::verify(shot, &image).map_err(|e| format!("{size:?}. {e}"))?);
        }
    }
    drop(scene);
    let mut controls = Vec::new();
    for &variant in shot.controls() {
        let mut control = variant.build()?;
        let image = recorder.capture(gpu, &mut control, variant, FULL, true)?;
        save(output, variant, &image)?;
        controls.push(visual::negative(variant, &image)?);
    }
    Ok((
        Sample {
            scene: shot,
            run,
            measured,
            grids,
            controls,
        },
        reference,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_backend(flag: &str) -> Result<()> {
        let opts = options::parse(
            [flag, "--require-timestamps", "--json", "--runs", "2"]
                .into_iter()
                .map(Into::into),
        )?;
        let mut report = Report::default();
        execute(&opts, &mut report)?;
        let doc = report.document(&opts, None);
        assert_eq!(doc["status"], "ok");
        assert_eq!(doc["timestamps"]["status"], "active");
        let results = doc["results"].as_array().unwrap();
        let runs = usize::from(opts.runs());
        assert_eq!(results.len(), Shot::SCENES.len() * runs);
        for (i, row) in results.iter().enumerate() {
            let shot = Shot::SCENES[i / runs];
            assert_eq!(row["scene"], format!("{shot:?}"));
            assert_eq!(row["run"], i % runs + 1);
            assert_eq!(row["resize_exact"], true);
            assert_eq!(
                row["negative_controls"].as_array().unwrap().len(),
                shot.controls().len()
            );
            for (index, size) in [FULL, SMALL, ODD].iter().enumerate() {
                assert_eq!(row["grids"][index]["size"], serde_json::json!(size));
            }
            assert_eq!(
                row["last_frame"].as_u64().unwrap() - row["first_frame"].as_u64().unwrap() + 1,
                measure::FRAMES as u64
            );
            for (name, count) in [
                ("cpu_render", measure::FRAMES),
                ("gpu", measure::FRAMES),
                ("cpu_readback", measure::READBACKS),
            ] {
                let interval = &row[name];
                assert_eq!(interval["n"], count);
                let [p50, p95, p99] =
                    ["p50_ns", "p95_ns", "p99_ns"].map(|key| interval[key].as_u64().unwrap());
                assert!(p50 > 0 && p50 <= p95 && p95 <= p99);
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a Vulkan adapter with frame timestamps"]
    fn vulkan_reference() -> Result<()> {
        check_backend("--vulkan")
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires a DirectX 12 adapter with frame timestamps"]
    fn dx12_reference() -> Result<()> {
        check_backend("--dx12")
    }
}
