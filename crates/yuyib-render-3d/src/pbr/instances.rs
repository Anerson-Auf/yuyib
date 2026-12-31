//! Пакеты PBR с общей привязкой материала и отдельными матрицами экземпляров.

use std::{
    cell::{OnceCell, RefCell},
    mem::{size_of, size_of_val},
};

use super::{
    Camera3d, CameraUniformRing, DepthLoad, DrawUniforms, GpuPbrMesh, GpuTexturedPbrMaterial,
    GpuTexturedPbrMesh, PbrCameraUniform, PbrDrawUniform, PbrLighting3d, PbrMaterial3d,
    PbrMeshRenderError, PbrMeshRenderer3d, RenderFrame, TEXTURED_PBR_VERTEX_LAYOUT,
    TexturedPbrBatchDraw, TexturedPbrMeshRenderer3d, validate_alpha_phase, wgpu,
};
use crate::{GpuDirectionalShadow, GpuSpecularIbl3d, SceneDrawStats, instancing::InstancePages};

#[cfg(test)]
mod tests;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Transform {
    model: [f32; 16],
    normals: [f32; 12],
}

const TRANSFORM_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<Transform>() as u64,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![
        7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4,
        11 => Float32x4, 12 => Float32x4, 13 => Float32x4
    ],
};

struct PipelineSpec {
    layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    depth_format: wgpu::TextureFormat,
    textured: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Opaque,
    Blend,
    Instanced,
}

impl PipelineSpec {
    fn create(&self, device: &wgpu::Device, phase: Phase, variant: usize) -> wgpu::RenderPipeline {
        let instanced = phase == Phase::Instanced;
        let transparent = phase == Phase::Blend;
        let vertices = if self.textured {
            TEXTURED_PBR_VERTEX_LAYOUT
        } else {
            crate::LIT_VERTEX_LAYOUT
        };
        let buffers = [Some(vertices), Some(TRANSFORM_LAYOUT)];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(match phase {
                Phase::Opaque => "yuyib opaque PBR",
                Phase::Blend => "yuyib blended PBR",
                Phase::Instanced => "yuyib instanced PBR",
            }),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some(if instanced { "vs_instanced" } else { "vs_main" }),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &buffers[..1 + usize::from(instanced)],
            },
            primitive: wgpu::PrimitiveState {
                front_face: if variant & 2 == 0 {
                    wgpu::FrontFace::Ccw
                } else {
                    wgpu::FrontFace::Cw
                },
                cull_mode: (variant & 1 == 0).then_some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth_format,
                depth_write_enabled: Some(!transparent),
                depth_compare: Some(wgpu::CompareFunction::Less),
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
                    blend: Some(if transparent {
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
    }
}

pub(super) struct Pipelines {
    spec: PipelineSpec,
    opaque: [wgpu::RenderPipeline; 4],
    blend: [OnceCell<wgpu::RenderPipeline>; 4],
    instanced: [OnceCell<wgpu::RenderPipeline>; 4],
    pages: RefCell<InstancePages<Transform>>,
}

fn variant(double_sided: bool, mirrored: bool) -> usize {
    usize::from(mirrored) * 2 + usize::from(double_sided)
}

impl Pipelines {
    pub(super) fn new(
        device: &wgpu::Device,
        layout: wgpu::PipelineLayout,
        shader: wgpu::ShaderModule,
        format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        textured: bool,
    ) -> Self {
        let spec = PipelineSpec {
            layout,
            shader,
            format,
            depth_format,
            textured,
        };
        let make = |phase| std::array::from_fn(|i| spec.create(device, phase, i));
        Self {
            opaque: make(Phase::Opaque),
            blend: std::array::from_fn(|_| OnceCell::new()),
            instanced: std::array::from_fn(|_| OnceCell::new()),
            pages: RefCell::default(),
            spec,
        }
    }

    pub(super) fn single(
        &self,
        device: &wgpu::Device,
        transparent: bool,
        double_sided: bool,
        mirrored: bool,
    ) -> &wgpu::RenderPipeline {
        let key = variant(double_sided, mirrored);
        if transparent {
            self.blend[key].get_or_init(|| self.spec.create(device, Phase::Blend, key))
        } else {
            &self.opaque[key]
        }
    }
}

// Один проход получает только одну семью геометрии. Состояние камеры и
// окружения общее, смена материала или порядка всегда начинает новую команду.
pub(crate) struct OpaquePass<'a> {
    pub camera: Camera3d,
    pub lighting: PbrLighting3d,
    pub depth: DepthLoad,
    pub ibl: Option<&'a GpuSpecularIbl3d>,
    pub shadow: Option<&'a GpuDirectionalShadow>,
    pub instancing: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Geometry<'a> {
    Factor(&'a GpuPbrMesh),
    Textured(&'a GpuTexturedPbrMesh, &'a GpuTexturedPbrMaterial),
}

#[derive(Clone, Copy)]
pub(crate) struct Item<'a> {
    pub(super) geometry: Geometry<'a>,
    order: i32,
    matrix: [f32; 16],
    material: PbrMaterial3d,
    normal_scale: f32,
    pub(super) double_sided: bool,
    pub(super) mirrored: bool,
}

impl<'a> Item<'a> {
    pub(crate) fn factor(
        (mesh, material, double_sided): (&'a GpuPbrMesh, PbrMaterial3d, bool),
        matrix: [f32; 16],
        order: i32,
    ) -> Self {
        Self {
            geometry: Geometry::Factor(mesh),
            order,
            matrix,
            material,
            normal_scale: 0.0,
            double_sided,
            mirrored: crate::model_matrix_reverses_winding(matrix),
        }
    }

    pub(crate) fn textured(draw: &TexturedPbrBatchDraw<'a>, order: i32) -> Self {
        Self {
            geometry: Geometry::Textured(draw.mesh, draw.binding),
            order,
            matrix: draw.model_matrix,
            material: draw.material,
            normal_scale: draw.normal_scale,
            double_sided: draw.double_sided,
            mirrored: crate::model_matrix_reverses_winding(draw.model_matrix),
        }
    }

    fn compatible(&self, next: &Self) -> bool {
        self.order == next.order
            && self.double_sided == next.double_sided
            && self.mirrored == next.mirrored
            && self.material == next.material
            && self.normal_scale == next.normal_scale
            && match (self.geometry, next.geometry) {
                (Geometry::Factor(a), Geometry::Factor(b)) => std::ptr::eq(a, b),
                (Geometry::Textured(a, left), Geometry::Textured(b, right)) => {
                    std::ptr::eq(a, b) && std::ptr::eq(left, right)
                }
                _ => false,
            }
    }

    pub(super) fn uniform(
        self,
        lighting: PbrLighting3d,
        transparent: bool,
    ) -> Result<PbrDrawUniform, PbrMeshRenderError> {
        validate_alpha_phase(self.material.alpha_mode(), transparent)?;
        let uniform = PbrDrawUniform::new(self.matrix, self.material, lighting)?;
        if let Geometry::Textured(_, binding) = self.geometry {
            if !self.normal_scale.is_finite() {
                return Err(PbrMeshRenderError::InvalidNormalScale);
            }
            return Ok(uniform.with_textures(binding, self.normal_scale, self.mirrored));
        }
        Ok(uniform)
    }
}

struct Bindings<'a> {
    pipelines: &'a Pipelines,
    cameras: &'a CameraUniformRing<PbrCameraUniform>,
    draws: &'a DrawUniforms<PbrDrawUniform>,
    environment: Environment<'a>,
}

enum Environment<'a> {
    Factor(&'a wgpu::BindGroup, &'a wgpu::BindGroup),
    Textured(&'a TexturedPbrMeshRenderer3d),
}

impl OpaquePass<'_> {
    fn try_instanced(
        &self,
        frame: &mut RenderFrame<'_>,
        items: &[Item<'_>],
        bindings: Bindings<'_>,
        stats: &mut SceneDrawStats,
    ) -> Result<bool, PbrMeshRenderError> {
        if !self.instancing || !items.windows(2).any(|pair| pair[0].compatible(&pair[1])) {
            return Ok(false);
        }
        if !InstancePages::<Transform>::supported(&frame.device().limits(), 14) {
            stats.instance_fallback_draws += items.len() as u64;
            return Ok(false);
        }
        let camera = PbrCameraUniform::for_frame(frame, self.camera, self.lighting)?;
        let mut transforms = Vec::with_capacity(items.len());
        let mut runs = Vec::new();
        let mut uniforms = Vec::new();
        for group in items.chunk_by(Item::compatible) {
            let item = group[0];
            let first = transforms.len() as u32;
            let uniform = item.uniform(self.lighting, false)?;
            uniforms.push(uniform);
            transforms.push(Transform {
                model: uniform.model,
                normals: uniform.normal_matrix,
            });
            for draw in &group[1..] {
                transforms.push(Transform {
                    model: draw.matrix,
                    normals: PbrDrawUniform::normals(draw.matrix)?,
                });
            }
            let key = variant(item.double_sided, item.mirrored);
            let pipeline = bindings.pipelines.instanced[key].get_or_init(|| {
                bindings
                    .pipelines
                    .spec
                    .create(frame.device(), Phase::Instanced, key)
            });
            runs.push((pipeline, item.geometry, first..transforms.len() as u32));
        }
        let offset = bindings
            .cameras
            .write_for_frame(frame, camera)
            .map_err(PbrMeshRenderError::Mesh)?;
        let Some((buffer, start)) =
            bindings
                .pipelines
                .pages
                .borrow_mut()
                .upload(frame, &transforms, stats)
        else {
            stats.instance_fallback_draws += items.len() as u64;
            return Ok(false);
        };
        let materials = bindings
            .draws
            .write(frame, &uniforms)
            .map_err(PbrMeshRenderError::Mesh)?;
        let end = start + size_of_val(transforms.as_slice()) as u64;
        let textured;
        let (ibl, environment) = match bindings.environment {
            Environment::Factor(ibl, shadow) => (Some(ibl), shadow),
            Environment::Textured(renderer) => {
                textured = renderer.environment(frame.device(), self.ibl, self.shadow);
                (None, &textured)
            }
        };
        frame.with_surface_pass_with_depth(wgpu::LoadOp::Load, self.depth.operation(), |pass| {
            pass.set_vertex_buffer(1, buffer.slice(start..end));
            pass.set_bind_group(0, bindings.cameras.bind_group(), &[offset]);
            pass.set_bind_group(3, environment, &[]);
            if let Some(ibl) = ibl {
                pass.set_bind_group(2, ibl, &[]);
            }
            for (index, (pipeline, geometry, range)) in runs.into_iter().enumerate() {
                pass.set_pipeline(pipeline);
                let (material, offset) = materials.binding(index);
                pass.set_bind_group(1, material, &[offset]);
                let (vertices, indices, index_count) = match geometry {
                    Geometry::Factor(mesh) => (
                        &mesh.0.vertex_buffer,
                        &mesh.0.index_buffer,
                        mesh.index_count(),
                    ),
                    Geometry::Textured(mesh, binding) => {
                        pass.set_bind_group(2, binding.bind_group(), &[]);
                        (&mesh.vertex_buffer, &mesh.index_buffer, mesh.index_count())
                    }
                };
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                let count = u64::from(range.end - range.start);
                pass.draw_indexed(0..index_count, 0, range);
                stats.triangles += u64::from(index_count / 3) * count;
                stats.draw_calls += 1;
                if count > 1 {
                    stats.instanced_draw_calls += 1;
                    stats.instanced_instances += count;
                }
            }
        });
        stats.render_passes += 1;
        Ok(true)
    }

    pub(crate) fn factors(
        &self,
        renderer: &PbrMeshRenderer3d,
        frame: &mut RenderFrame<'_>,
        items: &[Item<'_>],
        stats: &mut SceneDrawStats,
    ) -> Result<(), PbrMeshRenderError> {
        let bindings = Bindings {
            pipelines: &renderer.pipelines,
            cameras: &renderer.camera_uniforms,
            draws: &renderer.draw_uniforms,
            environment: Environment::Factor(
                self.ibl
                    .unwrap_or(&renderer.neutral_specular_ibl)
                    .bind_group(),
                self.shadow.unwrap_or(&renderer.neutral_shadow).bind_group(),
            ),
        };
        stats.primitive_draws += items.len() as u64;
        if !self.try_instanced(frame, items, bindings, stats)? {
            for (index, item) in items.iter().enumerate() {
                let Geometry::Factor(mesh) = item.geometry else {
                    unreachable!()
                };
                let draw = renderer.draw_with_specular_ibl(
                    frame,
                    self.camera,
                    mesh,
                    item.matrix,
                    item.material,
                    self.lighting,
                    if index == 0 {
                        self.depth
                    } else {
                        DepthLoad::Load
                    },
                    item.double_sided,
                    self.ibl,
                    self.shadow,
                )?;
                account(stats, draw);
            }
        }
        Ok(())
    }

    pub(crate) fn textured(
        &self,
        renderer: &TexturedPbrMeshRenderer3d,
        frame: &mut RenderFrame<'_>,
        draws: &[TexturedPbrBatchDraw<'_>],
        order: impl Fn(usize) -> i32,
        stats: &mut SceneDrawStats,
    ) -> Result<(), PbrMeshRenderError> {
        stats.primitive_draws += draws.len() as u64;
        if self.instancing && draws.len() > 1 {
            let items = draws
                .iter()
                .enumerate()
                .map(|(index, draw)| Item::textured(draw, order(index)))
                .collect::<Vec<_>>();
            let bindings = Bindings {
                pipelines: &renderer.pipelines,
                cameras: &renderer.camera_uniforms,
                draws: &renderer.draw_uniforms,
                environment: Environment::Textured(renderer),
            };
            if self.try_instanced(frame, &items, bindings, stats)? {
                return Ok(());
            }
        }
        let draw = renderer.draw_batch_with_specular_ibl(
            frame,
            self.camera,
            draws,
            self.lighting,
            self.depth,
            false,
            self.ibl,
            self.shadow,
        )?;
        account(stats, draw);
        Ok(())
    }
}

fn account(stats: &mut SceneDrawStats, draw: crate::MeshDrawStats) {
    stats.draw_calls += u64::from(draw.draw_calls);
    stats.triangles += u64::from(draw.triangles);
    stats.transient_uniform_buffer_allocations +=
        u64::from(draw.transient_uniform_buffer_allocations);
    stats.render_passes += 1;
}
