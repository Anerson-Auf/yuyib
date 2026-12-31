use super::{ColorLutError, CookedColorLut, HEADER, MAX_COLOR_LUT_VIEWS};
use crate::{RenderDeviceId, RenderFrame, RenderViewport};

/// Immutable per-device 3D texture and sampler. Cloning retains the existing
/// bindings, with no CPU copy of the table and no additional texture upload.
#[derive(Clone, Debug)]
pub struct GpuColorLut {
    device_id: RenderDeviceId,
    edge: u32,
    pub(crate) layout: wgpu::BindGroupLayout,
    pub(crate) bindings: wgpu::BindGroup,
}

impl GpuColorLut {
    /// Number of texels on each axis.
    #[must_use]
    pub const fn edge(&self) -> u32 {
        self.edge
    }

    /// Size of the single mip's texels, excluding driver alignment and metadata.
    #[must_use]
    pub const fn texture_bytes(&self) -> u32 {
        self.edge.pow(3) * 8
    }

    /// Renderer device that owns this cube.
    #[must_use]
    pub const fn device_id(&self) -> RenderDeviceId {
        self.device_id
    }

    pub(crate) fn upload(
        device_id: RenderDeviceId,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lut: &CookedColorLut,
    ) -> Result<Self, ColorLutError> {
        let edge = lut.edge();
        let size = texture_extent(edge, device.limits().max_texture_dimension_3d)?;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("yuyib colour LUT 3D"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &lut.as_bytes()[HEADER..],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(edge * 8),
                rows_per_image: Some(edge),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D3),
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("yuyib colour LUT trilinear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let layout = binding_layout(device);
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("yuyib colour LUT"),
            layout: &layout,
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
        Ok(Self {
            device_id,
            edge,
            layout,
            bindings,
        })
    }

    pub(crate) fn check_device(&self, device_id: RenderDeviceId) -> Result<(), ColorLutError> {
        if self.device_id == device_id {
            Ok(())
        } else {
            Err(ColorLutError::WrongDevice)
        }
    }
}

pub(super) fn texture_extent(edge: u32, limit: u32) -> Result<wgpu::Extent3d, ColorLutError> {
    if edge > limit {
        return Err(ColorLutError::DeviceLimit { edge, limit });
    }
    Ok(wgpu::Extent3d {
        width: edge,
        height: edge,
        depth_or_array_layers: edge,
    })
}

fn binding_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("yuyib colour LUT layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D3,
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
    })
}

pub(crate) struct ViewLut {
    pub(crate) viewport: RenderViewport,
    pub(crate) lut: Option<GpuColorLut>,
}

impl RenderFrame<'_> {
    /// Overrides the global LUT in this viewport for one frame. Pass `None` to
    /// bypass the LUT here. Later rectangles win in overlaps. Each reads the
    /// original scene. Use [`RenderFrame::add_bloom_view`] to isolate bloom.
    ///
    /// # Errors
    ///
    /// Rejects direct targets, detached render targets, foreign devices and more
    /// than [`MAX_COLOR_LUT_VIEWS`] overrides. Earlier overrides stay intact.
    pub fn set_view_color_lut(&mut self, lut: Option<&GpuColorLut>) -> Result<(), ColorLutError> {
        let views = self
            .frame_effects
            .as_deref_mut()
            .map(|effects| &mut effects.lut_views)
            .ok_or(ColorLutError::PostProcessDisabled)?;
        if let Some(lut) = lut {
            lut.check_device(self.device_id)?;
        }
        if views.len() >= MAX_COLOR_LUT_VIEWS {
            return Err(ColorLutError::TooManyViews);
        }
        views.push(ViewLut {
            viewport: self.viewport,
            lut: lut.cloned(),
        });
        Ok(())
    }
}
