//! Offscreen frame and graph timestamp measurements. No presentation or CPU timings.

use std::{
    error::Error,
    time::{Duration, Instant},
};

use yuyib_render::{
    ClearColor, GPU_TIMING_SLOTS, GpuFrameTiming, GpuTimingMode, GpuTimingStatus,
    GraphPassDescriptor, OffscreenBackend, OffscreenRenderer, RenderGraph, RenderPhase, wgpu,
};

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const WARMUP: usize = 24;
const SAMPLES: usize = 120;
const TILES: u32 = 64 * 36;

// One 30x30 pixel tile per instance. The first draw writes depth. The second
// blends over one quadrant so both contributions can be checked in a capture.
const SHADER: &str = r"
struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vertex(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Vertex {
    let corners = array<vec2f, 6>(
        vec2f(0,0), vec2f(1,0), vec2f(0,1),
        vec2f(0,1), vec2f(1,0), vec2f(1,1)
    );
    let corner = corners[v];
    let tile = vec2f(f32(i % 64u), f32(i / 64u));
    let p = (tile + corner) / vec2f(64,36);
    return Vertex(vec4f(2.0 * p - 1.0, 0.1 + 0.6 * p.x * p.y, 1.0), corner);
}

@fragment
fn opaque(input: Vertex) -> @location(0) vec4f {
    let n = normalize(vec3f(2.0 * input.uv - 1.0, 1.0));
    let light = max(dot(n, normalize(vec3f(0.4, 0.2, 1.0))), 0.0);
    return vec4f(0.15 * light, 0.4 * light, 0.5 + 0.45 * light, 1.0);
}

@fragment
fn overlay(input: Vertex) -> @location(0) vec4f {
    return vec4f(1.0, 0.25 * input.uv.y, 0.0, 0.75);
}
";

fn workload(gpu: &OffscreenRenderer) -> Result<RenderGraph, Box<dyn Error>> {
    let (opaque, overlay) = gpu.with_raw_gpu(|device, _| {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("timing workload"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |entry, depth: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: gpu.color_format(),
                        blend: (!depth).then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: depth.then_some(wgpu::DepthStencilState {
                    format: gpu.depth_format(),
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        (pipeline("opaque", true), pipeline("overlay", false))
    });
    let mut graph = RenderGraph::new();
    graph.add_infallible_pass(
        GraphPassDescriptor::new("depth grid", RenderPhase::Opaque3d),
        move |frame| {
            frame.with_surface_pass_with_depth(
                wgpu::LoadOp::Load,
                wgpu::LoadOp::Clear(1.0),
                |pass| {
                    pass.set_pipeline(&opaque);
                    pass.draw(0..6, 0..TILES);
                },
            );
        },
    )?;
    graph.add_infallible_pass(
        GraphPassDescriptor::new("overlay", RenderPhase::World2d),
        move |frame| {
            frame.with_surface_pass(wgpu::LoadOp::Load, |pass| {
                pass.set_scissor_rect(0, 0, WIDTH / 2, HEIGHT / 2);
                pass.set_pipeline(&overlay);
                pass.draw(0..6, 0..TILES);
            });
        },
    )?;
    Ok(graph)
}

fn record(gpu: &mut OffscreenRenderer, graph: &mut RenderGraph) -> Result<(), Box<dyn Error>> {
    let mut result = Ok(());
    gpu.render_frame(ClearColor::default(), |frame| {
        result = graph.execute(frame).map(|_| ());
    });
    result?;
    Ok(())
}

fn collect(
    gpu: &mut OffscreenRenderer,
    graph: &mut RenderGraph,
    count: usize,
) -> Result<Vec<GpuFrameTiming>, Box<dyn Error>> {
    let mut samples = Vec::with_capacity(count);
    let mut submitted = 0;
    // The host clock is only a watchdog. All reported intervals come from queries.
    let deadline = Instant::now() + Duration::from_secs(30);
    while samples.len() < count {
        if Instant::now() >= deadline {
            return Err(format!("Истёк срок чтения GPU, {:?}", gpu.gpu_timing_stats()).into());
        }
        if submitted < count && gpu.gpu_timing_stats().pending_frames < GPU_TIMING_SLOTS {
            record(gpu, graph)?;
            submitted += 1;
        }
        if let Some(sample) = gpu.poll_gpu_timing()? {
            if sample.size != [WIDTH, HEIGHT]
                || sample.passes.len() != 2
                || sample.omitted_passes != 0
                || sample.passes[0].phase != RenderPhase::Opaque3d
                || sample.passes[1].phase != RenderPhase::World2d
                || sample.passes.iter().any(|pass| !pass.succeeded)
            {
                return Err("Неожиданный состав кадра GPU".into());
            }
            samples.push(sample);
        } else {
            std::thread::yield_now();
        }
    }
    Ok(samples)
}

fn verify_pixels(gpu: &OffscreenRenderer) -> Result<(), Box<dyn Error>> {
    let capture = gpu.capture_rgba8()?;
    let pixels = capture.pixels();
    let index = 4 * (WIDTH * (HEIGHT / 2) + WIDTH / 2) as usize;
    let overlay = &pixels[..4];
    let grid = &pixels[index..index + 4];
    if overlay[0] < 190 || overlay[2] > 65 || grid[0] > 40 || grid[2] < 127 {
        return Err(format!("Ошибка проверки пикселей RGBA8 {overlay:?} {grid:?}").into());
    }
    println!("RGBA8  World2d {overlay:?}  Opaque3d {grid:?}");
    Ok(())
}

fn summary(values: &mut [Duration]) -> (f64, f64) {
    values.sort_unstable();
    let n = values.len();
    let lower = values[(n - 1) / 2].as_secs_f64();
    let upper = values[n / 2].as_secs_f64();
    let p95 = values[(n * 95).div_ceil(100) - 1].as_secs_f64();
    ((lower + upper) * 500.0, p95 * 1000.0)
}

fn report(name: &str, mut values: Vec<Duration>) {
    if values.is_empty() {
        println!("{name}  нет измеримых интервалов");
        return;
    }
    let (median, p95) = summary(&mut values);
    println!(
        "{name:<10} n={}  медиана {median:.4} мс  p95 {p95:.4} мс",
        values.len()
    );
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let backend = match (args.next(), args.next()) {
        (None, None) => OffscreenBackend::Automatic,
        (Some(arg), None) if arg == "--vulkan" => OffscreenBackend::Vulkan,
        (Some(arg), None) if arg == "--dx12" => OffscreenBackend::Dx12,
        _ => return Err("Допустим один флаг --vulkan или --dx12".into()),
    };
    let mut gpu = pollster::block_on(OffscreenRenderer::new_async_with_backend(
        WIDTH,
        HEIGHT,
        GpuTimingMode::FrameAndGraph,
        backend,
    ))?;
    let adapter = gpu.with_raw_gpu(|device, _| device.adapter_info());
    let status = gpu.gpu_timing_stats().status;
    println!(
        "{}  {:?}  {:?}  {WIDTH} × {HEIGHT}",
        adapter.name, adapter.backend, adapter.device_type
    );
    println!("{status:?}");
    println!("Драйвер {} {}", adapter.driver, adapter.driver_info);
    let mut graph = workload(&gpu)?;
    if !matches!(status, GpuTimingStatus::Active { .. }) {
        record(&mut gpu, &mut graph)?;
        verify_pixels(&gpu)?;
        println!("Аппаратные метки недоступны. Время GPU не измерено.");
        return Ok(());
    }
    collect(&mut gpu, &mut graph, WARMUP)?;
    gpu.reset_gpu_timings();
    let samples = collect(&mut gpu, &mut graph, SAMPLES)?;
    verify_pixels(&gpu)?;
    let stats = gpu.gpu_timing_stats();
    println!(
        "Прогрев {WARMUP} кадров, пропущено {}, отклонено {}",
        stats.skipped_frames, stats.invalid_frames
    );
    report("Кадр GPU", samples.iter().map(|s| s.gpu_duration).collect());
    for (index, label) in ["Opaque3d", "World2d"].into_iter().enumerate() {
        if let Some(reason) = samples
            .iter()
            .find_map(|s| s.passes[index].gpu_duration.err())
        {
            eprintln!("{label}  первый отклонённый интервал  {reason}");
        }
        report(
            label,
            samples
                .iter()
                .filter_map(|s| s.passes[index].gpu_duration.ok())
                .collect(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_averages_the_middle_pair_and_p95_uses_nearest_rank() {
        let mut values: Vec<_> = (1..=120).rev().map(Duration::from_millis).collect();
        let (median, p95) = summary(&mut values);
        assert!((median - 60.5).abs() < 1e-9);
        assert!((p95 - 114.0).abs() < 1e-9);
    }
}
