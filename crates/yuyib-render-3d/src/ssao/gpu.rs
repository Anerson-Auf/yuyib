use yuyib_render::{RenderDeviceId, RenderFrame, wgpu};

use super::{SsaoPolicy, inverse_matrix4, projection_matrix};
use crate::{
    CAMERA_UNIFORM_RING_CAPACITY, Camera3d, DynamicUniformRing, Game3dSceneError, MeshRenderError,
    dynamic_uniform_layout,
};

#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    inv_projection: [f32; 16],
    radius: f32,
    bias: f32,
    intensity: f32,
    sample_count: u32,
    inv_ao_size: [f32; 2],
    depth_delta: f32,
    padding: u32,
    origin: [u32; 2],
    draw_size: [u32; 2],
}

impl Params {
    fn new(
        frame: &RenderFrame<'_>,
        camera: Camera3d,
        policy: SsaoPolicy,
        size: [u32; 2],
    ) -> Result<Self, MeshRenderError> {
        let draw_size = frame.draw_size();
        let inv_projection = inverse_matrix4(projection_matrix(camera, draw_size)?)
            .filter(|matrix| matrix.iter().all(|v| v.is_finite()))
            .ok_or(MeshRenderError::InvalidCamera(
                "SSAO inverse projection failed",
            ))?;
        let viewport = frame.viewport();
        Ok(Self {
            inv_projection,
            radius: policy.radius,
            bias: policy.bias,
            intensity: policy.intensity,
            sample_count: policy.sample_count,
            inv_ao_size: super::dimensions(size).map(f32::recip),
            depth_delta: policy.depth_delta.unwrap_or(0.0),
            padding: 0,
            origin: [viewport.x(), viewport.y()],
            draw_size,
        })
    }
}

fn half_size(draw: [u32; 2], bilateral: bool) -> [u32; 2] {
    if bilateral {
        draw.map(|n| n.div_ceil(2))
    } else {
        draw.map(|n| (n / 2).max(1))
    }
}

struct Target {
    view: wgpu::TextureView,
    read: wgpu::BindGroup,
}

struct TextureBindings {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl TextureBindings {
    fn new(device: &wgpu::Device, depth: bool) -> Self {
        let (label, sample_type, binding_type, filter) = if depth {
            (
                "yuyib SSAO depth",
                wgpu::TextureSampleType::Depth,
                wgpu::SamplerBindingType::NonFiltering,
                wgpu::FilterMode::Nearest,
            )
        } else {
            (
                "yuyib SSAO input",
                wgpu::TextureSampleType::Float { filterable: true },
                wgpu::SamplerBindingType::Filtering,
                wgpu::FilterMode::Linear,
            )
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(binding_type),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(label),
            mag_filter: filter,
            min_filter: filter,
            ..Default::default()
        });
        Self { layout, sampler }
    }

    fn bind(&self, device: &wgpu::Device, view: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("yuyib SSAO texture"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }
}

struct Targets {
    size: [u32; 2],
    ao: Target,
    scratch: Option<Target>,
}

impl Targets {
    fn new(
        device: &wgpu::Device,
        bindings: &TextureBindings,
        size: [u32; 2],
        bilateral: bool,
    ) -> Self {
        let target = |label| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R16Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let read = bindings.bind(device, &view);
            Target { view, read }
        };
        Self {
            size,
            ao: target("yuyib SSAO ao"),
            scratch: bilateral.then(|| target("yuyib SSAO scratch")),
        }
    }
}

pub(crate) struct GpuSsao {
    device_id: RenderDeviceId,
    format: wgpu::TextureFormat,
    params: DynamicUniformRing<Params>,
    depth: TextureBindings,
    input: TextureBindings,
    targets: Targets,
    extract: wgpu::RenderPipeline,
    blur: Option<[wgpu::RenderPipeline; 2]>,
    composite: wgpu::RenderPipeline,
}

impl GpuSsao {
    fn new(frame: &RenderFrame<'_>, size: [u32; 2], bilateral: bool) -> Self {
        let device = frame.device();
        let format = frame.surface_format();
        let layout = dynamic_uniform_layout(
            device,
            "yuyib SSAO params layout",
            wgpu::ShaderStages::FRAGMENT,
            size_of::<Params>() as u64,
        );
        let params = DynamicUniformRing::new(
            device,
            "yuyib SSAO params",
            &layout,
            CAMERA_UNIFORM_RING_CAPACITY,
        );
        let depth = TextureBindings::new(device, true);
        let input = TextureBindings::new(device, false);
        let targets = Targets::new(device, &input, size, bilateral);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("yuyib SSAO"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ssao.wgsl").into()),
        });
        let layouts = [Some(&layout), Some(&depth.layout), Some(&input.layout)];
        let extract = pipeline(device, &shader, &layouts[..2], "extract_main", None);
        let blur = bilateral.then(|| {
            ["blur_x", "blur_y"].map(|entry| pipeline(device, &shader, &layouts, entry, None))
        });
        let composite = pipeline(
            device,
            &shader,
            &layouts,
            if bilateral {
                "bilateral_main"
            } else {
                "composite_main"
            },
            Some(format),
        );
        Self {
            device_id: frame.device_id(),
            format,
            params,
            depth,
            input,
            targets,
            extract,
            blur,
            composite,
        }
    }

    pub(crate) fn prepare<'a>(
        cache: &'a mut Option<Self>,
        frame: &RenderFrame<'_>,
        camera: Camera3d,
        policy: SsaoPolicy,
    ) -> Result<PreparedSsao<'a>, Game3dSceneError> {
        let bilateral = policy.depth_delta.is_some();
        if !bilateral && frame.draw_size() != frame.surface_size() {
            return Err(Game3dSceneError::SsaoNeedsFullTarget);
        }
        let depth = frame.camera_depth_view().texture();
        if !depth.usage().contains(wgpu::TextureUsages::TEXTURE_BINDING) {
            return Err(Game3dSceneError::SsaoNeedsSampleableDepth);
        }
        let size = half_size(frame.draw_size(), bilateral);
        let params = Params::new(frame, camera, policy, size)?;
        if cache.as_ref().is_some_and(|gpu| {
            gpu.device_id != frame.device_id()
                || gpu.format != frame.surface_format()
                || gpu.blur.is_some() != bilateral
        }) {
            *cache = None;
        }
        let gpu = cache.get_or_insert_with(|| Self::new(frame, size, bilateral));
        // Queue writes precede submission. Earlier views must keep their own origin and projection.
        let offset = gpu
            .params
            .write_for_frame(frame, params)
            .map_err(|overflow| MeshRenderError::UniformRingFull {
                uniform: "SSAO view",
                capacity: overflow.capacity,
            })?;
        if gpu.targets.size != size {
            gpu.targets = Targets::new(frame.device(), &gpu.input, size, bilateral);
        }
        Ok(PreparedSsao { gpu, offset })
    }
}

pub(crate) struct PreparedSsao<'a> {
    gpu: &'a GpuSsao,
    offset: u32,
}

impl PreparedSsao<'_> {
    pub(crate) fn draw(self, frame: &mut RenderFrame<'_>, has_geometry: bool) {
        let Self { gpu, offset } = self;
        // Without a geometry pass the depth attachment may still belong to
        // a previous frame. Neither SSAO mode should shade the current layer.
        if !has_geometry {
            return;
        }
        let depth = gpu.depth.bind(frame.device(), frame.camera_depth_view());
        let draw = |pass: &mut wgpu::RenderPass<'_>,
                    pipeline: &wgpu::RenderPipeline,
                    input: Option<&Target>| {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, gpu.params.bind_group(), &[offset]);
            pass.set_bind_group(1, &depth, &[]);
            if let Some(target) = input {
                pass.set_bind_group(2, &target.read, &[]);
            }
            pass.draw(0..3, 0..1);
        };
        let ao = &gpu.targets.ao;
        let clear = wgpu::LoadOp::Clear(wgpu::Color::WHITE);
        frame.with_color_only_pass(&ao.view, clear, |pass| draw(pass, &gpu.extract, None));
        if let (Some([horizontal, vertical]), Some(scratch)) = (&gpu.blur, &gpu.targets.scratch) {
            frame.with_color_only_pass(&scratch.view, clear, |pass| {
                draw(pass, horizontal, Some(ao));
            });
            frame.with_color_only_pass(&ao.view, clear, |pass| draw(pass, vertical, Some(scratch)));
        }
        frame.with_surface_pass(wgpu::LoadOp::Load, |pass| {
            draw(pass, &gpu.composite, Some(ao));
        });
    }
}

fn pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    entry: &str,
    composite: Option<wgpu::TextureFormat>,
) -> wgpu::RenderPipeline {
    let target = wgpu::ColorTargetState {
        format: composite.unwrap_or(wgpu::TextureFormat::R16Float),
        blend: composite.map(|_| wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::Src,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        }),
        write_mask: wgpu::ColorWrites::ALL,
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("yuyib SSAO pipeline layout"),
                bind_group_layouts: layouts,
                immediate_size: 0,
            }),
        ),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vertex_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(target)],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::{Params, half_size};

    #[test]
    fn matches_shader_uniform_layout() {
        assert_eq!(size_of::<Params>(), 112);
        assert_eq!(std::mem::offset_of!(Params, depth_delta), 88);
        assert_eq!(std::mem::offset_of!(Params, origin), 96);
        assert_eq!(std::mem::offset_of!(Params, draw_size), 104);
    }

    #[test]
    fn filtered_sizes_cover_odd_edges() {
        assert_eq!(half_size([1, 1], true), [1, 1]);
        assert_eq!(half_size([3, 4], true), [2, 2]);
        assert_eq!(half_size([1001, 641], true), [501, 321]);
        assert_eq!(half_size([1001, 641], false), [500, 320]);
    }
}
