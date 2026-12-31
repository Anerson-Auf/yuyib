//! Native offscreen SSAO comparison. See `ssao_bilateral/README.md`.

use std::{
    error::Error,
    fs::{self, File},
    io::BufWriter,
    path::Path,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
    thread,
    time::{Duration, Instant},
};

use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_3d::{Model3d, Transform3d};
use yuyib_model::{Material, MaterialIndex, Mesh, MeshPrimitive, Model};
use yuyib_render::{
    CapturedFrameRgba8, ClearColor, FrameTimePercentiles, GpuTimingMode, GpuTimingStatus,
    OffscreenBackend, OffscreenRenderer, RenderFrame, wgpu,
};
use yuyib_render_3d::{
    Camera3d, DiffuseIrradianceSh3d, Game3dLighting, Game3dScene, Game3dSceneConfig,
    Game3dSceneStats, Game3dShading, LambertLighting3d, PbrLighting3d, SsaoPolicy,
};

#[path = "ssao_bilateral/pixels.rs"]
mod pixels;
#[path = "ssao_bilateral/quality.rs"]
mod quality;
#[path = "ssao_bilateral/transition.rs"]
mod transition;
#[path = "ssao_bilateral/views.rs"]
mod views;

#[cfg(test)]
#[path = "ssao_bilateral/tests.rs"]
mod tests;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const FULL: [u32; 2] = [1920, 1080];
const ODD: [u32; 2] = [1001, 641];
const CLEAR: ClearColor = ClearColor::linear(0.52, 0.72, 0.91, 0.375);
const TIMEOUT: Duration = Duration::from_secs(30);

struct Scene {
    renderer: Game3dScene,
    world: World,
    models: Assets<Model>,
}

impl Scene {
    fn new() -> Result<Self> {
        let camera = Camera3d::new(
            [0.0; 3],
            [0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0],
            std::f32::consts::FRAC_PI_2,
            0.05,
            64.0,
        );
        let light = PbrLighting3d::new(
            LambertLighting3d::default(),
            DiffuseIrradianceSh3d::constant([0.80; 3])?,
        );
        let config = Game3dSceneConfig::new(4)?
            .with_camera(camera)
            .with_shading(Game3dShading::Pbr)
            .with_lighting(Game3dLighting::FixedPbr(light));
        let mut scene = Self {
            renderer: Game3dScene::new(".", config)?,
            world: World::new(),
            models: Assets::new(),
        };
        // Rear wall above the horizon, clear depth below. Two raised rails
        // cast contact shadows parallel to X and Y on the near panel.
        scene.panel([-2.0, 0.0, 2.0, 1.1], 7.0, [0.36, 0.50, 0.54])?;
        scene.panel([-1.45, -0.85, 0.0, 0.85], 1.6, [0.90, 0.83, 0.69])?;
        scene.panel([-0.30, -0.75, -0.007, 0.75], 1.45, [0.68, 0.24, 0.10])?;
        scene.panel([-1.32, -0.12, -0.48, 0.12], 1.45, [0.68, 0.24, 0.10])?;
        Ok(scene)
    }

    // Positions use units of half the projected frame height at a 90 degree FOV.
    fn panel(&mut self, [x0, y0, x1, y1]: [f32; 4], depth: f32, [r, g, b]: [f32; 3]) -> Result<()> {
        let vertices =
            [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| [x * depth, y * depth, -depth]);
        let face = MeshPrimitive::new(vertices.to_vec(), vec![0, 1, 2, 0, 2, 3])?
            .with_normals(vec![[0.0, 0.0, 1.0]; 4])?
            .with_material(MaterialIndex::new(0));
        let material = Material::new()
            .with_base_color_factor([r, g, b, 1.0])
            .with_metallic_roughness(0.0, 0.9);
        let mesh = Mesh::new(None, vec![face])?;
        let model = self
            .models
            .insert(Model::new(vec![mesh], vec![material], vec![])?);
        self.world
            .spawn((Model3d::new(model), Transform3d::default()));
        Ok(())
    }

    fn draw(&mut self, frame: &mut RenderFrame<'_>) -> Result<Game3dSceneStats> {
        let stats = self.renderer.render(frame, &mut self.world, &self.models)?;
        if stats.draw.primitive_draws != 4 || stats.draw.triangles != 8 {
            return Err(format!("Ожидалось четыре панели, получено {:?}", stats.draw).into());
        }
        Ok(stats)
    }
}

fn policies() -> Result<[Option<SsaoPolicy>; 3]> {
    let linear = SsaoPolicy::new(0.9, 0.02, 0.9, 8)?;
    Ok([None, Some(linear), Some(linear.with_bilateral(0.09)?)])
}

struct WakeThread(thread::Thread);

impl Wake for WakeThread {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn renderer(backend: OffscreenBackend, mode: GpuTimingMode) -> Result<OffscreenRenderer> {
    let mut init = std::pin::pin!(OffscreenRenderer::new_async_with_backend(
        FULL[0], FULL[1], mode, backend,
    ));
    let waker = Waker::from(Arc::new(WakeThread(thread::current())));
    let mut ctx = Context::from_waker(&waker);
    let deadline = Instant::now() + TIMEOUT;
    let gpu = loop {
        if let Poll::Ready(result) = init.as_mut().poll(&mut ctx) {
            break result?;
        }
        let wait = deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            return Err("Истекло время инициализации GPU".into());
        }
        thread::park_timeout(wait);
    };
    let adapter = gpu.with_raw_gpu(|device, _| device.adapter_info());
    if !matches!(
        (backend, adapter.backend),
        (
            OffscreenBackend::Automatic,
            wgpu::Backend::Dx12 | wgpu::Backend::Vulkan
        ) | (OffscreenBackend::Dx12, wgpu::Backend::Dx12)
            | (OffscreenBackend::Vulkan, wgpu::Backend::Vulkan)
    ) {
        return Err(format!("Запрошен {backend:?}, выбран {:?}", adapter.backend).into());
    }
    println!(
        "{}  {:?}  {}  {:?}",
        adapter.name,
        adapter.backend,
        if adapter.driver_info.is_empty() {
            &adapter.driver
        } else {
            &adapter.driver_info
        },
        gpu.gpu_timing_stats().status
    );
    Ok(gpu)
}

fn record(gpu: &mut OffscreenRenderer, scene: &mut Scene) -> Result<u64> {
    let mut output = None;
    gpu.render_frame(CLEAR, |frame| {
        output = Some((frame.frame_serial(), scene.draw(frame)));
    });
    let (serial, draw) = output.ok_or("Кадр пропущен")?;
    draw?;
    Ok(serial)
}

fn capture(gpu: &mut OffscreenRenderer, scene: &mut Scene) -> Result<CapturedFrameRgba8> {
    record(gpu, scene)?;
    let frame = gpu.capture_rgba8()?;
    if [frame.width(), frame.height()] != gpu.size() {
        return Err("Размер снимка отличается от размера цели".into());
    }
    Ok(frame)
}

fn measure(
    gpu: &mut OffscreenRenderer,
    name: &str,
    mut draw: impl FnMut(&mut OffscreenRenderer) -> Result<u64>,
) -> Result<()> {
    const WARMUP: usize = 24;
    const SAMPLES: usize = 120;
    // Image comparisons may have filled every timestamp slot. Reset marks
    // pending maps for discard, but polling retires them before the next draw.
    gpu.reset_gpu_timings();
    if gpu.gpu_timing_stats().pending_frames != 0 {
        gpu.with_raw_gpu(|device, _| {
            device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(TIMEOUT),
            })
        })?;
        while gpu.poll_gpu_timing()?.is_some() {}
        if gpu.gpu_timing_stats().pending_frames != 0 {
            return Err("Не освобождены слоты измерения GPU".into());
        }
    }
    let timed = matches!(
        gpu.gpu_timing_stats().status,
        GpuTimingStatus::Active { .. }
    );
    let mut cpu = Vec::with_capacity(SAMPLES);
    let mut hardware = Vec::with_capacity(SAMPLES);
    let deadline = Instant::now() + TIMEOUT;
    for i in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        let serial = draw(gpu)?;
        if i >= WARMUP {
            cpu.push(start.elapsed());
        }
        if timed {
            // Drain one timestamp outside both timing intervals. No image copy here.
            let sample = loop {
                if let Some(sample) = gpu.poll_gpu_timing()? {
                    break sample;
                }
                if Instant::now() >= deadline {
                    return Err("Истекло время ожидания GPU".into());
                }
                thread::yield_now();
            };
            if sample.frame_serial != serial || sample.size != FULL || sample.gpu_duration.is_zero()
            {
                return Err(format!("Неверная выборка GPU {sample:?}").into());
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
    println!("{name}  1920 × 1080  прогрев {WARMUP}  кадров {SAMPLES}");
    for (label, values) in [
        ("CPU render_frame", &mut cpu),
        ("GPU timestamps", &mut hardware),
    ] {
        if let Some(p) = FrameTimePercentiles::from_samples(values) {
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

fn save(path: &Path, image: &CapturedFrameRgba8) -> Result<()> {
    let mut out = BufWriter::new(File::create_new(path)?);
    image::write_buffer_with_format(
        &mut out,
        image.pixels(),
        image.width(),
        image.height(),
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )?;
    std::io::Write::flush(&mut out)?;
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let backend = match args.next().as_deref() {
        Some(flag) if flag == "--dx12" => OffscreenBackend::Dx12,
        Some(flag) if flag == "--vulkan" => OffscreenBackend::Vulkan,
        None => OffscreenBackend::Automatic,
        _ => return Err("Ожидается --dx12 или --vulkan и необязательная папка для PNG".into()),
    };
    let dir = args.next();
    if args.next().is_some()
        || dir
            .as_ref()
            .is_some_and(|s| s.as_encoded_bytes().starts_with(b"--"))
    {
        return Err("Лишний аргумент".into());
    }
    if let Some(path) = &dir {
        fs::create_dir_all(path)?;
    }
    let mut gpu = renderer(backend, GpuTimingMode::Frame)?;
    let mut scene = Scene::new()?;
    for [width, height] in [FULL, ODD] {
        gpu.resize(width, height)?;
        let mut frames = Vec::new();
        for (name, policy) in ["off", "linear", "bilateral"].into_iter().zip(policies()?) {
            scene.renderer.set_ssao(policy);
            if [width, height] == FULL {
                measure(&mut gpu, name, |gpu| record(gpu, &mut scene))?;
            }
            let frame = capture(&mut gpu, &mut scene)?;
            if let Some(path) = &dir {
                save(
                    &Path::new(path).join(format!("{name}-{width}x{height}.png")),
                    &frame,
                )?;
            }
            frames.push(frame);
        }
        quality::compare(&frames[0], &frames[1], &frames[2])?;
    }
    transition::measure(&mut gpu)?;
    views::check(&mut gpu)?;
    transition::check(&mut gpu)
}
