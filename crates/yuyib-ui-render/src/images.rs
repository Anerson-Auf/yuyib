//! CPU icon registry and per-renderer texture residency.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt,
    rc::Rc,
    sync::{Arc, Weak},
};

use super::{RenderFrame, UiImageId, UiRenderError, wgpu};
use yuyib_ui::{Rect, Size};

mod updates;
use updates::{History, Region};

/// Limits for decoded, tightly packed RGBA8 images. The resident byte limit
/// counts texels, not backend allocation padding or in-flight command buffers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiImageLimits {
    /// Largest width or height. The GPU device limit also applies.
    pub max_dimension: u32,
    /// Number of distinct keys, including icons not currently visible.
    pub max_textures: usize,
    /// Combined pixel storage of all registered images.
    pub max_bytes: usize,
    /// Maximum image publications by this renderer in one frame. A partial
    /// publication uses at most eight queue writes, all charged to the byte limit.
    pub max_uploads_per_frame: usize,
    /// Maximum bytes transferred by this renderer in one frame.
    pub max_upload_bytes_per_frame: usize,
}

impl Default for UiImageLimits {
    fn default() -> Self {
        Self {
            max_dimension: 4096,
            max_textures: 256,
            max_bytes: 64 * 1024 * 1024,
            max_uploads_per_frame: 64,
            max_upload_bytes_per_frame: 16 * 1024 * 1024,
        }
    }
}

/// Straight-alpha RGBA8 sampling. Nearest and unorm are the defaults, matching
/// the numeric colour channels of retained UI fills. Use sRGB for sRGB assets.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UiImageOptions {
    /// Decode RGB from sRGB to linear on sampling. Alpha is always linear.
    pub srgb: bool,
    /// Bilinear instead of nearest sampling. Edges clamp to the last texel.
    pub linear_filter: bool,
}

/// Invalid image input or a bounded publication failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiImageError {
    /// An image visible in the current pass has no CPU source.
    Missing(UiImageId),
    /// An empty rectangle or a patch crossing a source edge.
    InvalidRegion {
        /// Rejected image.
        id: UiImageId,
        /// Destination in image pixels.
        bounds: Rect,
        /// Size of the registered image.
        size: Size,
    },
    /// An empty, oversized or unrepresentable RGBA8 image.
    InvalidSize {
        /// Rejected image.
        id: UiImageId,
        /// Requested dimensions.
        size: Size,
        /// Configured or device dimension limit.
        limit: u32,
    },
    /// The input must contain four bytes per pixel with no row padding.
    InvalidLength {
        /// Rejected image.
        id: UiImageId,
        /// Required byte count.
        expected: usize,
        /// Supplied byte count.
        actual: usize,
    },
    /// The registry cannot accommodate another key.
    TextureLimit {
        /// Maximum registered images.
        limit: usize,
    },
    /// The replacement would exceed the total resident byte budget.
    ByteLimit {
        /// Maximum resident RGBA8 bytes.
        limit: usize,
    },
    /// The upload would exceed this frame's count or byte budget.
    UploadLimit {
        /// Requested cumulative uploads.
        uploads: usize,
        /// Requested cumulative bytes.
        bytes: usize,
        /// Available budgets for this frame.
        limits: UiImageLimits,
    },
}

impl fmt::Display for UiImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(id) => write!(f, "missing visible UI image {id}"),
            Self::InvalidRegion { id, bounds, size } => write!(
                f,
                "invalid patch {bounds:?} for {id} ({}x{})",
                size.width, size.height
            ),
            Self::InvalidSize { id, size, limit } => write!(
                f,
                "invalid dimensions {}x{} for {id}, maximum {limit}",
                size.width, size.height
            ),
            Self::InvalidLength {
                id,
                expected,
                actual,
            } => write!(f, "{id} requires {expected} RGBA8 bytes, received {actual}"),
            Self::TextureLimit { limit } => write!(f, "UI image registry limit is {limit} keys"),
            Self::ByteLimit { limit } => write!(f, "UI image registry limit is {limit} bytes"),
            Self::UploadLimit {
                uploads,
                bytes,
                limits,
            } => write!(
                f,
                "UI frame needs {uploads} uploads and {bytes} bytes, limits are {} and {}",
                limits.max_uploads_per_frame, limits.max_upload_bytes_per_frame
            ),
        }
    }
}

impl Error for UiImageError {}

#[derive(Clone)]
struct Source {
    size: Size,
    pixels: Box<[u8]>,
    options: UiImageOptions,
    identity: Arc<()>,
    history: History,
}

#[derive(Default)]
struct Catalog {
    entries: BTreeMap<UiImageId, Arc<Source>>,
    bytes: usize,
}

/// Shared UI-thread handle to bounded, already decoded images.
///
/// Clones address the same registry. A response callback can replace an icon
/// without mutating the tree. Request a redraw after external changes. No
/// filesystem access, decoding or GPU work happens during registration.
#[derive(Clone, Default)]
pub struct UiImages {
    limits: UiImageLimits,
    sources: Rc<RefCell<Catalog>>,
}

impl UiImages {
    /// Creates an empty registry with explicit publication budgets.
    #[must_use]
    pub fn new(limits: UiImageLimits) -> Self {
        Self {
            limits,
            sources: Rc::default(),
        }
    }

    /// The immutable limits of this registry.
    #[must_use]
    pub const fn limits(&self) -> UiImageLimits {
        self.limits
    }

    /// Number of registered keys.
    #[must_use]
    pub fn len(&self) -> usize {
        self.sources.borrow().entries.len()
    }

    /// Whether there are no registered keys.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Total registered RGBA8 bytes.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.sources.borrow().bytes
    }

    /// Registers or replaces one top-to-bottom RGBA8 image, retaining its
    /// previous value on failure. Identical pixels and options are a no-op.
    ///
    /// # Errors
    ///
    /// Rejects invalid dimensions, byte counts and registry limits before copying.
    pub fn insert_rgba8(
        &self,
        id: UiImageId,
        size: Size,
        pixels: &[u8],
    ) -> Result<(), UiImageError> {
        self.insert_rgba8_with_options(id, size, pixels, UiImageOptions::default())
    }

    /// Registers an image with explicit transfer function and filtering.
    ///
    /// # Errors
    ///
    /// Returns the same validation errors as [`Self::insert_rgba8`].
    pub fn insert_rgba8_with_options(
        &self,
        id: UiImageId,
        size: Size,
        pixels: &[u8],
        options: UiImageOptions,
    ) -> Result<(), UiImageError> {
        let limit = self.limits.max_dimension;
        let invalid = UiImageError::InvalidSize { id, size, limit };
        if size.width == 0 || size.height == 0 || size.width.max(size.height) > limit {
            return Err(invalid);
        }
        let expected = size
            .width
            .checked_mul(4)
            .and_then(|pitch| (pitch as usize).checked_mul(size.height as usize))
            .filter(|&bytes| bytes <= isize::MAX as usize)
            .ok_or(invalid)?;
        if pixels.len() != expected {
            return Err(UiImageError::InvalidLength {
                id,
                expected,
                actual: pixels.len(),
            });
        }
        let mut sources = self.sources.borrow_mut();
        let old = sources.entries.get(&id);
        if old.is_none() && sources.entries.len() >= self.limits.max_textures {
            return Err(UiImageError::TextureLimit {
                limit: self.limits.max_textures,
            });
        }
        if old
            .is_some_and(|s| s.size == size && s.options == options && s.pixels.as_ref() == pixels)
        {
            return Ok(());
        }
        let limit = self.limits.max_bytes;
        let bytes = (sources.bytes - old.map_or(0, |s| s.pixels.len()))
            .checked_add(expected)
            .filter(|&n| n <= limit)
            .ok_or(UiImageError::ByteLimit { limit })?;
        sources.entries.insert(
            id,
            Arc::new(Source {
                size,
                pixels: pixels.into(),
                options,
                identity: Arc::new(()),
                history: History::default(),
            }),
        );
        sources.bytes = bytes;
        Ok(())
    }

    /// Removes a source. The next textured draw retires its cached binding.
    pub fn remove(&self, id: UiImageId) -> bool {
        let mut sources = self.sources.borrow_mut();
        let Some(old) = sources.entries.remove(&id) else {
            return false;
        };
        sources.bytes -= old.pixels.len();
        true
    }

    /// Drops all CPU sources for this registry and its clones.
    pub fn clear(&self) {
        *self.sources.borrow_mut() = Catalog::default();
    }
}

struct Resident {
    source: Weak<()>,
    revision: u64,
    used_frame: u64,
    texture: wgpu::Texture,
    binding: wgpu::BindGroup,
}

impl Resident {
    fn matches(&self, source: &Source) -> bool {
        self.source.ptr_eq(&Arc::downgrade(&source.identity))
    }
}

#[derive(Default)]
pub(super) struct TextureCache {
    residents: BTreeMap<UiImageId, Resident>,
    pipeline: Option<ImagePipeline>,
    frame: Option<u64>,
    uploads: usize,
    bytes: usize,
}

impl TextureCache {
    pub(super) fn invalidate(&mut self) {
        self.residents.clear();
    }

    pub(super) fn len(&self) -> usize {
        self.residents.len()
    }

    pub(super) fn binding(
        &self,
        id: UiImageId,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup)> {
        Some((
            &self.pipeline.as_ref()?.pipeline,
            &self.residents.get(&id)?.binding,
        ))
    }

    pub(super) fn prepare(
        &mut self,
        frame: &RenderFrame<'_>,
        images: &UiImages,
        visible: &BTreeSet<UiImageId>,
    ) -> Result<(usize, usize), UiRenderError> {
        if self.frame != Some(frame.frame_serial()) {
            self.frame = Some(frame.frame_serial());
            self.uploads = 0;
            self.bytes = 0;
        }
        let catalog = images.sources.borrow();
        self.residents
            .retain(|id, entry| catalog.entries.get(id).is_some_and(|s| entry.matches(s)));
        let limits = images.limits;
        let limit = frame.device().limits().max_texture_dimension_2d;
        let mut pending = Vec::new();
        let mut bytes = 0usize;
        let serial = frame.frame_serial();
        for &id in visible {
            let source = catalog.entries.get(&id).ok_or(UiImageError::Missing(id))?;
            let resident = self.residents.get(&id);
            if resident.is_some_and(|r| r.revision == source.history.revision) {
                continue;
            }
            let size = source.size;
            if size.width.max(size.height) > limit {
                return Err(UiImageError::InvalidSize { id, size, limit }.into());
            }
            // Queue writes precede submission. Never rewrite a texture
            // referenced by a draw already encoded in this frame.
            let damage = resident
                .filter(|r| r.used_frame != serial)
                .and_then(|r| source.history.since(r.revision));
            bytes += damage
                .as_ref()
                .map_or(source.pixels.len(), updates::Damage::bytes);
            pending.push((id, Arc::clone(source), damage));
        }
        drop(catalog);
        let uploads = self.uploads.saturating_add(pending.len());
        let total = self.bytes.saturating_add(bytes);
        if !pending.is_empty()
            && (uploads > limits.max_uploads_per_frame || total > limits.max_upload_bytes_per_frame)
        {
            return Err(UiImageError::UploadLimit {
                uploads,
                bytes: total,
                limits,
            }
            .into());
        }
        for id in visible {
            if let Some(resident) = self.residents.get_mut(id) {
                resident.used_frame = serial;
            }
        }
        if pending.is_empty() {
            return Ok((0, 0));
        }
        // Validate the entire visible set before the first queue write.
        let pipeline = self
            .pipeline
            .get_or_insert_with(|| ImagePipeline::new(frame));
        let count = pending.len();
        for (id, source, damage) in pending {
            if let Some(damage) = damage {
                let resident = self
                    .residents
                    .get_mut(&id)
                    .expect("planned resident upload");
                for &region in damage.regions() {
                    write_region(frame, &resident.texture, &source, region);
                }
                resident.revision = source.history.revision;
                continue;
            }
            let (texture, binding) = pipeline.upload(frame, &source);
            self.residents.insert(
                id,
                Resident {
                    source: Arc::downgrade(&source.identity),
                    revision: source.history.revision,
                    used_frame: serial,
                    texture,
                    binding,
                },
            );
        }
        self.uploads = uploads;
        self.bytes = total;
        Ok((count, bytes))
    }
}

struct ImagePipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    nearest: wgpu::Sampler,
    linear: wgpu::Sampler,
}

impl ImagePipeline {
    fn new(frame: &RenderFrame<'_>) -> Self {
        let device = frame.device();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("UI image layout"),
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
        let pipeline = super::create_pipeline(
            device,
            frame.surface_format(),
            "UI images",
            IMAGE_WGSL,
            &[Some(&layout)],
        );
        let sampler = |filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("UI clamped image sampler"),
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        Self {
            pipeline,
            layout,
            nearest: sampler(wgpu::FilterMode::Nearest),
            linear: sampler(wgpu::FilterMode::Linear),
        }
    }

    fn upload(&self, frame: &RenderFrame<'_>, source: &Source) -> (wgpu::Texture, wgpu::BindGroup) {
        let Size { width, height } = source.size;
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = frame.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("UI RGBA8 image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if source.options.srgb {
                wgpu::TextureFormat::Rgba8UnormSrgb
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        write_region(
            frame,
            &texture,
            source,
            Region {
                left: 0,
                top: 0,
                width,
                height,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = if source.options.linear_filter {
            &self.linear
        } else {
            &self.nearest
        };
        let binding = frame
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("UI image binding"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            });
        (texture, binding)
    }
}

fn write_region(frame: &RenderFrame<'_>, texture: &wgpu::Texture, source: &Source, region: Region) {
    let mut dst = texture.as_image_copy();
    dst.origin.x = region.left;
    dst.origin.y = region.top;
    frame.queue().write_texture(
        dst,
        &source.pixels[region.offset(source.size)..],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(source.size.width * 4),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width: region.width,
            height: region.height,
            depth_or_array_layers: 1,
        },
    );
}

const IMAGE_WGSL: &str = r"
@group(0) @binding(0) var icon: texture_2d<f32>;
@group(0) @binding(1) var icon_sampler: sampler;

struct ImageVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@location(0) position: vec2<f32>, @location(1) data: vec4<f32>) -> ImageVertex {
    return ImageVertex(vec4<f32>(position, 0.0, 1.0), data.xy);
}

@fragment
fn fs_main(vertex: ImageVertex) -> @location(0) vec4<f32> {
    return textureSample(icon, icon_sampler, vertex.uv);
}
";
