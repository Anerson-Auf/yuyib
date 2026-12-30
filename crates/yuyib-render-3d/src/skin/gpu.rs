use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    ops::Range,
};

use super::{
    GpuTexture, Item, MAX_SKIN_DRAWS_PER_FRAME, MAX_SKIN_PALETTES_PER_FRAME, Matrix,
    TexturedSkinnedUniform,
    pipeline::{Phase, Pipelines},
    wgpu,
};
use crate::{
    DepthLoad, GpuDirectionalShadow, MAX_SKIN_JOINTS, MeshDrawStats, MeshRenderError, RenderFrame,
    SceneDrawStats,
    draw_uniforms::{Batch, DrawUniforms},
};

struct Slot {
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
}

#[derive(Default)]
struct Slots {
    serial: Option<u64>,
    draws: usize,
    used: usize,
    pages: Vec<Slot>,
    last: Vec<Matrix>,
}

impl Slots {
    // При прямой отрисовке примитивы одного узла приходят отдельными вызовами.
    // Сравниваем содержимое, поскольку адрес среза может использоваться повторно.
    fn reuses(&self, serial: u64, palettes: &[&[Matrix]]) -> bool {
        self.serial == Some(serial)
            && self.used != 0
            && palettes.len() == 1
            && self.last == palettes[0]
    }

    fn check(&self, serial: u64, draws: usize, palettes: usize) -> Result<(), MeshRenderError> {
        let fresh = self.serial != Some(serial);
        for (used, requested, capacity, uniform) in [
            (
                self.used,
                palettes,
                MAX_SKIN_PALETTES_PER_FRAME,
                "skin palettes",
            ),
            (self.draws, draws, MAX_SKIN_DRAWS_PER_FRAME, "skin draws"),
        ] {
            let remaining = if fresh { capacity } else { capacity - used };
            if requested > remaining {
                return Err(MeshRenderError::UniformRingFull { uniform, capacity });
            }
        }
        Ok(())
    }

    fn upload(
        &mut self,
        frame: &RenderFrame<'_>,
        layout: &wgpu::BindGroupLayout,
        palettes: &[&[Matrix]],
        draws: usize,
    ) -> Result<Uploads, MeshRenderError> {
        let serial = frame.frame_serial();
        let same = self.reuses(serial, palettes);
        let count = if same { 0 } else { palettes.len() };
        self.check(serial, draws, count)?;
        if self.serial != Some(serial) {
            self.serial = Some(serial);
            self.draws = 0;
            self.used = 0;
        }
        self.draws += draws;
        if same {
            return Ok(Uploads {
                groups: vec![self.pages[self.used - 1].group.clone()],
                ..Uploads::default()
            });
        }
        let mut uploads = Uploads::default();
        for &matrices in palettes {
            if self.pages.len() == self.used {
                let buffer = frame.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some("skin palette"),
                    size: (MAX_SKIN_JOINTS * size_of::<Matrix>()) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let group = frame
                    .device()
                    .create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("skin palette"),
                        layout,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: buffer.as_entire_binding(),
                        }],
                    });
                self.pages.push(Slot { buffer, group });
                uploads.allocations += 1;
            }
            let slot = &self.pages[self.used];
            frame
                .queue()
                .write_buffer(&slot.buffer, 0, bytemuck::cast_slice(matrices));
            uploads.groups.push(slot.group.clone());
            uploads.matrices += matrices.len();
            uploads.writes += 1;
            self.used += 1;
        }
        if let Some(last) = palettes.last() {
            self.last.clear();
            self.last.extend_from_slice(last);
        }
        Ok(uploads)
    }
}

#[derive(Default)]
struct Uploads {
    groups: Vec<wgpu::BindGroup>,
    allocations: usize,
    matrices: usize,
    writes: usize,
}

pub(crate) struct Gpu {
    pipelines: Pipelines,
    views: DrawUniforms<Matrix>,
    uniforms: DrawUniforms<TexturedSkinnedUniform>,
    slots: RefCell<Slots>,
    neutral: OnceCell<GpuDirectionalShadow>,
}

struct Bound<'a> {
    color: &'a wgpu::RenderPipeline,
    shadow: Option<&'a wgpu::RenderPipeline>,
    texture: Option<usize>,
}

pub(crate) struct Prepared<'a> {
    items: &'a [Item<'a>],
    views: Batch<'a>,
    uniforms: Batch<'a>,
    palettes: Uploads,
    bound: Vec<Bound<'a>>,
    colors: Vec<wgpu::BindGroup>,
    masks: Vec<Option<wgpu::BindGroup>>,
}

impl Gpu {
    pub fn check_scene(
        &self,
        frame: &RenderFrame<'_>,
        plan: &super::Plan<'_>,
    ) -> Result<(), MeshRenderError> {
        let slots = self.slots.borrow();
        let count = if slots.reuses(frame.frame_serial(), &plan.palettes) {
            0
        } else {
            plan.palettes.len()
        };
        slots.check(frame.frame_serial(), plan.draws.len(), count)
    }

    pub fn scene<'a>(
        &'a self,
        frame: &RenderFrame<'_>,
        camera: crate::Camera3d,
        plan: &'a super::Plan<'a>,
        shadow: Option<&GpuDirectionalShadow>,
    ) -> Result<Prepared<'a>, MeshRenderError> {
        let view = camera.view_projection(frame.draw_size())?;
        self.prepare(frame, view, &plan.draws, &plan.palettes, shadow)
    }

    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let pipelines = Pipelines::new(device, format, depth_format);
        let views = DrawUniforms::new(device, &pipelines.view, 16);
        let uniforms = DrawUniforms::new(device, &pipelines.instance, 64);
        Self {
            pipelines,
            views,
            uniforms,
            slots: RefCell::default(),
            neutral: OnceCell::new(),
        }
    }

    pub(crate) fn single(
        &self,
        frame: &mut RenderFrame<'_>,
        view: Matrix,
        item: Item<'_>,
        palette: &[Matrix],
        depth: DepthLoad,
        shadow: Option<&GpuDirectionalShadow>,
    ) -> Result<MeshDrawStats, MeshRenderError> {
        let items = [item];
        let prepared = self.prepare(frame, view, &items, &[palette], shadow)?;
        let mut stats = SceneDrawStats::default();
        prepared.color(frame, 0..1, depth, &mut stats);
        Ok(MeshDrawStats {
            triangles: item.geometry.buffers().2 / 3,
            draw_calls: 1,
            transient_uniform_buffer_allocations: 0,
        })
    }

    fn texture_group(
        &self,
        frame: &RenderFrame<'_>,
        image: &GpuTexture,
        shadow: Option<&GpuDirectionalShadow>,
        caster: bool,
    ) -> wgpu::BindGroup {
        let image_view = wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(image.view()),
        };
        let sampler = wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::Sampler(image.sampler()),
        };
        if caster {
            return frame
                .device()
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("skin caster mask"),
                    layout: &self.pipelines.mask,
                    entries: &[image_view, sampler],
                });
        }
        let shadow = shadow.unwrap_or_else(|| {
            self.neutral
                .get_or_init(|| GpuDirectionalShadow::neutral_lit(frame.device(), frame.queue()))
        });
        frame
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("skin surface"),
                layout: &self.pipelines.texture,
                entries: &[
                    image_view,
                    sampler,
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(shadow.depth_view()),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(shadow.compare_sampler()),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: shadow.params_buffer().as_entire_binding(),
                    },
                ],
            })
    }

    fn prepare<'a>(
        &'a self,
        frame: &RenderFrame<'_>,
        view: Matrix,
        items: &'a [Item<'a>],
        palettes: &[&[Matrix]],
        shadow: Option<&GpuDirectionalShadow>,
    ) -> Result<Prepared<'a>, MeshRenderError> {
        let palettes = self.slots.borrow_mut().upload(
            frame,
            &self.pipelines.palette,
            palettes,
            items.len(),
        )?;
        let mut matrices = [view; 3];
        let mut count = 1;
        if let Some(shadow) = shadow.filter(|_| items.iter().any(|item| item.cast)) {
            for i in 0..shadow.cascade_count() {
                matrices[count] = shadow.light_view_proj_cascade(i);
                count += 1;
            }
        }
        let views = self.views.write(frame, &matrices[..count])?;
        let uniforms = self.uniforms.write(
            frame,
            &items.iter().map(|item| item.uniform).collect::<Vec<_>>(),
        )?;
        let mut colors = Vec::new();
        let mut masks = Vec::new();
        let mut cache = HashMap::new();
        let mut bound = Vec::with_capacity(items.len());
        for item in items {
            let cutout = item.cast && item.uniform.alpha_cutoff > 0.0;
            let texture = item.geometry.texture().map(|image| {
                let index = *cache.entry(std::ptr::from_ref(image)).or_insert_with(|| {
                    let index = colors.len();
                    colors.push(self.texture_group(frame, image, shadow, false));
                    masks.push(None);
                    index
                });
                if cutout && masks[index].is_none() {
                    masks[index] = Some(self.texture_group(frame, image, None, true));
                }
                index
            });
            let pipeline = |phase| {
                self.pipelines
                    .get(frame.device(), texture.is_some(), item.faces, phase)
            };
            bound.push(Bound {
                color: pipeline(if item.blend {
                    Phase::Blend
                } else {
                    Phase::Opaque
                }),
                shadow: item.cast.then(|| {
                    pipeline(if cutout {
                        Phase::ShadowMask
                    } else {
                        Phase::Shadow
                    })
                }),
                texture,
            });
        }
        Ok(Prepared {
            items,
            views,
            uniforms,
            palettes,
            bound,
            colors,
            masks,
        })
    }
}

impl Prepared<'_> {
    pub fn stats(&self, instances: usize, cascades: u32) -> super::SkinnedSceneStats3d {
        super::SkinnedSceneStats3d {
            instances,
            palette_writes: self.palettes.writes,
            joint_matrices: self.palettes.matrices,
            palette_allocations: self.palettes.allocations,
            draw_calls: self.items.len(),
            shadow_draw_calls: self.items.iter().filter(|item| item.cast).count()
                * cascades as usize,
        }
    }

    pub fn shadows(
        &self,
        frame: &mut RenderFrame<'_>,
        shadow: &GpuDirectionalShadow,
        stats: &mut SceneDrawStats,
    ) {
        if !self.items.iter().any(|item| item.cast) {
            return;
        }
        stats.material_bind_group_creations += self.masks.iter().flatten().count() as u64;
        // Проход статических мешей уже очистил слои и записал свою глубину.
        for layer in 0..shadow.cascade_count() {
            frame.with_depth_only_pass(
                shadow.cascade_depth_view(layer),
                wgpu::LoadOp::Load,
                |pass| self.record(pass, 0..self.items.len(), layer as usize + 1, stats),
            );
        }
    }

    pub fn opaque(
        &self,
        frame: &mut RenderFrame<'_>,
        depth: DepthLoad,
        stats: &mut SceneDrawStats,
    ) -> usize {
        let end = self.items.partition_point(|item| !item.blend);
        stats.material_bind_group_creations += self.colors.len() as u64;
        self.color(frame, 0..end, depth, stats);
        end
    }

    pub fn distance(&self, index: usize) -> Option<f32> {
        self.items.get(index).map(|item| item.distance)
    }

    fn record(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        range: Range<usize>,
        view: usize,
        stats: &mut SceneDrawStats,
    ) {
        let (camera, offset) = self.views.binding(view);
        pass.set_bind_group(0, camera, &[offset]);
        for i in range {
            let item = &self.items[i];
            let pipeline = &self.bound[i];
            if view == 0 {
                pass.set_pipeline(pipeline.color);
            } else if let Some(shadow) = pipeline.shadow {
                pass.set_pipeline(shadow);
            } else {
                continue;
            }
            let (uniform, offset) = self.uniforms.binding(i);
            pass.set_bind_group(1, uniform, &[offset]);
            pass.set_bind_group(2, &self.palettes.groups[item.palette], &[]);
            if let Some(slot) = pipeline.texture
                && (view == 0 || item.uniform.alpha_cutoff > 0.0)
            {
                let material = if view == 0 {
                    &self.colors[slot]
                } else {
                    self.masks[slot].as_ref().expect("prepared shadow texture")
                };
                pass.set_bind_group(3, material, &[]);
            }
            let (vertices, indices, count) = item.geometry.buffers();
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..count, 0, 0..1);
            stats.primitive_draws += 1;
            stats.draw_calls += 1;
            stats.triangles += u64::from(count / 3);
        }
        stats.render_passes += 1;
    }

    pub fn color(
        &self,
        frame: &mut RenderFrame<'_>,
        range: Range<usize>,
        depth: DepthLoad,
        stats: &mut SceneDrawStats,
    ) {
        if range.is_empty() {
            return;
        }
        frame.with_surface_pass_with_depth(wgpu::LoadOp::Load, depth.operation(), |pass| {
            self.record(pass, range, 0, stats)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_cache_uses_values_only_within_the_same_submission() {
        let mut matrix = [[0.0; 16]];
        let slots = Slots {
            serial: Some(23),
            draws: MAX_SKIN_DRAWS_PER_FRAME,
            used: MAX_SKIN_PALETTES_PER_FRAME,
            last: matrix.to_vec(),
            ..Slots::default()
        };
        assert!(slots.reuses(23, &[&matrix]));
        assert!(!slots.reuses(24, &[&matrix]));
        matrix[0][12] = 2.0;
        assert!(!slots.reuses(23, &[&matrix]));
        assert!(slots.check(23, 0, 0).is_ok());
        assert!(slots.check(23, 1, 0).is_err());
        assert!(slots.check(23, 0, 1).is_err());
        assert!(
            slots
                .check(24, MAX_SKIN_DRAWS_PER_FRAME, MAX_SKIN_PALETTES_PER_FRAME)
                .is_ok()
        );
        assert!(slots.check(24, usize::MAX, 1).is_err());
    }

    #[test]
    fn factor_and_texture_share_the_wgsl_instance_prefix() {
        use std::mem::offset_of;
        assert_eq!(size_of::<Matrix>(), 64);
        assert_eq!(size_of::<TexturedSkinnedUniform>(), 160);
        assert_eq!(offset_of!(TexturedSkinnedUniform, color), 64);
        assert_eq!(
            offset_of!(TexturedSkinnedUniform, alpha_cutoff),
            size_of::<crate::MeshUniform>()
        );
        assert_eq!(offset_of!(TexturedSkinnedUniform, ambient), 96);
        assert_eq!(offset_of!(TexturedSkinnedUniform, cel), 144);
    }
}
