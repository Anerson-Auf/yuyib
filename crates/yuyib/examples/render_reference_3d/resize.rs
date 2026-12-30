use std::time::Duration;

use yuyib::render::{ClearColor, wgpu};

use super::{
    FULL, ODD, OffscreenBackend, Result, SMALL, Shot, measure::Recorder, renderer, visual,
};

const CYCLES: usize = 12;
// Offsets can change allocation padding when the image returns to the same size.
const PADDING_BYTES: u64 = 64 * 1024;
const LABELS: [&str; 4] = [
    "yuyib offscreen color",
    "yuyib surface depth",
    "yuyib SSAO ao",
    "yuyib SSAO params",
];

#[derive(Debug)]
struct Live {
    count: usize,
    bytes: u64,
    reserved: u64,
}

fn sample(device: &wgpu::Device, expected: [usize; 4]) -> Result<Live> {
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(5)),
    })?;
    let report = device
        .generate_allocator_report()
        .ok_or("Нет отчёта аллокатора GPU")?;
    for (name, count) in LABELS.into_iter().zip(expected) {
        let actual = report.allocations.iter().filter(|a| a.name == name).count();
        if actual != count {
            return Err(format!(
                "Аллокатор показывает {actual} выделений {name}, ожидалось {count}"
            )
            .into());
        }
    }
    Ok(Live {
        count: report.allocations.len(),
        bytes: report.total_allocated_bytes,
        reserved: report.total_reserved_bytes,
    })
}

fn exercise(backend: OffscreenBackend) -> Result<()> {
    let mut gpu = renderer(backend)?;
    let device = gpu.with_raw_gpu(|device, _| device.clone());
    let mut recorder = Recorder::new(gpu.gpu_timing_stats().status, false)?;
    let mut scene = Shot::Gallery.build()?;
    let reference = recorder.capture(&mut gpu, &mut scene, Shot::Gallery, FULL, true)?;
    visual::verify(Shot::Gallery, &reference)?;
    let baseline = sample(&device, [1; 4])?;
    let mut peak = baseline.bytes;
    for cycle in 1..=CYCLES {
        for size in [SMALL, ODD, FULL] {
            let frame = recorder.capture(&mut gpu, &mut scene, Shot::Gallery, size, false)?;
            let live =
                sample(&device, [1; 4]).map_err(|e| format!("Цикл {cycle}, {size:?}. {e}"))?;
            if size == FULL {
                visual::restored(reference.pixels(), frame.pixels())?;
                peak = peak.max(live.bytes);
                if live.count > baseline.count || live.bytes > baseline.bytes + PADDING_BYTES {
                    return Err(format!(
                        "Рост после цикла {cycle}. Было {baseline:?}, стало {live:?}"
                    )
                    .into());
                }
            }
        }
    }
    println!(
        "Циклов {CYCLES}, 1080p  живых выделений {}, занято {} байт, пик {peak}, резерв {}",
        baseline.count, baseline.bytes, baseline.reserved
    );
    drop(scene);
    sample(&device, [1, 1, 0, 0])?;

    // Keep an old attachment alive across a real resize. The report must see it.
    let mut held = None;
    gpu.render_frame(ClearColor::default(), |frame| {
        held = Some(frame.camera_depth_view().clone());
    });
    gpu.resize(SMALL[0], SMALL[1])?;
    let retained = sample(&device, [1, 2, 0, 0])?;
    drop(held);
    let released = sample(&device, [1, 1, 0, 0])?;
    if released.bytes >= retained.bytes {
        return Err("Освобождение старой глубины не отразилось в отчёте".into());
    }
    drop(gpu);
    let end = sample(&device, [0; 4])?;
    println!(
        "Освобождено {} байт глубины. После удаления рендерера целей 0, выделений устройства {}, занято {} байт, резерв {}",
        retained.bytes - released.bytes,
        end.count,
        end.bytes,
        end.reserved
    );
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan adapter with allocator reports"]
fn vulkan_resize() -> Result<()> {
    exercise(OffscreenBackend::Vulkan)
}

#[cfg(target_os = "windows")]
#[test]
#[ignore = "requires a DX12 adapter with allocator reports"]
fn dx12_resize() -> Result<()> {
    exercise(OffscreenBackend::Dx12)
}
