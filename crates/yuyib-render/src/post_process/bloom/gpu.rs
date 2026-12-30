//! One reusable four-level pyramid per registered region. The output is read
//! by the existing tone-mapping pass with the same scissor as the meter.

use super::{BloomConfig, BloomThresholdMode};
use crate::{BLOOM_LEVELS, HDR_SCENE_FORMAT, RenderViewport};
use wgpu::{
    BindGroup, BindGroupLayout, Buffer, Device, LoadOp, RenderPipeline, Sampler, ShaderStages,
    TextureView,
};

pub(in crate::post_process) struct BloomInputs<'a> {
    pub device: &'a Device,
    pub queue: &'a wgpu::Queue,
    pub scene: &'a TextureView,
    pub layout: &'a BindGroupLayout,
    pub parameters: [u8; 64],
    pub config: BloomConfig,
    pub exposure: f32,
}

pub(in crate::post_process) struct BloomResources {
    pipelines: Pipelines,
    pub targets: Vec<Target>,
}

struct Pipelines {
    source: BindGroupLayout,
    coarse: BindGroupLayout,
    sampler: Sampler,
    extract: RenderPipeline,
    down: RenderPipeline,
    up: RenderPipeline,
    meter: Option<wgpu::ComputePipeline>,
}

pub(in crate::post_process) struct Target {
    pub area: RenderViewport,
    pub resolve: BindGroup,
    parameters: Buffer,
    extract: Buffer,
    meter: Option<BindGroup>,
    levels: [TextureView; BLOOM_LEVELS],
    down: [BindGroup; BLOOM_LEVELS],
    up: [BindGroup; BLOOM_LEVELS - 1],
}

impl BloomResources {
    pub fn new(device: &Device) -> Self {
        Self {
            pipelines: Pipelines::new(device),
            targets: Vec::new(),
        }
    }

    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        input: &BloomInputs<'_>,
        areas: &[RenderViewport],
    ) {
        let adaptive = matches!(
            input.config.threshold_mode(),
            BloomThresholdMode::Adaptive { .. }
        );
        if adaptive {
            self.pipelines
                .meter
                .get_or_insert_with(|| meter_pipeline(input.device));
        }

        for (index, &area) in areas.iter().enumerate() {
            // Moving or reordering views of the same sizes needs no allocation.
            if let Some(offset) = self.targets[index..]
                .iter()
                .position(|t| t.area.width() == area.width() && t.area.height() == area.height())
            {
                self.targets.swap(index, index + offset);
            } else {
                let fresh = Target::new(input, area, &self.pipelines);
                if index == self.targets.len() {
                    self.targets.push(fresh);
                } else {
                    self.targets[index] = fresh;
                }
            }
            let target = &mut self.targets[index];
            target.area = area;
            target.write(input);
            if adaptive && let Some(pipeline) = &self.pipelines.meter {
                target.measure(encoder, input, pipeline);
            }
            target.blur(encoder, &self.pipelines);
        }
        self.targets.truncate(areas.len());
    }
}

impl Target {
    fn new(input: &BloomInputs<'_>, area: RenderViewport, passes: &Pipelines) -> Self {
        let device = input.device;
        let levels: [TextureView; BLOOM_LEVELS] = std::array::from_fn(|level| {
            let size = wgpu::Extent3d {
                width: (area.width() >> (level + 1)).max(1),
                height: (area.height() >> (level + 1)).max(1),
                depth_or_array_layers: 1,
            };
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("yuyib bloom level"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR_SCENE_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        });
        let extract = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("yuyib bloom extract params"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let parameters = super::super::resolve_buffer(device);
        let resolve =
            super::super::resolve_group(device, input.layout, &parameters, input.scene, &levels[0]);
        let down = std::array::from_fn(|i| {
            let source = if i == 0 { input.scene } else { &levels[i - 1] };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("yuyib bloom source"),
                layout: &passes.source,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: extract.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&passes.sampler),
                    },
                ],
            })
        });
        let up = std::array::from_fn(|i| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("yuyib bloom upsample"),
                layout: &passes.coarse,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&levels[i + 1]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&passes.sampler),
                    },
                ],
            })
        });
        Self {
            area,
            resolve,
            parameters,
            extract,
            meter: None,
            levels,
            down,
            up,
        }
    }

    fn write(&self, input: &BloomInputs<'_>) {
        let region = [
            self.area.x(),
            self.area.y(),
            self.area.width(),
            self.area.height(),
        ];
        let mut resolve = input.parameters;
        resolve[8..12].copy_from_slice(&1_u32.to_ne_bytes());
        let mut extract = [0_u8; 48];
        let config = input.config;
        extract[..4].copy_from_slice(&config.threshold().to_ne_bytes());
        extract[4..8].copy_from_slice(&config.soft_knee().to_ne_bytes());
        if let BloomThresholdMode::Adaptive {
            multiplier,
            maximum,
        } = config.threshold_mode()
        {
            extract[8..12].copy_from_slice(&multiplier.to_ne_bytes());
            extract[12..16].copy_from_slice(&maximum.to_ne_bytes());
            extract[32..36].copy_from_slice(&input.exposure.to_ne_bytes());
            extract[36..40].copy_from_slice(&config.threshold().to_ne_bytes());
        }
        for (i, value) in region.iter().enumerate() {
            let offset = i * 4;
            extract[16 + offset..20 + offset].copy_from_slice(&value.to_ne_bytes());
            resolve[48 + offset..52 + offset].copy_from_slice(&value.to_ne_bytes());
        }
        input.queue.write_buffer(&self.extract, 0, &extract);
        input.queue.write_buffer(&self.parameters, 0, &resolve);
    }

    fn measure(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        input: &BloomInputs<'_>,
        pipeline: &wgpu::ComputePipeline,
    ) {
        let group = self.meter.get_or_insert_with(|| {
            input.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("yuyib bloom meter"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(input.scene),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.extract.as_entire_binding(),
                    },
                ],
            })
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("yuyib bloom luminance"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, Some(&*group), &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }

    fn blur(&self, encoder: &mut wgpu::CommandEncoder, pipes: &Pipelines) {
        for (i, source) in self.down.iter().enumerate() {
            let pipeline = if i == 0 { &pipes.extract } else { &pipes.down };
            draw(
                encoder,
                &self.levels[i],
                pipeline,
                source,
                LoadOp::Clear(wgpu::Color::BLACK),
            );
        }
        // Fine is only a colour attachment. Sampling it here would alias the write.
        for (i, source) in self.up.iter().enumerate().rev() {
            draw(encoder, &self.levels[i], &pipes.up, source, LoadOp::Load);
        }
    }
}

fn draw(
    encoder: &mut wgpu::CommandEncoder,
    target: &TextureView,
    pipeline: &RenderPipeline,
    group: &BindGroup,
    load: LoadOp<wgpu::Color>,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("yuyib bloom pyramid"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, Some(group), &[]);
    pass.draw(0..3, 0..1);
}

fn meter_pipeline(device: &Device) -> wgpu::ComputePipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("yuyib bloom meter WGSL"),
        source: wgpu::ShaderSource::Wgsl(include_str!("extract.wgsl").into()),
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("yuyib bloom meter"),
        layout: None,
        module: &shader,
        entry_point: Some("meter_main"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    })
}

impl Pipelines {
    fn new(device: &Device) -> Self {
        let source = bloom_src_layout(device);
        let coarse = bloom_upsample_layout(device);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("yuyib bloom sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("yuyib bloom WGSL"),
            source: wgpu::ShaderSource::Wgsl(include_str!("extract.wgsl").into()),
        });
        let upsample = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("yuyib bloom upsample WGSL"),
            source: wgpu::ShaderSource::Wgsl(include_str!("upsample.wgsl").into()),
        });
        let additive = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let blend = Some(wgpu::BlendState {
            color: additive,
            alpha: additive,
        });
        Self {
            extract: pipeline(device, &source, &shader, "extract_main", None),
            down: pipeline(device, &source, &shader, "downsample_main", None),
            up: pipeline(device, &coarse, &upsample, "upsample_main", blend),
            meter: None,
            source,
            coarse,
            sampler,
        }
    }
}

fn pipeline(
    device: &Device,
    layout: &BindGroupLayout,
    shader: &wgpu::ShaderModule,
    entry: &str,
    blend: Option<wgpu::BlendState>,
) -> RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("yuyib bloom layout"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(&layout),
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
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_SCENE_FORMAT,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn bloom_src_layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("yuyib bloom src layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(48),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

fn bloom_upsample_layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("yuyib bloom upsample layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}
