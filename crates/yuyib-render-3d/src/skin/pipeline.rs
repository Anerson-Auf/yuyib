use std::cell::OnceCell;

use super::{Faces, Matrix, TexturedSkinnedUniform, wgpu};
use crate::{
    SKINNED_MESH_WGSL, SKINNED_VERTEX_LAYOUT, TEXTURED_SKINNED_MESH_WGSL,
    TEXTURED_SKINNED_VERTEX_LAYOUT, dynamic_uniform_layout, skin_palette_layout,
    textured_skinned_material_layout,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Opaque,
    Blend,
    Shadow,
    ShadowMask,
}

const PHASES: usize = 4;
const FACES: usize = 3;

pub(super) struct Pipelines {
    pub view: wgpu::BindGroupLayout,
    pub instance: wgpu::BindGroupLayout,
    pub palette: wgpu::BindGroupLayout,
    pub texture: wgpu::BindGroupLayout,
    pub mask: wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    depth_format: wgpu::TextureFormat,
    shaders: [OnceCell<wgpu::ShaderModule>; 2],
    variants: [OnceCell<wgpu::RenderPipeline>; 2 * PHASES * FACES],
}

impl Pipelines {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let view = dynamic_uniform_layout(
            device,
            "skin view",
            wgpu::ShaderStages::VERTEX,
            size_of::<Matrix>() as u64,
        );
        let instance = dynamic_uniform_layout(
            device,
            "skin material",
            wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            size_of::<TexturedSkinnedUniform>() as u64,
        );
        let palette = skin_palette_layout(device, "skin pose");
        let texture = textured_skinned_material_layout(device, "skin texture and shadow");
        // При записи каскада нельзя одновременно читать его как текстуру.
        let mask = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("skin caster mask"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        Self {
            view,
            instance,
            palette,
            texture,
            mask,
            format,
            depth_format,
            shaders: std::array::from_fn(|_| OnceCell::new()),
            variants: std::array::from_fn(|_| OnceCell::new()),
        }
    }

    pub fn get(
        &self,
        device: &wgpu::Device,
        textured: bool,
        faces: Faces,
        phase: Phase,
    ) -> &wgpu::RenderPipeline {
        let key = faces as usize + FACES * (phase as usize + PHASES * usize::from(textured));
        self.variants[key].get_or_init(|| {
            let shadow = matches!(phase, Phase::Shadow | Phase::ShadowMask);
            let sample = textured && phase != Phase::Shadow;
            let blend = phase == Phase::Blend;
            let label = Some(if shadow {
                "skinned caster"
            } else {
                "skinned mesh"
            });
            let shader = self.shaders[usize::from(textured)].get_or_init(|| {
                let src = if textured {
                    TEXTURED_SKINNED_MESH_WGSL
                } else {
                    SKINNED_MESH_WGSL
                };
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label,
                    source: wgpu::ShaderSource::Wgsl(src.into()),
                })
            });
            let slots = [
                Some(&self.view),
                Some(&self.instance),
                Some(&self.palette),
                Some(if shadow { &self.mask } else { &self.texture }),
            ];
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label,
                bind_group_layouts: &slots[..3 + usize::from(sample)],
                immediate_size: 0,
            });
            let colors = [Some(wgpu::ColorTargetState {
                format: self.format,
                blend: Some(if blend {
                    wgpu::BlendState::ALPHA_BLENDING
                } else {
                    wgpu::BlendState::REPLACE
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label,
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(if textured {
                        TEXTURED_SKINNED_VERTEX_LAYOUT
                    } else {
                        SKINNED_VERTEX_LAYOUT
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    front_face: if matches!(faces, Faces::Mirrored) {
                        wgpu::FrontFace::Cw
                    } else {
                        wgpu::FrontFace::Ccw
                    },
                    cull_mode: (!matches!(faces, Faces::Both)).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: if shadow {
                        wgpu::TextureFormat::Depth32Float
                    } else {
                        self.depth_format
                    },
                    depth_write_enabled: Some(!blend),
                    // Слой с текстурой может лежать точно на основной поверхности.
                    depth_compare: Some(if textured && blend {
                        wgpu::CompareFunction::LessEqual
                    } else {
                        wgpu::CompareFunction::Less
                    }),
                    stencil: wgpu::StencilState::default(),
                    bias: if shadow {
                        wgpu::DepthBiasState {
                            constant: 2,
                            slope_scale: 1.5,
                            clamp: 0.0,
                        }
                    } else {
                        wgpu::DepthBiasState::default()
                    },
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: (phase != Phase::Shadow).then_some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(if shadow { "fs_shadow" } else { "fs_main" }),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: if shadow { &[] } else { &colors },
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}
