//! Headless offscreen GPU targets for smoke capture and reference screenshots.
//!
//! Presentation swapchains are not a portable `COPY_SRC` source. This helper
//! owns an ordinary colour texture (`RENDER_ATTACHMENT | COPY_SRC`) plus the
//! same depth format as [`crate::Renderer`], records passes through
//! [`crate::RenderFrame`], then exposes [`Self::capture_rgba8`].
//!
//! The default path captures the direct colour target. Enabling HDR uses the
//! same colour resolve as the presentation surface, into a linear RGBA8 output.

use std::{collections::HashMap, error::Error, fmt, sync::Arc};

use wgpu::{
    Backends, CommandEncoderDescriptor, Device, DownlevelFlags, Extent3d, Instance,
    InstanceDescriptor, LoadOp, Queue, TextureDescriptor, TextureDimension, TextureFormat,
    TextureUsages, TextureView, TextureViewDescriptor,
};

use crate::{
    ClearColor, ColorLutError, ColorPostProcess, CookedColorLut, DepthAttachment, GpuColorLut,
    GpuFrameTiming, GpuTimingError, GpuTimingMode, GpuTimingStats,
    MAX_CACHED_VIEWPORT_DEPTH_ATTACHMENTS, RenderDeviceId, RenderFrame, RenderViewport,
    TextureReadbackError, TextureReadbackFormat, post_process::PostProcessState,
    read_texture_rgba8, timing,
};

/// Default offscreen colour format for smoke / golden captures.
pub const OFFSCREEN_COLOR_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// Hard ceiling keeps accidental huge captures from allocating multi-GB textures.
pub const MAX_OFFSCREEN_DIMENSION: u32 = 8192;

/// Restricts offscreen adapter selection for reproducible measurements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OffscreenBackend {
    /// Keep the renderer's default high-performance adapter selection.
    #[default]
    Automatic,
    /// Require DirectX 12.
    Dx12,
    /// Require Vulkan.
    Vulkan,
}

/// Headless device + offscreen colour/depth attachments.
pub struct OffscreenRenderer {
    device: Device,
    device_id: RenderDeviceId,
    queue: Queue,
    width: u32,
    height: u32,
    color: wgpu::Texture,
    color_view: TextureView,
    post_process: PostProcessState,
    depth: DepthAttachment,
    viewport_depths: HashMap<RenderViewport, Arc<DepthAttachment>>,
    anisotropic_filtering_supported: bool,
    gpu_timings: timing::GpuTimer,
    frame_serial: u64,
}

/// Tightly packed RGBA8 pixels captured from an [`OffscreenRenderer`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapturedFrameRgba8 {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl CapturedFrameRgba8 {
    /// Capture width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Capture height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Row-major RGBA8 bytes (`width * height * 4`).
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Consumes the capture and returns ownership of the pixel buffer.
    #[must_use]
    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }
}

impl OffscreenRenderer {
    /// Creates a headless GPU device and offscreen colour/depth targets.
    ///
    /// # Errors
    ///
    /// Returns [`OffscreenRendererInitError`] for zero/oversized dimensions or
    /// adapter/device acquisition failures.
    pub fn new(width: u32, height: u32) -> Result<Self, OffscreenRendererInitError> {
        pollster::block_on(Self::new_async(width, height))
    }

    /// Async counterpart of [`Self::new`].
    ///
    /// # Errors
    ///
    /// Same failures as [`Self::new`].
    pub async fn new_async(width: u32, height: u32) -> Result<Self, OffscreenRendererInitError> {
        Self::new_async_with_gpu_timings(width, height, GpuTimingMode::Disabled).await
    }

    /// Creates an offscreen target with optional timestamp queries on the same
    /// device. Check [`Self::gpu_timing_stats`] for the actual support status.
    ///
    /// # Errors
    ///
    /// Same baseline target and device failures as [`Self::new`].
    pub fn new_with_gpu_timings(
        width: u32,
        height: u32,
        mode: GpuTimingMode,
    ) -> Result<Self, OffscreenRendererInitError> {
        pollster::block_on(Self::new_async_with_gpu_timings(width, height, mode))
    }

    /// Async counterpart of [`Self::new_with_gpu_timings`].
    ///
    /// # Errors
    ///
    /// Same failures as [`Self::new_with_gpu_timings`].
    pub async fn new_async_with_gpu_timings(
        width: u32,
        height: u32,
        mode: GpuTimingMode,
    ) -> Result<Self, OffscreenRendererInitError> {
        Self::new_async_with_backend(width, height, mode, OffscreenBackend::Automatic).await
    }

    /// Pins the backend for comparisons while using the same frame and readback path.
    ///
    /// # Errors
    ///
    /// Returns [`OffscreenRendererInitError`] for invalid dimensions or an
    /// unavailable device. A pinned backend never falls back to another backend.
    pub async fn new_async_with_backend(
        width: u32,
        height: u32,
        mode: GpuTimingMode,
        backend: OffscreenBackend,
    ) -> Result<Self, OffscreenRendererInitError> {
        validate_dimensions(width, height)?;
        let mut instance_descriptor = InstanceDescriptor::new_without_display_handle();
        instance_descriptor.backends = match backend {
            OffscreenBackend::Automatic => Backends::DX12 | Backends::VULKAN,
            OffscreenBackend::Dx12 => Backends::DX12,
            OffscreenBackend::Vulkan => Backends::VULKAN,
        };
        let instance = Instance::new(instance_descriptor);
        let (adapter, device, queue, gpu_timings) = timing::request_device(
            &instance,
            None,
            "yuyib offscreen device",
            mode,
            OffscreenRendererInitError::RequestAdapter,
            OffscreenRendererInitError::RequestDevice,
        )
        .await?;
        let anisotropic_filtering_supported = adapter
            .get_downlevel_capabilities()
            .flags
            .contains(DownlevelFlags::ANISOTROPIC_FILTERING);
        let (color, color_view) = create_color_target(&device, width, height);
        let depth = DepthAttachment::new(&device, width, height);
        Ok(Self {
            device,
            device_id: RenderDeviceId::allocate(),
            queue,
            width,
            height,
            color,
            color_view,
            post_process: PostProcessState::default(),
            depth,
            viewport_depths: HashMap::new(),
            anisotropic_filtering_supported,
            gpu_timings,
            frame_serial: 0,
        })
    }

    /// Timing support, occupied slots and dropped samples. Existing constructors
    /// return [`crate::GpuTimingStatus::Disabled`].
    #[must_use]
    pub fn gpu_timing_stats(&self) -> GpuTimingStats {
        self.gpu_timings.stats()
    }

    /// Consumes the oldest completed sample without waiting for the GPU.
    /// Call regularly even after a reset to retire outstanding readbacks.
    /// `None` means nothing is ready or timing is inactive.
    ///
    /// # Errors
    ///
    /// An invalid counter pair drops only that sample. Poll or mapping failures
    /// disable further queries and leave the renderer's ordinary path available.
    pub fn poll_gpu_timing(&mut self) -> Result<Option<GpuFrameTiming>, GpuTimingError> {
        self.gpu_timings.poll(&self.device, self.device_id)
    }

    /// Clears counters and discards all pending results without blocking.
    /// Pending slots remain occupied until the mapping callbacks complete.
    pub fn reset_gpu_timings(&mut self) {
        self.gpu_timings.reset();
    }

    /// Replaces the targets on the existing device, retaining frame serials.
    /// A size change discards results for the old dimensions.
    ///
    /// # Errors
    ///
    /// Invalid dimensions leave the current targets and samples unchanged.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), OffscreenRendererInitError> {
        validate_dimensions(width, height)?;
        if self.size() == [width, height] {
            return Ok(());
        }
        let (color, color_view) = create_color_target(&self.device, width, height);
        let depth = DepthAttachment::new(&self.device, width, height);
        self.width = width;
        self.height = height;
        self.color = color;
        self.color_view = color_view;
        self.depth = depth;
        self.post_process.invalidate_targets();
        self.viewport_depths.clear();
        self.gpu_timings.reset();
        Ok(())
    }

    /// Physical capture size in pixels.
    #[must_use]
    pub const fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    /// Final capture format. Use [`Self::color_target_format`] for scene pipelines.
    #[must_use]
    pub const fn color_format(&self) -> TextureFormat {
        OFFSCREEN_COLOR_FORMAT
    }

    /// Scene pipeline format. HDR rendering targets [`crate::HDR_SCENE_FORMAT`].
    #[must_use]
    pub const fn color_target_format(&self) -> TextureFormat {
        self.post_process.target_format(OFFSCREEN_COLOR_FORMAT)
    }

    /// Enables the presentation renderer's HDR chain. The default is direct RGBA8.
    /// Set this before creating pipelines. Disabling it also clears the selected LUT.
    pub fn set_color_post_process(&mut self, config: Option<ColorPostProcess>) {
        self.post_process.configure(config);
    }

    /// Current HDR presentation policy.
    #[must_use]
    pub const fn color_post_process(&self) -> Option<ColorPostProcess> {
        self.post_process.config
    }

    /// Uploads one validated 3D cube. The returned handle survives resize and
    /// post-process changes. Keep it to switch looks without resending texels.
    ///
    /// # Errors
    ///
    /// Returns [`ColorLutError::DeviceLimit`] if the cube exceeds device limits.
    pub fn upload_color_lut(&self, lut: &CookedColorLut) -> Result<GpuColorLut, ColorLutError> {
        GpuColorLut::upload(self.device_id, &self.device, &self.queue, lut)
    }

    /// Selects the global LUT after parametric grading and before FXAA.
    /// Passing `None` or disabling post-processing clears the selection.
    ///
    /// # Errors
    ///
    /// A foreign handle or disabled post-processing rejects a new look without
    /// changing the current selection.
    pub fn set_color_lut(&mut self, lut: Option<&GpuColorLut>) -> Result<(), ColorLutError> {
        self.post_process.set_lut(self.device_id, lut)
    }

    /// Depth format paired with this offscreen target.
    #[must_use]
    pub const fn depth_format(&self) -> TextureFormat {
        DepthAttachment::FORMAT
    }

    /// Borrow-only access to the headless device and queue.
    pub fn with_raw_gpu<Result>(
        &self,
        operation: impl FnOnce(&Device, &Queue) -> Result,
    ) -> Result {
        operation(&self.device, &self.queue)
    }

    /// Clears the offscreen target, records passes, and submits the commands.
    ///
    /// Does not present anything. Call [`Self::capture_rgba8`] afterwards (or
    /// use [`Self::render_and_capture_rgba8`]).
    ///
    /// # Panics
    ///
    /// Panics if the frame serial would exceed `u64::MAX`.
    pub fn render_frame(&mut self, clear: ClearColor, record: impl FnOnce(&mut RenderFrame<'_>)) {
        self.frame_serial = self
            .frame_serial
            .checked_add(1)
            .expect("offscreen frame serial exhausted u64");
        let mut encoder = self
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("yuyib offscreen frame"),
            });
        let format = self.color_target_format();
        let (surface_view, color_lut_views) = self.post_process.prepare(
            &self.device,
            &self.queue,
            [self.width, self.height],
            OFFSCREEN_COLOR_FORMAT,
            &self.color_view,
        );
        let mut timing =
            self.gpu_timings
                .begin(&mut encoder, self.frame_serial, [self.width, self.height]);
        {
            let mut frame = RenderFrame {
                device: &self.device,
                device_id: self.device_id,
                queue: &self.queue,
                encoder: &mut encoder,
                timing: timing.slot.as_deref_mut(),
                color_lut_views,
                surface_view,
                width: self.width,
                height: self.height,
                viewport: RenderViewport::full([self.width, self.height]),
                format,
                depth_view: &self.depth.view,
                viewport_depths: &mut self.viewport_depths,
                anisotropic_filtering_supported: self.anisotropic_filtering_supported,
                frame_serial: self.frame_serial,
            };
            frame.with_surface_pass(LoadOp::Clear(clear.into()), |_| {});
            record(&mut frame);
        }
        self.post_process
            .resolve(&mut encoder, &self.device, &self.color_view);
        if self.viewport_depths.len() > MAX_CACHED_VIEWPORT_DEPTH_ATTACHMENTS {
            self.viewport_depths.clear();
        }
        timing.submit(encoder, &self.queue);
    }

    /// Copies the current offscreen colour target into tightly packed RGBA8.
    ///
    /// # Errors
    ///
    /// Returns [`TextureReadbackError`] when the GPU map fails.
    pub fn capture_rgba8(&self) -> Result<CapturedFrameRgba8, TextureReadbackError> {
        let pixels = read_texture_rgba8(
            &self.device,
            &self.queue,
            &self.color,
            self.width,
            self.height,
            TextureReadbackFormat::Rgba8,
        )?;
        Ok(CapturedFrameRgba8 {
            width: self.width,
            height: self.height,
            pixels,
        })
    }

    /// Records one frame and immediately captures RGBA8 pixels.
    ///
    /// # Errors
    ///
    /// Returns [`TextureReadbackError`] from [`Self::capture_rgba8`].
    pub fn render_and_capture_rgba8(
        &mut self,
        clear: ClearColor,
        record: impl FnOnce(&mut RenderFrame<'_>),
    ) -> Result<CapturedFrameRgba8, TextureReadbackError> {
        self.render_frame(clear, record);
        self.capture_rgba8()
    }
}

fn validate_dimensions(width: u32, height: u32) -> Result<(), OffscreenRendererInitError> {
    if width == 0 || height == 0 {
        return Err(OffscreenRendererInitError::EmptyDimensions { width, height });
    }
    if width > MAX_OFFSCREEN_DIMENSION || height > MAX_OFFSCREEN_DIMENSION {
        return Err(OffscreenRendererInitError::DimensionsExceeded {
            width,
            height,
            maximum: MAX_OFFSCREEN_DIMENSION,
        });
    }
    Ok(())
}

fn create_color_target(device: &Device, width: u32, height: u32) -> (wgpu::Texture, TextureView) {
    let color = device.create_texture(&TextureDescriptor {
        label: Some("yuyib offscreen color"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: OFFSCREEN_COLOR_FORMAT,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let color_view = color.create_view(&TextureViewDescriptor::default());
    (color, color_view)
}

/// Failure while creating a headless [`OffscreenRenderer`].
#[derive(Debug)]
pub enum OffscreenRendererInitError {
    /// Width or height was zero.
    EmptyDimensions {
        /// Requested width.
        width: u32,
        /// Requested height.
        height: u32,
    },
    /// A dimension exceeded [`MAX_OFFSCREEN_DIMENSION`].
    DimensionsExceeded {
        /// Requested width.
        width: u32,
        /// Requested height.
        height: u32,
        /// Configured maximum.
        maximum: u32,
    },
    /// No compatible GPU adapter was available.
    RequestAdapter(wgpu::RequestAdapterError),
    /// The adapter rejected device creation.
    RequestDevice(wgpu::RequestDeviceError),
}

impl fmt::Display for OffscreenRendererInitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyDimensions { width, height } => write!(
                formatter,
                "cannot create offscreen renderer with empty dimensions {width}x{height}"
            ),
            Self::DimensionsExceeded {
                width,
                height,
                maximum,
            } => write!(
                formatter,
                "offscreen dimensions {width}x{height} exceed limit {maximum}"
            ),
            Self::RequestAdapter(error) => {
                write!(
                    formatter,
                    "could not acquire offscreen GPU adapter: {error}"
                )
            }
            Self::RequestDevice(error) => {
                write!(formatter, "could not create offscreen GPU device: {error}")
            }
        }
    }
}

impl Error for OffscreenRendererInitError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::RequestAdapter(error) => Some(error),
            Self::RequestDevice(error) => Some(error),
            Self::EmptyDimensions { .. } | Self::DimensionsExceeded { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_OFFSCREEN_DIMENSION, OffscreenRenderer, OffscreenRendererInitError};

    #[test]
    fn rejects_empty_and_oversized_dimensions() {
        assert!(matches!(
            OffscreenRenderer::new(0, 16),
            Err(OffscreenRendererInitError::EmptyDimensions { .. })
        ));
        assert!(matches!(
            OffscreenRenderer::new(MAX_OFFSCREEN_DIMENSION + 1, 16),
            Err(OffscreenRendererInitError::DimensionsExceeded { .. })
        ));
    }
}
