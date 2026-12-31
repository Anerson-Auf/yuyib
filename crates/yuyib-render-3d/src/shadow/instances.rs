//! Одна страница геометрии на все каскады направленного света.

use std::{cell::OnceCell, mem::size_of_val};

use super::{
    DirectionalShadowCaster3d, FactorShadowCasterDraw, GpuDirectionalShadow, LIT_VERTEX_LAYOUT,
    RenderFrame, SHADOW_CASTER_FACTOR_WGSL, SHADOW_CASTER_TEXTURED_WGSL, ShadowCasterUniform,
    TEXTURED_PBR_VERTEX_LAYOUT, TexturedShadowCasterDraw, textured_pbr_material_layout, wgpu,
};
use crate::{
    SceneDrawStats,
    instancing::{InstancePages, PAGE},
};

const MATRIX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<[f32; 16]>() as u64,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4],
};

#[derive(Clone, Copy, PartialEq)]
enum Faces {
    Front,
    Mirrored,
    Both,
}

impl Faces {
    fn for_matrix(matrix: [f32; 16]) -> Self {
        if crate::model_matrix_reverses_winding(matrix) {
            Self::Mirrored
        } else {
            Self::Front
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Caster<'a> {
    vertices: &'a wgpu::Buffer,
    indices: &'a wgpu::Buffer,
    count: u32,
    texture: Option<&'a wgpu::BindGroup>,
    matrix: [f32; 16],
    color: [f32; 4],
    cutoff: f32,
    sample_alpha: bool,
    faces: Faces,
    order: i32,
}

impl<'a> From<FactorShadowCasterDraw<'a>> for Caster<'a> {
    fn from(item: FactorShadowCasterDraw<'a>) -> Self {
        Self {
            vertices: &item.mesh.0.vertex_buffer,
            indices: &item.mesh.0.index_buffer,
            count: item.mesh.index_count(),
            texture: None,
            matrix: item.model_matrix,
            color: item.base_color,
            cutoff: item.alpha_cutoff,
            sample_alpha: false,
            faces: Faces::for_matrix(item.model_matrix),
            order: 0,
        }
    }
}

impl<'a> From<TexturedShadowCasterDraw<'a>> for Caster<'a> {
    fn from(item: TexturedShadowCasterDraw<'a>) -> Self {
        Self {
            vertices: &item.mesh.vertex_buffer,
            indices: &item.mesh.index_buffer,
            count: item.mesh.index_count(),
            texture: Some(item.material.bind_group()),
            matrix: item.model_matrix,
            color: item.base_color,
            cutoff: item.alpha_cutoff,
            sample_alpha: item.material.has_base_color(),
            faces: Faces::for_matrix(item.model_matrix),
            order: 0,
        }
    }
}

impl Caster<'_> {
    pub(crate) fn for_scene(mut self, order: i32, double_sided: bool) -> Self {
        self.order = order;
        if double_sided {
            self.faces = Faces::Both;
        }
        self
    }

    fn compatible(&self, next: &Self) -> bool {
        self.order == next.order
            && self.faces == next.faces
            && std::ptr::eq(self.vertices, next.vertices)
            && std::ptr::eq(self.indices, next.indices)
            && self.texture == next.texture
            && self.color[3] == next.color[3]
            && self.cutoff == next.cutoff
            && self.sample_alpha == next.sample_alpha
    }

    fn uniform(self, light_view_proj: [f32; 16]) -> ShadowCasterUniform {
        ShadowCasterUniform {
            light_view_proj,
            model: self.matrix,
            base_color: self.color,
            alpha_cutoff: [self.cutoff, f32::from(self.sample_alpha), 0.0, 0.0],
        }
    }
}

pub(super) struct Pipelines {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    depth_format: wgpu::TextureFormat,
    textured: bool,
    variants: [OnceCell<wgpu::RenderPipeline>; 6],
}

impl Pipelines {
    pub(super) fn new(
        device: &wgpu::Device,
        depth_format: wgpu::TextureFormat,
        draw_layout: &wgpu::BindGroupLayout,
        textured: bool,
    ) -> Self {
        let source = if textured {
            SHADOW_CASTER_TEXTURED_WGSL
        } else {
            SHADOW_CASTER_FACTOR_WGSL
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("yuyib directional shadow caster"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let material = textured.then(|| textured_pbr_material_layout(device));
        let layouts = [Some(draw_layout), material.as_ref()];
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("yuyib directional shadow caster layout"),
            bind_group_layouts: &layouts[..1 + usize::from(textured)],
            immediate_size: 0,
        });
        Self {
            shader,
            layout,
            depth_format,
            textured,
            variants: std::array::from_fn(|_| OnceCell::new()),
        }
    }

    fn get(&self, device: &wgpu::Device, faces: Faces, instanced: bool) -> &wgpu::RenderPipeline {
        let index = faces as usize + 3 * usize::from(instanced);
        self.variants[index].get_or_init(|| {
            let vertices = if self.textured {
                TEXTURED_PBR_VERTEX_LAYOUT
            } else {
                LIT_VERTEX_LAYOUT
            };
            let buffers = [Some(vertices), Some(MATRIX_LAYOUT)];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("yuyib directional shadow caster"),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some(if instanced { "vs_instanced" } else { "vs_main" }),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &buffers[..1 + usize::from(instanced)],
                },
                primitive: wgpu::PrimitiveState {
                    front_face: if faces == Faces::Mirrored {
                        wgpu::FrontFace::Cw
                    } else {
                        wgpu::FrontFace::Ccw
                    },
                    cull_mode: (faces != Faces::Both).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: self.depth_format,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 1.5,
                        clamp: 0.0,
                    },
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}

impl DirectionalShadowCaster3d {
    fn upload_matrices(
        &self,
        frame: &RenderFrame<'_>,
        items: &[Caster<'_>],
        cascades: u32,
        stats: &mut SceneDrawStats,
    ) -> Option<(wgpu::Buffer, std::ops::Range<u64>)> {
        if !items.windows(2).any(|pair| pair[0].compatible(&pair[1])) {
            return None;
        }
        let matrices = items.iter().map(|item| item.matrix).collect::<Vec<_>>();
        let range = InstancePages::<[f32; 16]>::supported(&frame.device().limits(), 11)
            .then(|| self.pages.borrow_mut().upload(frame, &matrices, stats))
            .flatten();
        if let Some((buffer, offset)) = range {
            return Some((
                buffer,
                offset..offset + size_of_val(matrices.as_slice()) as u64,
            ));
        }
        stats.instance_fallback_draws += items.len() as u64 * u64::from(cascades);
        None
    }

    pub(crate) fn draw_cascades<'a>(
        &self,
        frame: &mut RenderFrame<'_>,
        shadow: &GpuDirectionalShadow,
        mut source: impl Iterator<Item = Caster<'a>>,
        clear_first: bool,
        instancing: bool,
    ) -> SceneDrawStats {
        let mut stats = SceneDrawStats::default();
        let capacity = source.size_hint().0.min(PAGE);
        let mut items = Vec::with_capacity(capacity);
        let mut runs = Vec::new();
        let mut data = Vec::new();
        let mut clear = clear_first;
        loop {
            items.clear();
            items.extend(source.by_ref().take(PAGE));
            if items.is_empty() {
                if clear {
                    for cascade in 0..shadow.cascade_count() {
                        frame.with_depth_only_pass(
                            shadow.cascade_depth_view(cascade),
                            wgpu::LoadOp::Clear(1.0),
                            |_| {},
                        );
                        stats.render_passes += 1;
                    }
                }
                return stats;
            }
            let matrices = if instancing {
                self.upload_matrices(frame, &items, shadow.cascade_count(), &mut stats)
            } else {
                None
            };
            runs.clear();
            let mut first = 0;
            for group in items.chunk_by(|a, b| matrices.is_some() && a.compatible(b)) {
                let item = group[0];
                let family = if item.texture.is_some() {
                    &self.textured
                } else {
                    &self.factor
                };
                let pipeline = family.get(frame.device(), item.faces, matrices.is_some());
                let count = group.len() as u32;
                let range = if matrices.is_some() {
                    first..first + count
                } else {
                    0..1
                };
                runs.push((pipeline, item, range));
                first += count;
            }
            // Одна запись матриц на страницу. Меняется только проекция света.
            for cascade in 0..shadow.cascade_count() {
                let light = shadow.light_view_proj_cascade(cascade);
                let view = shadow.cascade_depth_view(cascade);
                let load = if clear {
                    wgpu::LoadOp::Clear(1.0)
                } else {
                    wgpu::LoadOp::Load
                };
                data.clear();
                data.extend(runs.iter().map(|(_, item, _)| item.uniform(light)));
                let transient = self.uniforms.record_page(frame, &data, |frame, batch| {
                    frame.with_depth_only_pass(view, load, |pass| {
                        if let Some((buffer, range)) = &matrices {
                            pass.set_vertex_buffer(1, buffer.slice(range.clone()));
                        }
                        for (i, (pipeline, item, range)) in runs.iter().enumerate() {
                            pass.set_pipeline(pipeline);
                            let (group, offset) = batch.binding(i);
                            pass.set_bind_group(0, group, &[offset]);
                            if let Some(binding) = item.texture {
                                pass.set_bind_group(1, binding, &[]);
                            }
                            pass.set_vertex_buffer(0, item.vertices.slice(..));
                            pass.set_index_buffer(
                                item.indices.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            pass.draw_indexed(0..item.count, 0, range.clone());
                            let count = u64::from(range.end - range.start);
                            stats.draw_calls += 1;
                            stats.triangles += u64::from(item.count / 3) * count;
                            stats.primitive_draws += count;
                            if count > 1 {
                                stats.instanced_instances += count;
                                stats.instanced_draw_calls += 1;
                            }
                        }
                    });
                });
                stats.transient_uniform_buffer_allocations += u64::from(transient);
                stats.render_passes += 1;
            }
            clear = false;
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn empty_and_saturated_shadow_pages_count_both_cascades() {
    use crate::{DirectionalShadowConfig, LitMeshInstance3d, LitMeshRenderer3d, PbrMeshRenderer3d};
    use yuyib_render::{ClearColor, OffscreenRenderer};

    let mut target = OffscreenRenderer::new(32, 32).unwrap();
    let mut renderer = None;
    for warm in [false, true] {
        target.render_frame(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            let config = DirectionalShadowConfig::new(32, [0.0; 3], [2.0; 3], 0.001)
                .unwrap()
                .with_far_cascade([5.0; 3])
                .unwrap();
            let map =
                GpuDirectionalShadow::create_for_frame(frame, config, [0.0, 0.0, -1.0]).unwrap();
            let r = renderer.get_or_insert_with(|| DirectionalShadowCaster3d::new_for_frame(frame));
            let empty = r.draw_opaque_casters_with_stats(frame, &map, &[], &[], true);
            assert_eq!(empty.render_passes, 2);
            assert_eq!(empty.draw_calls, 0);
            let mesh = PbrMeshRenderer3d::new_for_frame(frame)
                .upload_mesh_for_frame(frame, &yuyib_model::MeshPrimitive::cube(0.2).unwrap())
                .unwrap();
            let mut matrix = LitMeshInstance3d::default().model_matrix;
            matrix[12] = 15.0;
            let item = FactorShadowCasterDraw {
                mesh: &mesh,
                model_matrix: matrix,
                base_color: [1.0; 4],
                alpha_cutoff: -1.0,
            };
            let capacity = PAGE * LitMeshRenderer3d::MAX_INSTANCE_PAGES;
            let count = if warm { 2 } else { capacity + 2 };
            let draws = std::iter::repeat_n(Caster::from(item), count);
            let stats = r.draw_cascades(frame, &map, draws, true, true);
            assert_eq!(stats.primitive_draws, count as u64 * 2);
            assert_eq!(stats.instance_fallback_draws, if warm { 0 } else { 4 });
            assert_eq!(stats.instance_page_writes, if warm { 1 } else { 128 });
            assert_eq!(stats.draw_calls, if warm { 2 } else { 260 });
            assert_eq!(
                stats.instance_buffer_allocations,
                if warm { 0 } else { 128 }
            );
        });
    }
}
