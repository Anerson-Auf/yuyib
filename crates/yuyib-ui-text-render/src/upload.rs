//! Append-only CPU atlas changes and per-texture synchronization.

use std::{collections::VecDeque, mem, sync::Arc};

use super::{
    AtlasRegion, GlyphAtlas, GpuGlyphAtlas, TextGlyphRenderLimits, TextGlyphRenderer,
    TextGpuRenderError, validate_gpu_atlas, wgpu,
};

#[cfg(test)]
mod tests;

/// Maximum number of recent bitmap insertions available to a lagging texture.
pub const MAX_ATLAS_CHANGES: usize = 64;

/// Upload policy for [`TextGlyphRenderer::update_atlas_with_mode`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtlasUpdateMode {
    /// Skip a current texture, coalesce new bitmaps by shelf or replace a stale texture.
    Incremental,
    /// Send every pixel even when this texture is current.
    Full,
}

/// Work queued by one successful synchronization, including the initial upload.
/// Byte counts are RGBA8 texels written, including gaps inside a merged rectangle.
/// They exclude driver-specific staging alignment and draw geometry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtlasUpload {
    /// The resident texture already contains the exact snapshot.
    Unchanged,
    /// Initial upload or explicit full refresh.
    Full {
        /// RGBA8 bytes queued.
        bytes: usize,
    },
    /// One write per affected shelf.
    Partial {
        /// RGBA8 bytes queued.
        bytes: usize,
        /// Number of texture writes.
        writes: usize,
    },
    /// No retained path from this texture to the supplied snapshot. A new
    /// texture preserves earlier unsubmitted draws even if glyph UVs overlap.
    Replaced {
        /// RGBA8 bytes queued.
        bytes: usize,
    },
}

impl AtlasUpload {
    /// Total RGBA8 payload for this operation.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Unchanged => 0,
            Self::Full { bytes } | Self::Partial { bytes, .. } | Self::Replaced { bytes } => bytes,
        }
    }

    /// Calls to `Queue::write_texture` for this operation.
    #[must_use]
    pub const fn writes(self) -> usize {
        match self {
            Self::Unchanged => 0,
            Self::Full { .. } | Self::Replaced { .. } => 1,
            Self::Partial { writes, .. } => writes,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct AtlasChanges {
    revision: Arc<()>,
    recent: VecDeque<(Option<Arc<()>>, AtlasRegion)>,
}

impl AtlasChanges {
    pub(super) fn record(&mut self, region: AtlasRegion) {
        // Only a published snapshot or a CPU clone needs a distinct marker.
        // An Arc pins its identity without retaining older pixels or ancestors.
        let prior = Arc::get_mut(&mut self.revision)
            .is_none()
            .then(|| mem::take(&mut self.revision));
        if prior.is_none() && self.recent.is_empty() {
            return;
        }
        if self.recent.len() == MAX_ATLAS_CHANGES {
            self.recent.pop_front();
        }
        self.recent.push_back((prior, region));
    }

    fn since(&self, revision: &Arc<()>) -> Option<impl Iterator<Item = AtlasRegion> + '_> {
        let start = if Arc::ptr_eq(&self.revision, revision) {
            self.recent.len()
        } else {
            self.recent.iter().rposition(|(prior, _)| {
                prior.as_ref().is_some_and(|id| Arc::ptr_eq(id, revision))
            })?
        };
        let mut entries = self.recent.iter().skip(start).peekable();
        Some(std::iter::from_fn(move || {
            let (_, mut region) = *entries.next()?;
            // Shelf packing advances x monotonically and never returns to a
            // previous y. Keep a wrap separate to avoid copying two wide rows.
            while let Some((_, next)) = entries.next_if(|(_, next)| next.y == region.y) {
                region.width = next.x + next.width - region.x;
                region.height = region.height.max(next.height);
            }
            Some(region)
        }))
    }
}

impl GpuGlyphAtlas {
    /// The most recent successful upload or update, preserved on validation errors.
    /// A caller that skips synchronization altogether retains the previous result.
    #[must_use]
    pub const fn last_upload(&self) -> AtlasUpload {
        self.last_upload
    }
}

impl TextGlyphRenderer {
    /// Upload the complete atlas on the renderer's device, including for a
    /// custom WGPU pass without a [`yuyib_render::RenderFrame`].
    ///
    /// # Errors
    /// Returns an atlas limit, dimension or pitch error before issuing writes.
    pub fn create_atlas(
        &self,
        atlas: &GlyphAtlas,
        limits: TextGlyphRenderLimits,
    ) -> Result<GpuGlyphAtlas, TextGpuRenderError> {
        let pitch = validate_gpu_atlas(atlas, limits, &self.device)?;
        let size = atlas.size();
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("yuyib UI glyph RGBA8 atlas"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        write_region(&self.queue, &texture, atlas, pitch, full_region(atlas));
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("yuyib UI glyph atlas sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("yuyib UI glyph atlas bind group"),
            layout: &self.atlas_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Ok(GpuGlyphAtlas {
            size,
            texture,
            bind_group,
            owner: self.owner.clone(),
            revision: Arc::clone(&atlas.changes.revision),
            last_upload: AtlasUpload::Full {
                bytes: atlas.pixels.len(),
            },
        })
    }

    /// Synchronize a same-size texture on the renderer's queue.
    ///
    /// Incremental mode inspects at most [`MAX_ATLAS_CHANGES`] insertions since
    /// this texture's own snapshot. An unrelated source, a divergent branch or
    /// an older snapshot requires a full [`AtlasUpload::Replaced`] upload.
    /// Full mode writes the whole atlas even when there are no new glyphs.
    ///
    /// ```rust
    /// use yuyib_ui_text_render::{
    ///     AtlasUpdateMode, AtlasUpload, GlyphAtlas, TextGlyphRenderer, TextGpuRenderError,
    /// };
    ///
    /// fn refresh(renderer: &TextGlyphRenderer, cpu: &GlyphAtlas) -> Result<(), TextGpuRenderError> {
    ///     let limits = Default::default();
    ///     let mut gpu = renderer.create_atlas(cpu, limits)?;
    ///     let mode = AtlasUpdateMode::Incremental;
    ///     let upload = renderer.update_atlas_with_mode(&mut gpu, cpu, limits, mode)?;
    ///     assert_eq!(upload, AtlasUpload::Unchanged);
    ///     Ok(())
    /// }
    /// ```
    ///
    /// # Errors
    /// A device, dimension, pitch or budget mismatch leaves the previous
    /// texture, snapshot and statistics intact. The byte limit always applies
    /// to the complete atlas, including unchanged and incremental updates.
    pub fn update_atlas_with_mode(
        &self,
        gpu: &mut GpuGlyphAtlas,
        atlas: &GlyphAtlas,
        limits: TextGlyphRenderLimits,
        mode: AtlasUpdateMode,
    ) -> Result<AtlasUpload, TextGpuRenderError> {
        self.owner.check(&gpu.owner)?;
        let pitch = validate_gpu_atlas(atlas, limits, &self.device)?;
        if gpu.size != atlas.size() {
            return Err(TextGpuRenderError::AtlasSizeChanged {
                gpu: gpu.size,
                cpu: atlas.size(),
            });
        }
        let Some(changes) = atlas.changes.since(&gpu.revision) else {
            // Queue writes run before already recorded passes on submission.
            // Overwriting unrelated UVs in place would corrupt those draws.
            *gpu = self.create_atlas(atlas, limits)?;
            gpu.last_upload = AtlasUpload::Replaced {
                bytes: atlas.pixels.len(),
            };
            return Ok(gpu.last_upload);
        };
        let result = if mode == AtlasUpdateMode::Full {
            write_region(&self.queue, &gpu.texture, atlas, pitch, full_region(atlas));
            AtlasUpload::Full {
                bytes: atlas.pixels.len(),
            }
        } else {
            let mut bytes = 0;
            let mut writes = 0;
            for region in changes {
                write_region(&self.queue, &gpu.texture, atlas, pitch, region);
                bytes += region.width as usize * region.height as usize * 4;
                writes += 1;
            }
            if writes == 0 {
                gpu.last_upload = AtlasUpload::Unchanged;
                return Ok(gpu.last_upload);
            }
            AtlasUpload::Partial { bytes, writes }
        };
        gpu.revision = Arc::clone(&atlas.changes.revision);
        gpu.last_upload = result;
        Ok(result)
    }
}

fn full_region(atlas: &GlyphAtlas) -> AtlasRegion {
    AtlasRegion {
        x: 0,
        y: 0,
        width: atlas.config.width,
        height: atlas.config.height,
    }
}

fn write_region(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    atlas: &GlyphAtlas,
    pitch: u32,
    region: AtlasRegion,
) {
    // All regions come from validated, successful shelf allocations. Borrow
    // the original rows. WGPU copies only the indicated extent at this pitch.
    let first = region.y as usize * pitch as usize + region.x as usize * 4;
    let end = first + (region.height - 1) as usize * pitch as usize + region.width as usize * 4;
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: region.x,
                y: region.y,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        &atlas.pixels[first..end],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(pitch),
            rows_per_image: Some(region.height),
        },
        wgpu::Extent3d {
            width: region.width,
            height: region.height,
            depth_or_array_layers: 1,
        },
    );
}
