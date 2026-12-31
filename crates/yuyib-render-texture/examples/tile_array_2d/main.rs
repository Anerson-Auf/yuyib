//! Карта тайлов с отдельным слоем `Texture2DArray` для каждого узора.
//! `cargo run --release -p yuyib-render-texture --example tile_array_2d`

#![forbid(unsafe_code)]

mod measure;
mod odd;
mod reference;

use std::{error::Error, fs::File, io::Write, path::Path};

use yuyib_2d::{Texture, TextureColorSpace, TextureSize};
use yuyib_image::encode_png_rgba8;
use yuyib_render::{ClearColor, OffscreenRenderer, wgpu};
use yuyib_render_texture::{
    GpuTextureArray, PreparedTextureArrayUpload, TextureArrayLimits, TextureSamplingPreset,
    TextureUploader,
};

use reference::LAYERS;
use wgpu::util::DeviceExt;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const WIDTH: u32 = 512;
const HEIGHT: u32 = 256;
const SIDE: u32 = 16;
const CLEAR: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 0.0);

#[derive(Clone, Copy)]
struct Cell {
    x: u32,
    y: u32,
    side: u32,
    layer: u32,
    lod: f32,
}

fn map(layers: u32) -> Vec<Cell> {
    let mut cells = Vec::new();
    for offset in [0, WIDTH / 2] {
        // Отрицательное значение включает автоматический выбор по производным UV.
        for (row, lod) in (0..).zip([-1.0, 0.0, 1.0, 1.5, 2.0, 3.0, 4.0, -1.0]) {
            let side = if row == 7 && offset > 0 { 8 } else { 32 };
            let top = row * 32;
            for y in (top..top + 32).step_by(side as usize) {
                for col in 0..WIDTH / 2 / side {
                    cells.push(Cell {
                        x: offset + col * side,
                        y,
                        side,
                        layer: (col + 3 * (y / side)) % layers,
                        lod,
                    });
                }
            }
        }
    }
    cells
}

fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("tile array"),
        source: wgpu::ShaderSource::Wgsl(include_str!("tiles.wgsl").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("tile array map"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 24,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Uint32, 2 => Float32],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(yuyib_render::OFFSCREEN_COLOR_FORMAT.into())],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn bind(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    tiles: &GpuTextureArray,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("tile array and sampler"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(tiles.view()),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(tiles.sampler()),
            },
        ],
    })
}

#[expect(
    clippy::cast_precision_loss,
    reason = "целые координаты контрольной карты не превышают 512"
)]
fn draw(
    host: &mut OffscreenRenderer,
    pipeline: &wgpu::RenderPipeline,
    groups: &[wgpu::BindGroup; 2],
    cells: &[Cell],
    layers: u32,
) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(cells.len() * 24);
    for cell in cells {
        if cell.layer >= layers {
            return Err(format!("invalid tile layer {} for {layers} layers", cell.layer).into());
        }
        let rect = [
            2.0 * cell.x as f32 / WIDTH as f32 - 1.0,
            1.0 - 2.0 * cell.y as f32 / HEIGHT as f32,
            2.0 * cell.side as f32 / WIDTH as f32,
            -2.0 * cell.side as f32 / HEIGHT as f32,
        ];
        data.extend(rect.into_iter().flat_map(f32::to_le_bytes));
        data.extend(cell.layer.to_le_bytes());
        data.extend(cell.lod.to_le_bytes());
    }
    let instances = host.with_raw_gpu(|device, _| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tile array instances"),
            contents: &data,
            usage: wgpu::BufferUsages::VERTEX,
        })
    });
    let split = u32::try_from(cells.partition_point(|c| c.x < WIDTH / 2))?;
    let count = u32::try_from(cells.len())?;
    let frame = host.render_and_capture_rgba8(CLEAR, |frame| {
        frame.with_surface_pass(wgpu::LoadOp::Load, |pass| {
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, instances.slice(..));
            for (group, range) in groups.iter().zip([0..split, split..count]) {
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..6, range);
            }
        });
    })?;
    Ok(frame.into_pixels())
}

fn verify_map(
    host: &mut OffscreenRenderer,
    uploader: &mut TextureUploader,
    pipeline: &wgpu::RenderPipeline,
    space: TextureColorSpace,
    layers: u32,
) -> Result<Vec<u8>> {
    let tile = Texture::new(TextureSize::new(SIDE, SIDE)?).with_color_space(space);
    let sources: Vec<_> = (0..layers).map(reference::tile).collect();
    let input: Vec<_> = sources
        .iter()
        .map(|pixels| (&tile, pixels.as_slice()))
        .collect();
    let mut upload = |preset: TextureSamplingPreset| -> Result<_> {
        let sampler = preset.sampler().with_anisotropy_clamp(1);
        let prepared =
            PreparedTextureArrayUpload::rgba8(&input, sampler, TextureArrayLimits::default())?;
        let tiles = uploader.upload_array(&prepared)?;
        if tiles.layer_count() != layers || tiles.metadata() != &tile {
            return Err("unexpected tile layout".into());
        }
        Ok(tiles)
    };
    let pixel = upload(TextureSamplingPreset::PixelArt)?;
    let smooth = upload(TextureSamplingPreset::Balanced)?;
    if pixel.sampling_diagnostics().mip_level_count() != 1
        || smooth.sampling_diagnostics().mip_level_count() != 5
        || uploader.cached_sampler_count() != 2
    {
        return Err("unexpected mip or sampler count".into());
    }
    let groups =
        host.with_raw_gpu(|device, _| [&pixel, &smooth].map(|tiles| bind(device, pipeline, tiles)));
    let cells = map(layers);
    let expected = reference::image(&cells, space);
    let pixels = draw(host, pipeline, &groups, &cells, layers)?;
    let diff = reference::compare(&expected, &pixels, space);
    println!(
        "{space:?} layers={layers} cells={} draws=2 pixels={} {diff:?}",
        cells.len(),
        expected.len()
    );
    if diff.bad != 0 {
        return Err("map differs from analytical reference".into());
    }
    if layers > 1 {
        for wrong_layer in [true, false] {
            let mut changed = cells.clone();
            for cell in &mut changed {
                if wrong_layer {
                    cell.layer = (cell.layer + 1) % layers;
                } else {
                    cell.lod = 0.0;
                }
            }
            let altered = draw(host, pipeline, &groups, &changed, layers)?;
            let diff = reference::compare(&expected, &altered, space);
            let name = if wrong_layer { "layer+1" } else { "lod=0" };
            println!("control {name} bad={}", diff.bad);
            if diff.bad < 5000 {
                return Err(format!("missed control {name}").into());
            }
        }
    }
    Ok(pixels)
}

fn run(benchmark: bool) -> Result<Vec<u8>> {
    let mut host = OffscreenRenderer::new(WIDTH, HEIGHT)?;
    let info = host.with_raw_gpu(|device, _| device.adapter_info());
    println!(
        "{} {:?} {:?} {} {}",
        info.name, info.backend, info.device_type, info.driver, info.driver_info
    );
    if !matches!(
        info.device_type,
        wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
    ) {
        return Err("tile array check requires a physical GPU".into());
    }
    let mut uploader = None;
    host.render_frame(CLEAR, |frame| {
        uploader = Some(TextureUploader::for_frame(frame, 2));
    });
    let mut uploader = uploader.ok_or("initialization frame was skipped")?;
    let pipeline = host.with_raw_gpu(|device, _| pipeline(device));
    verify_map(
        &mut host,
        &mut uploader,
        &pipeline,
        TextureColorSpace::Linear,
        1,
    )?;
    verify_map(
        &mut host,
        &mut uploader,
        &pipeline,
        TextureColorSpace::Linear,
        LAYERS,
    )?;
    let pixels = verify_map(
        &mut host,
        &mut uploader,
        &pipeline,
        TextureColorSpace::Srgb,
        LAYERS,
    )?;
    odd::verify(&mut host, &mut uploader, &pipeline)?;
    if benchmark {
        measure::run(&mut host)?;
    }
    Ok(pixels)
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => {
            run(false)?;
        }
        [mode] if mode == "--bench" => {
            run(true)?;
        }
        [mode, file]
            if mode == "--png"
                && Path::new(file)
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("png")) =>
        {
            let mut pixels = run(false)?;
            reference::preview(&mut pixels);
            let png = encode_png_rgba8(WIDTH, HEIGHT, &pixels)?;
            File::create_new(file)?.write_all(&png)?;
        }
        _ => return Err("tile_array_2d [--bench | --png new-file.png]".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a physical DX12 or Vulkan adapter"]
    fn renders_all_layers_and_mips_and_rejects_negative_controls() -> Result<()> {
        run(false)?;
        Ok(())
    }
}
