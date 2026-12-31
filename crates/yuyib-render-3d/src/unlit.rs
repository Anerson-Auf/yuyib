//! Общие параметры растеризации однотонных и текстурированных мешей Unlit.

use std::cell::OnceCell;

use super::{
    AlphaMode, MeshRenderError, MeshUniform, POSITION_VERTEX_LAYOUT, TEXTURED_VERTEX_LAYOUT, wgpu,
};

#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Uniform {
    mesh: MeshUniform,
    mask: [f32; 4],
}

impl Uniform {
    pub(super) fn new(mesh: MeshUniform, mode: AlphaMode) -> Result<Self, MeshRenderError> {
        let cutoff = match mode {
            AlphaMode::Mask { cutoff } if (0.0..=1.0).contains(&cutoff) => cutoff,
            AlphaMode::Mask { .. } => return Err(MeshRenderError::InvalidAlphaCutoff),
            AlphaMode::Opaque | AlphaMode::Blend => -1.0,
        };
        Ok(Self {
            mesh,
            mask: [cutoff, 0.0, 0.0, 0.0],
        })
    }
}

pub(super) struct Pipelines {
    layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    depth_format: wgpu::TextureFormat,
    textured: bool,
    variants: [OnceCell<wgpu::RenderPipeline>; 6],
}

impl Pipelines {
    pub(super) fn new(
        layout: wgpu::PipelineLayout,
        shader: wgpu::ShaderModule,
        format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        textured: bool,
    ) -> Self {
        Self {
            layout,
            shader,
            format,
            depth_format,
            textured,
            variants: std::array::from_fn(|_| OnceCell::new()),
        }
    }

    pub(super) fn get(
        &self,
        device: &wgpu::Device,
        blend: bool,
        double_sided: bool,
        mirrored: bool,
    ) -> &wgpu::RenderPipeline {
        // У двустороннего Unlit нет зависимости от front_facing.
        let faces = if double_sided {
            2
        } else {
            usize::from(mirrored)
        };
        let key = faces + 3 * usize::from(blend);
        self.variants[key].get_or_init(|| {
            let vertices = if self.textured {
                TEXTURED_VERTEX_LAYOUT
            } else {
                POSITION_VERTEX_LAYOUT
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if self.textured {
                    "yuyib textured unlit"
                } else {
                    "yuyib solid unlit"
                }),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(vertices)],
                },
                primitive: wgpu::PrimitiveState {
                    front_face: if faces == 1 {
                        wgpu::FrontFace::Cw
                    } else {
                        wgpu::FrontFace::Ccw
                    },
                    cull_mode: (!double_sided).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: self.depth_format,
                    depth_write_enabled: Some(!blend),
                    depth_compare: Some(if blend {
                        wgpu::CompareFunction::LessEqual
                    } else {
                        wgpu::CompareFunction::Less
                    }),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: Some(if blend {
                            wgpu::BlendState::ALPHA_BLENDING
                        } else {
                            wgpu::BlendState::REPLACE
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}
