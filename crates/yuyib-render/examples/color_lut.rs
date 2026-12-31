//! Native offscreen LUT round-trip, image comparison and 1080p timings.

#[path = "color_lut/measure.rs"]
mod measure;
#[cfg(test)]
#[path = "color_lut/tests.rs"]
mod tests;

use yuyib_render::{
    CapturedFrameRgba8, ClearColor, ColorPostProcess, CookedColorLut, GpuTimingMode,
    OffscreenBackend, OffscreenRenderer, ToneMapping, wgpu,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const FULL: [u32; 2] = [1920, 1080];

// Every source channel is exactly representable in half precision.
const RAMP: &str = r"
@vertex
fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let v = array<vec2f, 3>(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return vec4f(v[i], 0, 1);
}

@fragment
fn fragment(@builtin(position) p: vec4f) -> @location(0) vec4f {
    let x = u32(p.x);
    let y = u32(p.y);
    let rgb = vec3u(x, y, 3u * x + 5u * y) % vec3u(257u);
    return vec4f(vec3f(rgb) / 256.0, f32(x % 5u) / 4.0);
}
";

fn ramp(gpu: &OffscreenRenderer) -> wgpu::RenderPipeline {
    gpu.with_raw_gpu(|device, _| {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("linear RGB ramp"),
            source: wgpu::ShaderSource::Wgsl(RAMP.into()),
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("linear RGB ramp"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(gpu.color_target_format().into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    })
}

fn draw(gpu: &mut OffscreenRenderer, pipeline: &wgpu::RenderPipeline) -> u64 {
    let mut serial = 0;
    gpu.render_frame(ClearColor::default(), |frame| {
        serial = frame.frame_serial();
        frame.with_surface_pass(wgpu::LoadOp::Load, |pass| {
            pass.set_pipeline(pipeline);
            pass.draw(0..3, 0..1);
        });
    });
    serial
}

// Multilinear in RGB, so trilinear interpolation reproduces the function
// throughout a cell. Swapping axes or using nearest sampling breaks the check.
fn look([r, g, b]: [f32; 3]) -> [f32; 3] {
    [r * g * b, (1.0 - r) * b, g]
}

fn verify(image: &CapturedFrameRgba8, creative: bool) -> Result<()> {
    if [image.width(), image.height()] != FULL
        || image.pixels().len() != FULL[0] as usize * FULL[1] as usize * 4
    {
        return Err("Неожиданный размер кадра".into());
    }
    let mut worst = 0.0_f32;
    for (i, pixel) in image.pixels().as_chunks::<4>().0.iter().enumerate() {
        let x = i % FULL[0] as usize;
        let y = i / FULL[0] as usize;
        let input =
            [x, y, 3 * x + 5 * y].map(|v| f32::from(u16::try_from(v % 257).unwrap()) / 256.0);
        let [red, green, blue] = if creative { look(input) } else { input };
        let alpha = f32::from(u16::try_from(x % 5)?) / 4.0;
        for (&actual, expected) in pixel.iter().zip([red, green, blue, alpha]) {
            worst = worst.max((f32::from(actual) - 255.0 * expected).abs());
        }
    }
    if worst > 1.0 {
        return Err(format!("Ошибка канала превышает одну ступень RGBA8, получено {worst}").into());
    }
    println!("  Максимальная ошибка в единицах RGBA8  {worst:.4}");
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
    let mut gpu = pollster::block_on(OffscreenRenderer::new_async_with_backend(
        FULL[0],
        FULL[1],
        GpuTimingMode::Frame,
        backend,
    ))?;
    let adapter = gpu.with_raw_gpu(|device, _| device.adapter_info());
    println!(
        "{}  {:?}  {}",
        adapter.name, adapter.backend, adapter.driver_info
    );
    let policy =
        ColorPostProcess::new(0.0, ToneMapping::LinearClamp)?.with_alpha_preservation(true);
    gpu.set_color_post_process(Some(policy));
    let pipeline = ramp(&gpu);
    let mut baseline: Option<CapturedFrameRgba8> = None;
    for (label, edge, creative) in [
        ("Без LUT", 0, false),
        ("Тождественная LUT", 17, false),
        ("Цветовая LUT", 33, true),
        ("Цветовая LUT", 64, true),
        ("После отключения", 0, false),
    ] {
        let lut = if edge == 0 {
            None
        } else {
            let baked = if creative {
                CookedColorLut::bake(edge, look)?
            } else {
                CookedColorLut::identity(edge)?
            };
            let decoded = CookedColorLut::from_bytes(baked.as_bytes())?;
            Some(gpu.upload_color_lut(&decoded)?)
        };
        gpu.set_color_lut(lut.as_ref())?;
        println!(
            "{label}  ребро {edge}  байт {}",
            lut.as_ref()
                .map_or(0, yuyib_render::GpuColorLut::texture_bytes)
        );
        measure::series(&mut gpu, &pipeline)?;
        let image = gpu.capture_rgba8()?;
        verify(&image, creative)?;
        if let Some(first) = &baseline {
            if lut.is_none() && first != &image {
                return Err("После отключения LUT исходный кадр изменился".into());
            }
            if !creative {
                let delta = first
                    .pixels()
                    .iter()
                    .zip(image.pixels())
                    .map(|(&a, &b)| a.abs_diff(b))
                    .max()
                    .unwrap_or_default();
                println!("  Максимальное отличие от исходного кадра  {delta}");
                if delta > 1 {
                    return Err("Тождественная LUT изменила цвет".into());
                }
            }
        } else {
            baseline = Some(image);
        }
    }
    Ok(())
}
