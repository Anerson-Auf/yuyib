//! Perspective geometry and a repeated RGBA8 sprite for a split frame.

use yuyib_render::{ClearColor, OffscreenRenderer, RenderFrame, wgpu};

pub(super) const BACKGROUND: ClearColor = ClearColor::linear(0.006, 0.012, 0.023, 0.25);

pub(super) struct Scene {
    beams: wgpu::RenderPipeline,
    sprites: wgpu::RenderPipeline,
    tile: wgpu::BindGroup,
}

impl Scene {
    pub fn new(gpu: &OffscreenRenderer) -> Self {
        gpu.with_raw_gpu(|device, queue| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("FXAA view comparison"),
                source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
            });
            let pipeline = |vertex, fragment, depth: bool| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(vertex),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some(vertex),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fragment),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &[Some(gpu.color_target_format().into())],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: depth.then_some(wgpu::DepthStencilState {
                        format: gpu.depth_format(),
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
            let beams = pipeline("beams", "emissive", true);
            let sprites = pipeline("sprites", "checker", false);
            let tile = checker(device, queue, &sprites);
            Self {
                beams,
                sprites,
                tile,
            }
        })
    }

    pub fn beams(&self, frame: &mut RenderFrame<'_>) {
        frame.with_surface_pass_with_depth(wgpu::LoadOp::Load, wgpu::LoadOp::Clear(1.0), |pass| {
            pass.set_pipeline(&self.beams);
            pass.draw(0..6, 0..10);
        });
    }

    pub fn sprites(&self, frame: &mut RenderFrame<'_>, inverted: bool) {
        let area = frame.viewport();
        // Keep the 8x8 tile aligned to its local origin even after moving a view.
        let code = (area.x() & 7) | ((area.y() & 7) << 3) | (u32::from(inverted) << 6);
        frame.with_surface_pass(wgpu::LoadOp::Load, |pass| {
            pass.set_pipeline(&self.sprites);
            pass.set_bind_group(0, Some(&self.tile), &[]);
            pass.draw(0..3, code..code + 1);
        });
    }
}

fn checker(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::RenderPipeline,
) -> wgpu::BindGroup {
    let size = wgpu::Extent3d {
        width: 8,
        height: 8,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("pixel sprite"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let pixels: [[u8; 4]; 64] = std::array::from_fn(|i| {
        if i % 8 == 3 {
            [0, 160, 255, 0]
        } else if (i / 16 + (i % 8) / 2) % 2 == 0 {
            [255, 208, 0, 255]
        } else {
            [12, 0, 40, 85]
        }
    });
    queue.write_texture(
        texture.as_image_copy(),
        pixels.as_flattened(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(32),
            rows_per_image: Some(8),
        },
        size,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("pixel sprite"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    })
}
