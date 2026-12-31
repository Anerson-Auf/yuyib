//! Small test draws for a pixel-aligned 2D layer and exact camera depth readback.

use yuyib_render::{OffscreenRenderer, RenderFrame, wgpu};

const SHADER: &str = r"
@vertex
fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let v = array<vec2f, 3>(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return vec4f(v[i], 0, 1);
}

@fragment
fn tiles(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let cell = vec2u(pos.xy) / 8u;
    return select(vec4f(0.08, 0.53, 0.82, 0.5), vec4f(0.88, 0.73, 0.14, 1),
                  (cell.x + cell.y) % 2u == 0u);
}

@group(0) @binding(0) var depth: texture_depth_2d;

@fragment
fn copy_z(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    // Preserve all 32 depth bits through a linear RGBA8 copy.
    return unpack4x8unorm(bitcast<u32>(textureLoad(depth, vec2i(pos.xy), 0)));
}
";

pub(super) fn pipeline(
    gpu: &OffscreenRenderer,
    entry: &str,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    gpu.with_raw_gpu(|device, _| {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("SSAO verification"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(format.into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    })
}

pub(super) fn copy_depth(
    frame: &mut RenderFrame<'_>,
    pipeline: &wgpu::RenderPipeline,
) -> wgpu::Texture {
    let [width, height] = frame.surface_size();
    let target = frame.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("SSAO camera depth readback"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let group = frame
        .device()
        .create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("SSAO depth input"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(frame.camera_depth_view()),
            }],
        });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    frame.with_color_only_pass(&view, wgpu::LoadOp::Clear(wgpu::Color::BLACK), |pass| {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, Some(&group), &[]);
        pass.draw(0..3, 0..1);
    });
    target
}
