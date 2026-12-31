//! Stable instance data for all passes recorded before one GPU submission.

use super::{
    MeshRenderError, RenderFrame, aligned_uniform_stride, dynamic_uniform_bind_group,
    uniform_buffer, wgpu,
};
use std::cell::{Cell, Ref, RefCell};

const MAX_DRAWS: usize = 65_536;

struct Page {
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
}

pub(super) struct DrawUniforms<T> {
    item: std::marker::PhantomData<fn() -> T>,
    layout: wgpu::BindGroupLayout,
    stride: u64,
    per_page: usize,
    pages: RefCell<Vec<Page>>,
    cursor: Cell<(Option<u64>, usize)>,
}

pub(super) struct Batch<'a> {
    pages: Ref<'a, Vec<Page>>,
    stride: u64,
    per_page: usize,
    start: usize,
}

impl Batch<'_> {
    pub(super) fn binding(&self, index: usize) -> (&wgpu::BindGroup, u32) {
        let slot = self.start + index;
        let offset = (slot % self.per_page) as u64 * self.stride;
        (
            &self.pages[slot / self.per_page].group,
            u32::try_from(offset).expect("one uniform page fits the dynamic offset range"),
        )
    }
}

impl<T: bytemuck::Pod> DrawUniforms<T> {
    pub(super) fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        capacity: usize,
    ) -> Self {
        let stride = aligned_uniform_stride(
            device.limits().min_uniform_buffer_offset_alignment,
            size_of::<T>() as u64,
        );
        let ring = Self {
            item: std::marker::PhantomData,
            layout: layout.clone(),
            stride,
            per_page: capacity.clamp(1, MAX_DRAWS),
            pages: RefCell::new(Vec::new()),
            cursor: Cell::new((None, 0)),
        };
        ring.add_page(device);
        ring
    }

    fn add_page(&self, device: &wgpu::Device) {
        let buffer = uniform_buffer(
            device,
            "yuyib mesh draws",
            self.stride * self.per_page as u64,
        );
        let group = dynamic_uniform_bind_group(
            device,
            "yuyib mesh draws",
            &self.layout,
            &buffer,
            size_of::<T>() as u64,
        );
        self.pages.borrow_mut().push(Page { buffer, group });
    }

    // Queue writes run before the recorded passes. Reusing an offset within
    // this frame would replace every earlier model at that offset.
    pub(super) fn write(
        &self,
        frame: &RenderFrame<'_>,
        uniforms: &[T],
    ) -> Result<Batch<'_>, MeshRenderError> {
        let (previous, next) = self.cursor.get();
        let serial = Some(frame.frame_serial());
        let start = if previous == serial { next } else { 0 };
        let end = start.saturating_add(uniforms.len());
        if end > MAX_DRAWS {
            return Err(MeshRenderError::UniformRingFull {
                uniform: "mesh draw",
                capacity: MAX_DRAWS,
            });
        }
        let needed = end.div_ceil(self.per_page);
        let initialized = self.pages.borrow().len();
        for _ in initialized..needed {
            self.add_page(frame.device());
        }
        self.cursor.set((serial, end));
        let pages = self.pages.borrow();
        for (slot, uniform) in (start..end).zip(uniforms) {
            let page = &pages[slot / self.per_page];
            let offset = (slot % self.per_page) as u64 * self.stride;
            frame
                .queue()
                .write_buffer(&page.buffer, offset, bytemuck::bytes_of(uniform));
        }
        Ok(Batch {
            pages,
            start,
            stride: self.stride,
            per_page: self.per_page,
        })
    }

    // The existing shadow API is infallible. Beyond the resident budget,
    // record one temporary page instead of overwriting an in-flight batch.
    // Return true only if that temporary page was allocated.
    pub(super) fn record_page(
        &self,
        frame: &mut RenderFrame<'_>,
        uniforms: &[T],
        record: impl FnOnce(&mut RenderFrame<'_>, &Batch<'_>),
    ) -> bool {
        debug_assert!(uniforms.len() <= self.per_page);
        if let Ok(batch) = self.write(frame, uniforms) {
            record(frame, &batch);
            return false;
        }
        let overflow = Self::new(frame.device(), &self.layout, self.per_page);
        let batch = overflow
            .write(frame, uniforms)
            .expect("a single page fits a fresh uniform ring");
        record(frame, &batch);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Camera3d, DepthLoad, LitMaterial3d, LitMeshInstance3d, TexturedLitBatchDraw,
        TexturedLitMaterial3d, TexturedLitMeshRenderer3d,
    };
    use yuyib_2d::{Texture, TextureSize};
    use yuyib_assets::Assets;
    use yuyib_model::MeshPrimitive;
    use yuyib_render::{ClearColor, OffscreenRenderer};
    use yuyib_render_texture::{TextureCache, TextureSampler};

    #[test]
    #[ignore = "requires a Vulkan or DX12 adapter"]
    fn textured_lambert_single_then_batch_retains_all_colors_and_reuses_pages() {
        let mut target = OffscreenRenderer::new(192, 96).unwrap();
        let texture = Texture::new(TextureSize::new(1, 1).unwrap());
        let mut textures = Assets::new();
        let handle = textures.insert(texture.clone());
        let mut cache = TextureCache::new();
        let mut renderer = None;
        let cube = MeshPrimitive::cube(0.39).unwrap();
        let uv = vec![[0.0, 0.0]; cube.positions().len()];
        let cube = cube.with_tex_coords_0(uv).unwrap();
        for _ in 0..3 {
            let frame = target
                .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                    let r = renderer.get_or_insert_with(|| {
                        TexturedLitMeshRenderer3d::new_for_frame_with_batch_capacity(frame, 2)
                    });
                    let mesh = r.upload_mesh_for_frame(frame, &cube).unwrap();
                    cache
                        .upsert_rgba8_for_frame(
                            frame,
                            handle,
                            &texture,
                            &[255; 4],
                            TextureSampler::default(),
                        )
                        .unwrap();
                    let white = cache.get(handle).unwrap();
                    let binding = r.upload_material_for_frame(frame, white);
                    let instance = |x, color| {
                        let mut instance = LitMeshInstance3d::default();
                        instance.model_matrix[12] = x;
                        instance.material = LitMaterial3d::new(color);
                        instance
                    };
                    let red = [1.0, 0.0, 0.0, 1.0];
                    r.draw(
                        frame,
                        Camera3d::default(),
                        &mesh,
                        instance(-1.0, red),
                        TexturedLitMaterial3d::new(white, red),
                    )
                    .unwrap();
                    let batch = [
                        TexturedLitBatchDraw::new(
                            &mesh,
                            instance(0.0, [0.0, 1.0, 0.0, 1.0]),
                            &binding,
                            false,
                        ),
                        TexturedLitBatchDraw::new(
                            &mesh,
                            instance(1.0, [0.0, 0.0, 1.0, 1.0]),
                            &binding,
                            false,
                        ),
                    ];
                    r.draw_batch_with_depth_load(
                        frame,
                        Camera3d::default(),
                        &batch,
                        DepthLoad::Load,
                    )
                    .unwrap();
                    assert_eq!(r.draw_uniforms.pages.borrow().len(), 2);
                    assert_eq!(
                        r.draw_uniforms.cursor.get(),
                        (Some(frame.frame_serial()), 3)
                    );
                    r.draw_uniforms
                        .cursor
                        .set((Some(frame.frame_serial()), MAX_DRAWS));
                    assert!(matches!(
                        r.draw_batch_with_depth_load(
                            frame,
                            Camera3d::default(),
                            &batch,
                            DepthLoad::Load
                        ),
                        Err(crate::TexturedLitMeshRenderError::Mesh(
                            MeshRenderError::UniformRingFull { .. }
                        ))
                    ));
                })
                .unwrap();
            for (channel, x) in [68, 96, 124].into_iter().enumerate() {
                let start = 4 * (192 * 48 + x);
                let pixel = &frame.pixels()[start..start + 3];
                assert!(pixel[channel] > 4, "channel {channel}, pixel {pixel:?}");
                assert_eq!(pixel.iter().filter(|&&c| c > 0).count(), 1);
            }
        }
    }
}
