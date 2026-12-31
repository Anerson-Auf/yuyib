//! GPU-instanced 2D sprites for Yuyib's shared renderer.
//!
//! Each batch uses one GPU texture. [`SpriteDraw`]
//! values are sorted stably by `layer`, then converted to instance data. When
//! several textures appear in one phase, submit them together through
//! [`SpriteRenderer::draw_prepared_batches`] for a single upload and pass.
//! [`SpriteRenderer::bind_texture_array`] сопоставляет каждому слою идентификатор.
//! [`GpuSpriteTexture::prepare`] собирает слои одного массива в один вызов отрисовки.
//! Set [`PreparedSpriteBatch::clip`] to restrict a layer without rebuilding
//! its instances or atlas UVs.
//! Apply [`LightRenderer2d`] after the world batches and before the HUD to add
//! ambient light, coloured point lights and shadows from opaque tile walls.
//! [`SpriteTarget2d`] позволяет менять размер внеэкранной цели на одном устройстве.
//! Пример `visual_regression_2d` проверяет весь кадр при смене камеры и размера.
//!
//! # Example
//!
//! ```no_run
//! # use yuyib_2d::{PixelPoint, TextureRegion, TextureSize};
//! # use yuyib_assets::Assets;
//! # use yuyib_image::DecodedImage;
//! # use yuyib_render::Renderer;
//! # use yuyib_render_2d::{Camera2d, SpriteDraw, SpriteRenderer};
//! # fn demo(renderer: &Renderer, image: &DecodedImage) -> Result<(), Box<dyn std::error::Error>> {
//! let mut textures = Assets::new();
//! let texture_id = textures.insert(image.texture().clone());
//! let region = TextureRegion::new(texture_id, image.texture().size(), PixelPoint::default(), image.texture().size())?;
//! let mut sprites = SpriteRenderer::new(renderer);
//! let gpu_texture = sprites.upload_rgba8(renderer, texture_id, image)?;
//! let draw = SpriteDraw::new(region).with_position([24.0, 16.0]);
//! let mut batch = sprites.prepare(texture_id, image.texture().size(), [draw])?;
//! batch.clip = Some(yuyib_render_2d::SpriteClipRect2d::new(0, 0, 640, 480));
//! let _camera = Camera2d::default();
//! # let _ = (gpu_texture, batch);
//! # Ok(()) }
//! ```
//!
//! # Limits and caveats
//!
//! - A call to [`SpriteRenderer::draw`] accepts exactly one GPU texture. Submit
//!   several textures in one pass via [`SpriteRenderer::draw_prepared_batches`].
//!   Each additional pass needs its own camera and instance storage.
//! - The renderer provides stable ordering *within a batch* by integer `layer`.
//!   It cannot order draws across separate calls or phases.
//! - Sprites are alpha blended and have no depth buffer. `layer` is the explicit
//!   painter-order mechanism for this MVP.

#![forbid(unsafe_code)]

use std::{
    borrow::Cow,
    error::Error,
    fmt,
    mem::size_of,
    sync::{Arc, OnceLock},
};

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;
use yuyib_2d::{
    PixelPoint, Texture, TextureAlphaMode, TextureColorSpace, TextureHandle, TextureRegion,
    TextureSize,
};
use yuyib_image::DecodedImage;
use yuyib_render::{RenderFrame, RenderViewport, Renderer, wgpu};

mod array;
use array::SpriteLayers;
pub use array::{MAX_SPRITE_ARRAY_LAYERS, SpriteArrayError2d};

mod lighting;
pub use lighting::{
    LightCone2d, LightRenderer2d, Lighting2d, LightingBudget2d, LightingError2d,
    LightingSnapshot2d, LightingStats2d, PointLight2d, ShadowQuery2d, ShadowRect2d,
};

mod target;
pub use target::{SpriteTarget2d, SpriteTargetError2d};

// В WGPU 30 идентификаторы Device могут совпадать у разных Instance.
// Вложенные кадры заимствуют один Device у хоста. Адрес сравниваем только
// как метку владельца, без разыменования или передачи на GPU.
#[derive(Clone)]
struct FrameDevice2d {
    device: wgpu::Device,
    owner: usize,
}

impl FrameDevice2d {
    fn new(frame: &RenderFrame<'_>) -> Self {
        Self {
            device: frame.device().clone(),
            owner: std::ptr::from_ref(frame.device()).addr(),
        }
    }

    fn accepts(&self, frame: &RenderFrame<'_>) -> bool {
        self.owner == std::ptr::from_ref(frame.device()).addr() && &self.device == frame.device()
    }
}

/// Retained, GPU-native vector meshes and an instance-based scene facade.
///
/// Unlike browser Canvas commands, vector paths are tessellated before they
/// enter this API and uploaded only when their immutable mesh changes. Normal
/// frames update a compact transform/tint instance buffer.
pub mod vector;

pub use vector::VectorClipRect2d as SpriteClipRect2d;
pub use vector::{
    GpuVectorMesh2d, RetainedVectorScene2d, VectorAabb2d, VectorBlendMode2d, VectorClipRect2d,
    VectorDraw2d, VectorDrawStats2d, VectorFill2d, VectorGradientStop2d, VectorMesh2d,
    VectorMeshError2d, VectorMeshId2d, VectorPath2d, VectorPathCommand2d, VectorPathError2d,
    VectorRenderBudget2d, VectorRenderer2d, VectorSceneError2d, VectorVertex2d,
};

/// An orthographic 2D camera with its origin at the centre of the presentation surface.
///
/// World units are pixels by default. Increasing `pixels_per_unit` zooms in;
/// camera `position` selects the world coordinate shown at the screen centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera2d {
    /// World coordinate at the centre of the screen.
    pub position: [f32; 2],
    /// Number of physical pixels represented by one world unit.
    pub pixels_per_unit: f32,
}

impl Camera2d {
    /// Creates a camera centered at `position`.
    ///
    /// `pixels_per_unit` must be finite and greater than zero. Invalid input is
    /// rejected when the camera is used to draw, rather than silently producing
    /// a degenerate projection.
    #[must_use]
    pub const fn new(position: [f32; 2], pixels_per_unit: f32) -> Self {
        Self {
            position,
            pixels_per_unit,
        }
    }

    /// Returns the visible world-space origin and size for a physical surface.
    ///
    /// # Errors
    ///
    /// Returns [`SpriteRenderError::InvalidCamera`] for a zero surface or
    /// non-finite/degenerate camera values.
    #[allow(clippy::cast_precision_loss)]
    pub fn viewport(
        self,
        surface_size: [u32; 2],
    ) -> Result<([f32; 2], [f32; 2]), SpriteRenderError> {
        self.projection(surface_size)?;
        let size = [
            surface_size[0] as f32 / self.pixels_per_unit,
            surface_size[1] as f32 / self.pixels_per_unit,
        ];
        let origin = [
            self.position[0] - size[0] * 0.5,
            self.position[1] - size[1] * 0.5,
        ];
        Ok((origin, size))
    }

    /// Converts a physical pixel coordinate from top-left screen space to world space.
    ///
    /// # Errors
    ///
    /// Returns [`SpriteRenderError::InvalidCamera`] for invalid camera/surface
    /// data or a non-finite coordinate.
    pub fn screen_to_world(
        self,
        screen: [f32; 2],
        surface_size: [u32; 2],
    ) -> Result<[f32; 2], SpriteRenderError> {
        if !screen.iter().all(|value| value.is_finite()) {
            return Err(SpriteRenderError::InvalidCamera(
                "screen coordinate must be finite",
            ));
        }
        let (origin, _) = self.viewport(surface_size)?;
        Ok([
            origin[0] + screen[0] / self.pixels_per_unit,
            origin[1] + screen[1] / self.pixels_per_unit,
        ])
    }

    /// Converts a world position to a physical pixel coordinate from screen top-left.
    ///
    /// The result may be outside the surface; this is useful for indicators and
    /// explicit culling rather than silently clamping input.
    ///
    /// # Errors
    ///
    /// Returns [`SpriteRenderError::InvalidCamera`] for invalid camera/surface
    /// data or a non-finite coordinate.
    pub fn world_to_screen(
        self,
        world: [f32; 2],
        surface_size: [u32; 2],
    ) -> Result<[f32; 2], SpriteRenderError> {
        if !world.iter().all(|value| value.is_finite()) {
            return Err(SpriteRenderError::InvalidCamera(
                "world coordinate must be finite",
            ));
        }
        let (origin, _) = self.viewport(surface_size)?;
        Ok([
            (world[0] - origin[0]) * self.pixels_per_unit,
            (world[1] - origin[1]) * self.pixels_per_unit,
        ])
    }

    /// Produces the column-major orthographic transform for `surface_size`.
    ///
    /// The world Y axis grows downward, matching conventional 2D texture and
    /// window coordinates. The returned matrix is suitable for WGSL `mat4x4`.
    ///
    /// # Errors
    ///
    /// Returns [`SpriteRenderError::InvalidCamera`] if the camera or surface
    /// size cannot represent a finite projection.
    #[allow(clippy::cast_precision_loss)] // WGPU texture/surface dimensions are far below f32's exact integer range.
    pub fn projection(self, surface_size: [u32; 2]) -> Result<[f32; 16], SpriteRenderError> {
        if surface_size[0] == 0 || surface_size[1] == 0 {
            return Err(SpriteRenderError::InvalidCamera(
                "surface dimensions must be non-zero",
            ));
        }
        if !self.pixels_per_unit.is_finite() || self.pixels_per_unit <= 0.0 {
            return Err(SpriteRenderError::InvalidCamera(
                "pixels_per_unit must be finite and greater than zero",
            ));
        }
        if !self.position[0].is_finite() || !self.position[1].is_finite() {
            return Err(SpriteRenderError::InvalidCamera(
                "camera position must be finite",
            ));
        }

        let x_scale = 2.0 * self.pixels_per_unit / surface_size[0] as f32;
        let y_scale = -2.0 * self.pixels_per_unit / surface_size[1] as f32;
        let matrix = [
            x_scale,
            0.0,
            0.0,
            0.0,
            0.0,
            y_scale,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
            -self.position[0] * x_scale,
            -self.position[1] * y_scale,
            0.0,
            1.0,
        ];
        if matrix.iter().any(|value| !value.is_finite()) {
            return Err(SpriteRenderError::InvalidCamera(
                "camera projection contains non-finite values",
            ));
        }
        Ok(matrix)
    }
}

impl Default for Camera2d {
    fn default() -> Self {
        Self::new([0.0, 0.0], 1.0)
    }
}

/// One user-facing sprite submission.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteDraw {
    /// A validated source rectangle inside its texture asset.
    pub region: TextureRegion,
    /// World-space centre position.
    pub position: [f32; 2],
    /// World-space width and height. Negative values mirror the sprite.
    pub size: [f32; 2],
    /// Clockwise rotation in radians because world Y grows downward.
    pub rotation_radians: f32,
    /// Straight-alpha tint multiplied with sampled texture colour.
    pub tint: [f32; 4],
    /// Painter order. Higher layers are drawn after lower layers.
    pub layer: i32,
}

impl SpriteDraw {
    /// Creates a unit-size, untinted sprite from `region`.
    #[must_use]
    pub const fn new(region: TextureRegion) -> Self {
        Self {
            region,
            position: [0.0, 0.0],
            size: [1.0, 1.0],
            rotation_radians: 0.0,
            tint: [1.0, 1.0, 1.0, 1.0],
            layer: 0,
        }
    }

    /// Sets the world-space centre position.
    #[must_use]
    pub const fn with_position(mut self, position: [f32; 2]) -> Self {
        self.position = position;
        self
    }

    /// Sets the world-space sprite size.
    #[must_use]
    pub const fn with_size(mut self, size: [f32; 2]) -> Self {
        self.size = size;
        self
    }

    /// Sets the clockwise rotation in radians.
    #[must_use]
    pub const fn with_rotation(mut self, rotation_radians: f32) -> Self {
        self.rotation_radians = rotation_radians;
        self
    }

    /// Sets a straight-alpha tint.
    #[must_use]
    pub const fn with_tint(mut self, tint: [f32; 4]) -> Self {
        self.tint = tint;
        self
    }

    /// Sets the stable painter-order layer.
    #[must_use]
    pub const fn with_layer(mut self, layer: i32) -> Self {
        self.layer = layer;
        self
    }
}

/// Текстура RGBA8 с одним изображением или массивом слоёв одинакового размера.
pub struct GpuSpriteTexture {
    asset: TextureHandle,
    layers: Option<Arc<SpriteLayers>>,
    size: TextureSize,
    bind_group: wgpu::BindGroup,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

impl GpuSpriteTexture {
    /// Основной идентификатор. Для массива это слой с индексом 0.
    #[must_use]
    pub const fn asset(&self) -> TextureHandle {
        self.asset
    }

    /// Идентификаторы исходных изображений по порядку слоёв, начиная с нулевого.
    #[must_use]
    pub fn assets(&self) -> &[TextureHandle] {
        self.layers.as_ref().map_or_else(
            || std::slice::from_ref(&self.asset),
            |layers| &layers.handles,
        )
    }

    /// Использует ли [`Self::texture_view`] формат представления `D2Array`, в том числе для одного слоя.
    #[must_use]
    pub const fn is_array(&self) -> bool {
        self.layers.is_some()
    }

    /// Индекс слоя для данного идентификатора. Для обычной `D2` возвращает 0.
    /// Неизвестному идентификатору соответствует `None`.
    #[must_use]
    pub fn layer_index(&self, handle: TextureHandle) -> Option<u32> {
        layer_index(self.asset, self.layers.as_deref(), handle)
    }

    /// Стабильно сортирует спрайты по порядку наложения и подбирает слой для каждого региона.
    /// Обычная `D2` принимает только свой идентификатор.
    ///
    /// # Errors
    /// Отклоняет чужие регионы, выход за границы, некорректные преобразования и оттенки.
    pub fn prepare(
        &self,
        draws: impl IntoIterator<Item = SpriteDraw>,
    ) -> Result<PreparedSpriteBatch, SpriteRenderError> {
        prepare_batch(self.asset, self.size, self.layers.clone(), draws)
    }

    /// Собирает непрерывную группу с начала уже упорядоченного снимка сцены.
    /// Останавливается перед первой другой текстурой. Следующая группа начинается
    /// с `draws[batch.len()..]`. Порядок входа сохраняется без повторной сортировки.
    ///
    /// # Errors
    /// Если первый регион относится к другой текстуре или внутри группы
    /// встречаются недопустимые данные, возвращает [`SpriteRenderError`].
    pub fn prepare_ordered_run(
        &self,
        draws: &[SpriteDraw],
    ) -> Result<PreparedSpriteBatch, SpriteRenderError> {
        pack_ordered(self.asset, self.size, self.layers.clone(), draws, true)
    }

    /// Returns the uploaded source dimensions.
    #[must_use]
    pub const fn size(&self) -> TextureSize {
        self.size
    }

    /// Returns the WGPU texture view for an advanced render phase.
    ///
    /// The view remains valid only while this resource is retained. Typical 2D
    /// code should use [`SpriteRenderer::draw`]; 3D material APIs may bind the
    /// same uploaded RGBA texture through this explicit escape hatch. A `D2`
    /// material requires [`Self::is_array`] to be false.
    #[must_use]
    pub const fn texture_view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Returns the filtering sampler selected during upload.
    #[must_use]
    pub const fn sampler(&self) -> &wgpu::Sampler {
        &self.sampler
    }
}

/// A CPU-prepared, single-texture batch of sorted sprite instances.
#[derive(Clone, Debug)]
pub struct PreparedSpriteBatch {
    texture: TextureHandle,
    texture_size: TextureSize,
    layers: Option<Arc<SpriteLayers>>,
    instances: Vec<GpuSpriteInstance>,
    /// Optional clip in absolute physical pixels of the active render target.
    ///
    /// Packing skips sprites outside the clip and active viewport, allowing
    /// for rotation and floating-point rounding. The GPU scissor handles
    /// partial overlaps without changing projection or UVs.
    /// `None` (the default) submits the full batch as prepared.
    pub clip: Option<SpriteClipRect2d>,
}

impl PreparedSpriteBatch {
    /// Основной идентификатор физической текстуры.
    #[must_use]
    pub const fn texture(&self) -> TextureHandle {
        self.texture
    }

    /// Returns the physical dimensions used to normalize texture regions.
    #[must_use]
    pub const fn texture_size(&self) -> TextureSize {
        self.texture_size
    }

    /// Returns the number of sprites before draw-time clipping.
    #[must_use]
    pub fn len(&self) -> usize {
        self.instances.len()
    }

    /// Returns whether this batch contains no sprites.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    #[allow(clippy::cast_precision_loss)] // Scissor coordinates are bounded by the WGPU target.
    fn pack_into(
        &self,
        packed: &mut Vec<GpuSpriteInstance>,
        camera: Camera2d,
        viewport: RenderViewport,
        maximum: usize,
    ) -> Result<Option<RenderViewport>, SpriteRenderError> {
        let Some(clip) = self.clip else {
            let actual = packed.len().saturating_add(self.len());
            if actual > maximum {
                return Err(SpriteRenderError::TooManySprites { actual });
            }
            packed.extend_from_slice(&self.instances);
            return Ok(Some(viewport));
        };
        let Some(rect) = clip.intersect(viewport) else {
            return Ok(None);
        };
        // Measure from the viewport centre to avoid adding small edges to a large camera position.
        let axis = |start: u32, length: u32, span: u32, position: f32| {
            let centre = span as f32 * 0.5;
            // WGSL rounds the world-space sum and the projection products before
            // cancelling the camera offset. Allow for that error once it can
            // reach the first pixel centre inside this single-sample scissor.
            let roundoff = 2.0 * f32::EPSILON * position.abs();
            let margin = (roundoff - 0.5 / camera.pixels_per_unit).max(0.0);
            [
                (start as f32 - centre) / camera.pixels_per_unit - margin,
                ((start + length) as f32 - centre) / camera.pixels_per_unit + margin,
            ]
        };
        let x = axis(
            rect.x() - viewport.x(),
            rect.width(),
            viewport.width(),
            camera.position[0],
        );
        let y = axis(
            rect.y() - viewport.y(),
            rect.height(),
            viewport.height(),
            camera.position[1],
        );
        for &sprite in self
            .instances
            .iter()
            .filter(|s| s.overlaps(camera.position, x, y))
        {
            if packed.len() >= maximum {
                return Err(SpriteRenderError::TooManySprites {
                    actual: packed.len() + 1,
                });
            }
            packed.push(sprite);
        }
        Ok(Some(rect))
    }
}

/// Counts GPU work after optional per-batch clipping.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SpriteDrawStats {
    /// Number of instances issued to the GPU.
    pub sprites: u32,
    /// Number of indexed draw calls issued, one per surviving batch.
    pub draw_calls: u32,
}

/// A reusable instanced sprite renderer.
pub struct SpriteRenderer {
    pipelines: SpritePipelines,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    uploads: [Option<SpriteUpload>; 2],
    serial: Option<u64>,
    next_upload: usize,
}

struct SpritePipelines {
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    single: SpritePipeline,
    array: OnceLock<SpritePipeline>,
}

struct SpritePipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    texture_binding: u32,
}

struct SpriteUpload {
    camera: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
}

impl SpriteUpload {
    fn new(device: &wgpu::Device, pipeline: &wgpu::RenderPipeline, required: u32) -> Self {
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("yuyib sprite camera"),
            size: size_of::<[f32; 16]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("yuyib sprite camera bind group"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        let capacity = instance_capacity(required, device.limits().max_buffer_size);
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("yuyib sprite instances"),
            size: instance_bytes(capacity),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            camera,
            bind_group,
            instances,
        }
    }
}

fn instance_bytes(count: u32) -> u64 {
    u64::from(count) * size_of::<GpuSpriteInstance>() as u64
}

fn instance_capacity(required: u32, max_bytes: u64) -> u32 {
    required
        .checked_next_power_of_two()
        .filter(|&n| instance_bytes(n) <= max_bytes)
        .unwrap_or(required)
}

impl SpriteRenderer {
    /// Creates shader, quad geometry, and pipeline state for Yuyib's surface format.
    #[must_use]
    pub fn new(renderer: &Renderer) -> Self {
        let color_format = renderer.color_target_format();
        renderer.with_raw_gpu(|device, _queue, _configuration| Self::create(device, color_format))
    }

    /// Creates the sprite pipeline from the GPU objects exposed by one frame.
    ///
    /// This is the high-level application path: it lets an application
    /// render callback lazily initialise 2D resources without taking ownership
    /// of the presentation surface. Keep the resulting renderer as application
    /// state; recreating it every frame unnecessarily recompiles its pipeline.
    ///
    #[must_use]
    pub fn new_for_frame(frame: &RenderFrame<'_>) -> Self {
        Self::create(frame.device(), frame.surface_format())
    }

    /// Uploads a decoded image to a sampled 2D GPU texture.
    ///
    /// The CPU image is revalidated before upload: dimensions must match its
    /// declared metadata, its bytes must be exactly RGBA8, and the device's
    /// maximum 2D texture dimension must not be exceeded.
    ///
    /// # Errors
    ///
    /// Returns [`TextureUploadError`] when source metadata or byte lengths are
    /// inconsistent, or the selected GPU device cannot support the dimensions.
    pub fn upload_rgba8(
        &self,
        renderer: &Renderer,
        asset: TextureHandle,
        image: &DecodedImage,
    ) -> Result<GpuSpriteTexture, TextureUploadError> {
        renderer.with_raw_gpu(|device, queue, _configuration| {
            self.upload_rgba8_with(device, queue, asset, image.texture(), image.pixels())
        })
    }

    /// Uploads a decoded image while recording an application render callback.
    ///
    /// It has the same validation and ownership rules as [`Self::upload_rgba8`]
    /// but obtains the selected device and queue from `frame`. Call this during
    /// one-time scene initialisation, then retain the returned GPU texture.
    ///
    /// # Errors
    ///
    /// Returns [`TextureUploadError`] when source metadata or byte lengths are
    /// inconsistent, or the selected GPU device cannot support the dimensions.
    pub fn upload_rgba8_for_frame(
        &self,
        frame: &RenderFrame<'_>,
        asset: TextureHandle,
        image: &DecodedImage,
    ) -> Result<GpuSpriteTexture, TextureUploadError> {
        self.upload_pixels_for_frame(frame, asset, image.texture(), image.pixels())
    }

    /// Uploads an already generated RGBA8 atlas without an image codec.
    /// Pass the metadata registered under `asset` and top-to-bottom rows
    /// with no padding. Generate the bytes outside the draw callback and
    /// keep the returned texture for subsequent frames on this device.
    ///
    /// # Errors
    ///
    /// Rejects inconsistent byte counts, unsupported dimensions and
    /// premultiplied alpha before creating a GPU texture.
    pub fn upload_pixels_for_frame(
        &self,
        frame: &RenderFrame<'_>,
        asset: TextureHandle,
        texture: &Texture,
        pixels: &[u8],
    ) -> Result<GpuSpriteTexture, TextureUploadError> {
        self.upload_rgba8_with(frame.device(), frame.queue(), asset, texture, pixels)
    }

    /// Prepares one texture batch using stable layer ordering.
    ///
    /// The sort is stable: sprites with equal `layer` retain their submission
    /// order. Input from another texture is rejected instead of silently
    /// splitting a call into unpredictable GPU batches.
    ///
    /// # Errors
    ///
    /// Returns [`SpriteRenderError`] when a draw refers to another texture or
    /// contains non-finite transform/tint data.
    pub fn prepare(
        &self,
        texture: TextureHandle,
        texture_size: TextureSize,
        draws: impl IntoIterator<Item = SpriteDraw>,
    ) -> Result<PreparedSpriteBatch, SpriteRenderError> {
        prepare_sprite_batch(texture, texture_size, draws)
    }

    /// Records one alpha-blended indexed instanced pass over the current frame.
    ///
    /// Use [`Self::draw_prepared_batches`] for several textures in one phase.
    /// A later HUD pass can reuse the renderer with a different camera.
    ///
    /// `batch.texture()` must match `texture.asset()`. An empty or fully clipped
    /// batch performs no buffer update and emits no render pass.
    ///
    /// # Errors
    ///
    /// Returns [`SpriteRenderError`] for mismatched assets, invalid camera data,
    /// or an instance count beyond WGPU's `u32` draw range.
    pub fn draw(
        &mut self,
        frame: &mut RenderFrame<'_>,
        camera: Camera2d,
        texture: &GpuSpriteTexture,
        batch: &PreparedSpriteBatch,
    ) -> Result<SpriteDrawStats, SpriteRenderError> {
        self.draw_prepared_batches(frame, camera, &[(texture, batch)])
    }

    /// Draws prepared texture batches in submission order in one surface pass.
    ///
    /// Each [`PreparedSpriteBatch::clip`] is intersected with the current
    /// viewport. Empty intersections skip the batch, including its upload.
    ///
    /// Instance data is uploaded once per call. The first two non-empty calls
    /// per frame reuse separate buffers, typically for world and HUD. Further
    /// calls use transient storage until submission.
    ///
    /// # Errors
    ///
    /// Returns [`SpriteRenderError`] for mismatched assets, invalid camera data,
    /// or an instance count beyond WGPU's `u32` draw range.
    pub fn draw_prepared_batches(
        &mut self,
        frame: &mut RenderFrame<'_>,
        camera: Camera2d,
        batches: &[(&GpuSpriteTexture, &PreparedSpriteBatch)],
    ) -> Result<SpriteDrawStats, SpriteRenderError> {
        for &(texture, batch) in batches {
            if batch.texture != texture.asset {
                return Err(SpriteRenderError::BatchTextureMismatch {
                    batch: batch.texture,
                    gpu: texture.asset,
                });
            }
            if batch.texture_size != texture.size {
                return Err(SpriteRenderError::BatchTextureSizeMismatch {
                    batch: batch.texture_size,
                    gpu: texture.size,
                });
            }
            if let Some(layers) = &batch.layers {
                layers.check_binding(texture)?;
            }
        }
        if batches.iter().all(|(_, batch)| batch.is_empty()) {
            return Ok(SpriteDrawStats::default());
        }
        let projection = camera.projection(frame.draw_size())?;
        let viewport = frame.viewport();
        let mut ranges = Vec::with_capacity(batches.len());
        let maximum = (frame.device().limits().max_buffer_size / instance_bytes(1))
            .min(u64::from(u32::MAX)) as usize;
        let mut packed: Cow<'_, [GpuSpriteInstance]> = Cow::Borrowed(&[]);
        let mut total = 0;
        for &(texture, batch) in batches {
            // Один массив без clip уже упакован в нужном порядке.
            let clip = if batches.len() == 1 && batch.clip.is_none() {
                if batch.len() > maximum {
                    return Err(SpriteRenderError::TooManySprites {
                        actual: batch.len(),
                    });
                }
                packed = Cow::Borrowed(&batch.instances);
                viewport
            } else if let Some(clip) =
                batch.pack_into(packed.to_mut(), camera, viewport, maximum)?
            {
                clip
            } else {
                continue;
            };
            let end =
                u32::try_from(packed.len()).map_err(|_| SpriteRenderError::TooManySprites {
                    actual: packed.len(),
                })?;
            if end > total {
                ranges.push((texture, clip, total..end));
                total = end;
            }
        }
        if packed.is_empty() {
            return Ok(SpriteDrawStats::default());
        }

        // All queue writes precede every encoded pass. Never overwrite the
        // world's camera or instances when drawing an unlit HUD in this frame.
        if self.serial != Some(frame.frame_serial()) {
            self.serial = Some(frame.frame_serial());
            self.next_upload = 0;
        }
        let mut transient = None;
        let slot = self
            .uploads
            .get_mut(self.next_upload)
            .unwrap_or(&mut transient);
        self.next_upload += 1;
        let bytes = bytemuck::cast_slice(&packed);
        if slot
            .as_ref()
            .is_some_and(|upload| upload.instances.size() < bytes.len() as u64)
        {
            *slot = None;
        }
        let upload = slot.get_or_insert_with(|| {
            SpriteUpload::new(frame.device(), &self.pipelines.single.pipeline, total)
        });
        frame
            .queue()
            .write_buffer(&upload.camera, 0, bytemuck::cast_slice(&projection));
        frame.queue().write_buffer(&upload.instances, 0, bytes);

        let draw_calls = u32::try_from(ranges.len()).unwrap_or(u32::MAX);
        frame.with_surface_pass(wgpu::LoadOp::Load, |pass| {
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_vertex_buffer(1, upload.instances.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint16);
            let mut active_clip = viewport;
            let mut active_array = None;
            for (texture, clip, instances) in ranges {
                let array = texture.is_array();
                if active_array != Some(array) {
                    let pipeline = if array {
                        self.pipelines.array()
                    } else {
                        &self.pipelines.single
                    };
                    pass.set_pipeline(&pipeline.pipeline);
                    pass.set_bind_group(0, &upload.bind_group, &[]);
                    active_array = Some(array);
                }
                if clip != active_clip {
                    pass.set_scissor_rect(clip.x(), clip.y(), clip.width(), clip.height());
                    active_clip = clip;
                }
                pass.set_bind_group(1, &texture.bind_group, &[]);
                pass.draw_indexed(0..6, 0, instances);
            }
        });
        Ok(SpriteDrawStats {
            sprites: total,
            draw_calls,
        })
    }

    fn create(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("yuyib sprite camera layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let single = SpritePipeline::new(device, format, &camera_bind_group_layout, false);
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("yuyib sprite quad vertices"),
            contents: bytemuck::cast_slice(&QUAD_VERTICES),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("yuyib sprite quad indices"),
            contents: bytemuck::cast_slice(&QUAD_INDICES),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            pipelines: SpritePipelines {
                device: device.clone(),
                format,
                single,
                array: OnceLock::new(),
            },
            vertex_buffer,
            index_buffer,
            uploads: [None, None],
            serial: None,
            next_upload: 0,
        }
    }
}

impl SpritePipelines {
    fn array(&self) -> &SpritePipeline {
        self.array.get_or_init(|| {
            let camera = self.single.pipeline.get_bind_group_layout(0);
            SpritePipeline::new(&self.device, self.format, &camera, true)
        })
    }
}

impl SpritePipeline {
    fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        camera: &wgpu::BindGroupLayout,
        array: bool,
    ) -> Self {
        let (texture_binding, view_dimension, fragment) = if array {
            (2, wgpu::TextureViewDimension::D2Array, "fs_array")
        } else {
            (0, wgpu::TextureViewDimension::D2, "fs_main")
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("yuyib sprite texture layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: texture_binding,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension,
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
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("yuyib instanced sprite WGSL"),
            source: wgpu::ShaderSource::Wgsl(SPRITE_WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("yuyib sprite pipeline layout"),
            bind_group_layouts: &[Some(camera), Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("yuyib instanced sprite pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(QUAD_VERTEX_LAYOUT), Some(SPRITE_INSTANCE_LAYOUT)],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(fragment),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            layout,
            texture_binding,
        }
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("yuyib sprite texture bind group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: self.texture_binding,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }
}

impl SpriteRenderer {
    fn upload_rgba8_with(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        asset: TextureHandle,
        texture: &Texture,
        pixels: &[u8],
    ) -> Result<GpuSpriteTexture, TextureUploadError> {
        let size = texture.size();
        let width = size.width();
        let height = size.height();
        let expected_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or(TextureUploadError::ByteSizeOverflow { width, height })?;
        if pixels.len() != expected_bytes {
            return Err(TextureUploadError::ByteLengthMismatch {
                width,
                height,
                actual: pixels.len(),
                expected: expected_bytes,
            });
        }
        if width > device.limits().max_texture_dimension_2d
            || height > device.limits().max_texture_dimension_2d
        {
            return Err(TextureUploadError::DimensionUnsupported {
                width,
                height,
                maximum: device.limits().max_texture_dimension_2d,
            });
        }
        if texture.alpha_mode() == TextureAlphaMode::Premultiplied {
            return Err(TextureUploadError::PremultipliedAlphaUnsupported);
        }
        let format = match texture.color_space() {
            TextureColorSpace::Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
            TextureColorSpace::Linear => wgpu::TextureFormat::Rgba8Unorm,
        };
        let gpu_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("yuyib sprite RGBA8 texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &gpu_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let view = gpu_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("yuyib sprite sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            // Pixel-art default: Linear bleeds neighbouring atlas cells and makes
            // tilemaps shimmer when the camera moves by sub-pixels.
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let bind_group = self.pipelines.single.bind(device, &view, &sampler);
        Ok(GpuSpriteTexture {
            asset,
            layers: None,
            size,
            bind_group,
            _texture: gpu_texture,
            view,
            sampler,
        })
    }
}

/// Converts and stably sorts one texture's user-facing draw list.
///
/// This free function is useful for ECS systems that prepare render work before
/// a GPU frame is available.
///
/// # Errors
///
/// Returns [`SpriteRenderError`] for an asset mismatch or non-finite draw data.
pub fn prepare_sprite_batch(
    texture: TextureHandle,
    texture_size: TextureSize,
    draws: impl IntoIterator<Item = SpriteDraw>,
) -> Result<PreparedSpriteBatch, SpriteRenderError> {
    prepare_batch(texture, texture_size, None, draws)
}

fn layer_index(
    primary: TextureHandle,
    layers: Option<&SpriteLayers>,
    handle: TextureHandle,
) -> Option<u32> {
    if handle == primary {
        Some(0)
    } else {
        layers?.index(handle)
    }
}

fn prepare_batch(
    texture: TextureHandle,
    texture_size: TextureSize,
    layers: Option<Arc<SpriteLayers>>,
    draws: impl IntoIterator<Item = SpriteDraw>,
) -> Result<PreparedSpriteBatch, SpriteRenderError> {
    let mut ordered: Vec<SpriteDraw> = draws.into_iter().collect();
    ordered.sort_by_key(|draw| draw.layer);
    pack_ordered(texture, texture_size, layers, &ordered, false)
}

fn pack_ordered(
    texture: TextureHandle,
    texture_size: TextureSize,
    layers: Option<Arc<SpriteLayers>>,
    ordered: &[SpriteDraw],
    stop_at_next_texture: bool,
) -> Result<PreparedSpriteBatch, SpriteRenderError> {
    // У чередующихся D2 группа может состоять из одного спрайта.
    // Резерв по всему остатку снимка в таком случае дал бы квадратичный расход памяти.
    let capacity = if stop_at_next_texture {
        ordered.len().min(1)
    } else {
        ordered.len()
    };
    let mut instances = Vec::with_capacity(capacity);
    for &draw in ordered {
        let handle = draw.region.texture();
        let Some(array_layer) = layer_index(texture, layers.as_deref(), handle) else {
            if stop_at_next_texture && !instances.is_empty() {
                break;
            }
            return Err(SpriteRenderError::DrawTextureMismatch {
                expected: texture,
                actual: handle,
            });
        };
        validate_region_against_texture(draw.region, texture_size)?;
        validate_draw(draw)?;
        instances.push(GpuSpriteInstance::from_draw(
            draw,
            texture_size,
            array_layer,
        ));
    }
    Ok(PreparedSpriteBatch {
        texture,
        texture_size,
        layers,
        instances,
        clip: None,
    })
}

fn validate_region_against_texture(
    region: TextureRegion,
    texture_size: TextureSize,
) -> Result<(), SpriteRenderError> {
    let origin = region.origin();
    let size = region.size();
    let right = origin.x.checked_add(size.width());
    let bottom = origin.y.checked_add(size.height());
    if right.is_none_or(|value| value > texture_size.width())
        || bottom.is_none_or(|value| value > texture_size.height())
    {
        return Err(SpriteRenderError::RegionOutsideBatchTexture {
            origin,
            size,
            texture_size,
        });
    }
    Ok(())
}

fn validate_draw(draw: SpriteDraw) -> Result<(), SpriteRenderError> {
    let all_finite = draw
        .position
        .iter()
        .chain(draw.size.iter())
        .chain(std::iter::once(&draw.rotation_radians))
        .chain(draw.tint.iter())
        .all(|value| value.is_finite());
    if !all_finite {
        return Err(SpriteRenderError::NonFiniteDraw);
    }
    if draw.size[0] == 0.0 || draw.size[1] == 0.0 {
        return Err(SpriteRenderError::ZeroSizeDraw);
    }
    Ok(())
}

/// A validated texture upload failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextureUploadError {
    /// Width × height × four cannot fit in `usize`.
    ByteSizeOverflow {
        /// Image width.
        width: u32,
        /// Image height.
        height: u32,
    },
    /// The source byte slice is not exactly tightly packed RGBA8.
    ByteLengthMismatch {
        /// Image width.
        width: u32,
        /// Image height.
        height: u32,
        /// Observed byte count.
        actual: usize,
        /// Expected `width * height * 4` count.
        expected: usize,
    },
    /// The selected GPU cannot create a texture of this size.
    DimensionUnsupported {
        /// Image width.
        width: u32,
        /// Image height.
        height: u32,
        /// Device maximum 2D dimension.
        maximum: u32,
    },
    /// The MVP has only a straight-alpha blending pipeline.
    ///
    /// Convert the source to straight alpha before upload, or wait for a
    /// premultiplied-alpha material variant.
    PremultipliedAlphaUnsupported,
}

impl fmt::Display for TextureUploadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ByteSizeOverflow { width, height } => {
                write!(formatter, "RGBA8 byte size overflows for {width}x{height}")
            }
            Self::ByteLengthMismatch {
                width,
                height,
                actual,
                expected,
            } => write!(
                formatter,
                "RGBA8 texture {width}x{height} has {actual} bytes; expected {expected}"
            ),
            Self::DimensionUnsupported {
                width,
                height,
                maximum,
            } => write!(
                formatter,
                "texture {width}x{height} exceeds GPU 2D dimension limit {maximum}"
            ),
            Self::PremultipliedAlphaUnsupported => formatter
                .write_str("premultiplied-alpha textures are not supported by the sprite MVP"),
        }
    }
}

impl Error for TextureUploadError {}

/// A CPU preparation or GPU draw failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteRenderError {
    /// A draw submission's region belongs to a different texture asset.
    DrawTextureMismatch {
        /// Texture requested for this batch.
        expected: TextureHandle,
        /// Texture referenced by the draw's region.
        actual: TextureHandle,
    },
    /// A prepared batch was submitted with the wrong GPU texture.
    BatchTextureMismatch {
        /// Texture recorded while preparing the batch.
        batch: TextureHandle,
        /// Asset represented by the GPU texture.
        gpu: TextureHandle,
    },
    /// The GPU texture's dimensions differ from the batch used for UV normalization.
    BatchTextureSizeMismatch {
        /// CPU texture size supplied when the batch was prepared.
        batch: TextureSize,
        /// Dimensions of the uploaded GPU texture.
        gpu: TextureSize,
    },
    /// A sprite region exceeds the texture dimensions passed to batch preparation.
    RegionOutsideBatchTexture {
        /// Top-left source coordinate.
        origin: PixelPoint,
        /// Region dimensions.
        size: TextureSize,
        /// Texture dimensions supplied to batch preparation.
        texture_size: TextureSize,
    },
    /// A draw contains NaN or infinity in a transform or tint field.
    NonFiniteDraw,
    /// A sprite has a zero dimension and would be invisible/ambiguous.
    ZeroSizeDraw,
    /// The camera cannot make a finite projection.
    InvalidCamera(&'static str),
    /// The batch exceeds WGPU's instance count or device buffer size.
    TooManySprites {
        /// Observed sprite count.
        actual: usize,
    },
}

impl fmt::Display for SpriteRenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DrawTextureMismatch { .. } => {
                formatter.write_str("sprite region belongs to a different texture batch")
            }
            Self::BatchTextureMismatch { .. } => {
                formatter.write_str("prepared batch and GPU texture refer to different assets")
            }
            Self::BatchTextureSizeMismatch { .. } => formatter
                .write_str("prepared batch and GPU texture use different source dimensions"),
            Self::RegionOutsideBatchTexture { .. } => {
                formatter.write_str("sprite region exceeds the prepared batch texture dimensions")
            }
            Self::NonFiniteDraw => formatter.write_str("sprite draw contains non-finite data"),
            Self::ZeroSizeDraw => formatter.write_str("sprite draw size must be non-zero"),
            Self::InvalidCamera(reason) => write!(formatter, "invalid 2D camera: {reason}"),
            Self::TooManySprites { actual } => {
                write!(
                    formatter,
                    "sprite batch of {actual} instances exceeds draw or buffer limits"
                )
            }
        }
    }
}

impl Error for SpriteRenderError {}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct QuadVertex {
    position: [f32; 2],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct GpuSpriteInstance {
    position: [f32; 2],
    size: [f32; 2],
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    tint: [f32; 4],
    rotation_radians: f32,
    array_layer: u32,
}

impl GpuSpriteInstance {
    fn overlaps(&self, camera: [f32; 2], x: [f32; 2], y: [f32; 2]) -> bool {
        let dx = self.position[0] - camera[0];
        let dy = self.position[1] - camera[1];
        let w = self.size[0].abs() * 0.5;
        let h = self.size[1].abs() * 0.5;
        let (ex, ey) = if self.rotation_radians == 0.0 {
            (w, h)
        } else {
            let (s, c) = self.rotation_radians.sin_cos();
            (c.abs() * w + s.abs() * h, s.abs() * w + c.abs() * h)
        };
        dx + ex > x[0] && dx - ex < x[1] && dy + ey > y[0] && dy - ey < y[1]
    }

    #[allow(clippy::cast_precision_loss)] // Valid texture coordinates are bounded by WGPU's maximum texture dimension.
    fn from_draw(draw: SpriteDraw, texture_size: TextureSize, array_layer: u32) -> Self {
        let origin: PixelPoint = draw.region.origin();
        let region_size = draw.region.size();
        let texture_width = texture_size.width() as f32;
        let texture_height = texture_size.height() as f32;
        Self {
            position: draw.position,
            size: draw.size,
            uv_min: [
                origin.x as f32 / texture_width,
                origin.y as f32 / texture_height,
            ],
            uv_max: [
                (origin.x + region_size.width()) as f32 / texture_width,
                (origin.y + region_size.height()) as f32 / texture_height,
            ],
            tint: draw.tint,
            rotation_radians: draw.rotation_radians,
            array_layer,
        }
    }
}

const QUAD_VERTICES: [QuadVertex; 4] = [
    QuadVertex {
        position: [-0.5, -0.5],
        uv: [0.0, 0.0],
    },
    QuadVertex {
        position: [0.5, -0.5],
        uv: [1.0, 0.0],
    },
    QuadVertex {
        position: [-0.5, 0.5],
        uv: [0.0, 1.0],
    },
    QuadVertex {
        position: [0.5, 0.5],
        uv: [1.0, 1.0],
    },
];
const QUAD_INDICES: [u16; 6] = [0, 1, 2, 2, 1, 3];

const QUAD_VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<QuadVertex>() as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2],
};
const SPRITE_INSTANCE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<GpuSpriteInstance>() as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![
        2 => Float32x2,
        3 => Float32x2,
        4 => Float32x2,
        5 => Float32x2,
        6 => Float32x4,
        7 => Float32,
        8 => Uint32,
    ],
};

const SPRITE_WGSL: &str = r"
struct Camera {
    projection: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var sprite_texture: texture_2d<f32>;
@group(1) @binding(1) var sprite_sampler: sampler;
@group(1) @binding(2) var sprite_array: texture_2d_array<f32>;

struct VertexInput {
    @location(0) local_position: vec2<f32>,
    @location(1) local_uv: vec2<f32>,
    @location(2) position: vec2<f32>,
    @location(3) size: vec2<f32>,
    @location(4) uv_min: vec2<f32>,
    @location(5) uv_max: vec2<f32>,
    @location(6) tint: vec4<f32>,
    @location(7) rotation_radians: f32,
    @location(8) array_layer: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) @interpolate(flat) array_layer: u32,
    @location(3) @interpolate(flat) region: vec4<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    let c = cos(input.rotation_radians);
    let s = sin(input.rotation_radians);
    let scaled = input.local_position * input.size;
    let rotated = vec2<f32>(
        scaled.x * c - scaled.y * s,
        scaled.x * s + scaled.y * c,
    );
    var output: VertexOutput;
    output.clip_position = camera.projection * vec4<f32>(input.position + rotated, 0.0, 1.0);
    output.uv = mix(input.uv_min, input.uv_max, input.local_uv);
    output.tint = input.tint;
    output.array_layer = input.array_layer;
    output.region = vec4<f32>(input.uv_min, input.uv_max);
    return output;
}

// Subpixel placement and mirroring may put a covered pixel exactly on
// the exclusive atlas edge. Clamp the sample, not the vertex UVs. Moving
// the vertex UVs would stretch the interior and shift texel boundaries.
fn atlas_uv(input: VertexOutput, dimensions: vec2<u32>) -> vec2<f32> {
    let half_texel = vec2<f32>(0.5) / vec2<f32>(dimensions);
    let first = input.region.xy + half_texel;
    return clamp(input.uv, first, max(first, input.region.zw - half_texel));
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let uv = atlas_uv(input, textureDimensions(sprite_texture, 0));
    return textureSampleLevel(sprite_texture, sprite_sampler, uv, 0.0) * input.tint;
}

@fragment
fn fs_array(input: VertexOutput) -> @location(0) vec4<f32> {
    let uv = atlas_uv(input, textureDimensions(sprite_array, 0));
    // Keep the original footprint even for a clamped, one-texel region.
    return textureSampleGrad(sprite_array, sprite_sampler, uv, i32(input.array_layer),
                             dpdx(input.uv), dpdy(input.uv)) * input.tint;
}
";

#[cfg(test)]
#[allow(clippy::float_cmp)] // Test inputs are exactly representable and verify deterministic ordering/projection constants.
mod tests {
    use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
    use yuyib_assets::Assets;

    use super::*;

    fn region(textures: &mut Assets<Texture>) -> TextureRegion {
        let size = TextureSize::new(32, 16).expect("valid test texture size");
        let texture = textures.insert(Texture::new(size));
        TextureRegion::new(texture, size, PixelPoint::default(), size)
            .expect("full texture region is valid")
    }

    #[test]
    fn prepare_uses_stable_layer_order() {
        let mut textures = Assets::new();
        let region = region(&mut textures);
        let texture = region.texture();
        let batch = prepare_sprite_batch(
            texture,
            textures.get(texture).expect("texture exists").size(),
            [
                SpriteDraw::new(region)
                    .with_position([30.0, 0.0])
                    .with_layer(2),
                SpriteDraw::new(region)
                    .with_position([10.0, 0.0])
                    .with_layer(1),
                SpriteDraw::new(region)
                    .with_position([20.0, 0.0])
                    .with_layer(1),
            ],
        )
        .expect("one texture batch is valid");

        assert_eq!(batch.len(), 3);
        assert_eq!(batch.instances[0].position, [10.0, 0.0]);
        assert_eq!(batch.instances[1].position, [20.0, 0.0]);
        assert_eq!(batch.instances[2].position, [30.0, 0.0]);
    }

    #[test]
    fn prepare_rejects_mixed_texture_assets() {
        let mut textures = Assets::new();
        let first = region(&mut textures);
        let second = region(&mut textures);
        let texture_size = textures
            .get(first.texture())
            .expect("texture exists")
            .size();
        let error = prepare_sprite_batch(first.texture(), texture_size, [SpriteDraw::new(second)])
            .expect_err("mixed asset batch is invalid");

        assert!(matches!(
            error,
            SpriteRenderError::DrawTextureMismatch { .. }
        ));
    }

    #[test]
    fn clip_uses_rotated_bounds_and_keeps_stable_order_and_uvs() {
        let mut textures = Assets::new();
        let atlas = region(&mut textures);
        let cell = TextureRegion::new(
            atlas.texture(),
            atlas.size(),
            PixelPoint { x: 8, y: 4 },
            TextureSize::new(8, 4).unwrap(),
        )
        .unwrap();
        let tile = SpriteDraw::new(cell).with_size([-2.0, 2.0]);
        let rotated = tile
            .with_position([112.0, -30.0])
            .with_size([-2.0, -8.0])
            .with_rotation(std::f32::consts::FRAC_PI_2);
        let mut batch = prepare_sprite_batch(
            atlas.texture(),
            atlas.size(),
            [
                tile.with_position([100.0, -30.0]).with_layer(1),
                tile.with_position([89.0, -30.0]),
                rotated,
                rotated.with_rotation(0.0),
                tile.with_position([111.0, -30.0]),
                tile.with_position([100.0, -36.0]),
                tile.with_position([100.0, -24.0]),
                tile.with_position([89.25, -30.0]),
            ],
        )
        .unwrap();
        let viewport = RenderViewport::new(40, 20, 100, 80).unwrap();
        let camera = Camera2d::new([100.0, -30.0], 2.0);
        // The clip spans x = 90..110 and y = -35..-25 in world space.
        batch.clip = Some(SpriteClipRect2d::new(70, 50, 40, 20));
        let mut packed = Vec::new();
        batch.pack_into(&mut packed, camera, viewport, 3).unwrap();
        assert_eq!(
            packed.iter().map(|s| s.position).collect::<Vec<_>>(),
            [[112.0, -30.0], [89.25, -30.0], [100.0, -30.0]]
        );
        assert_eq!(packed[0].size, rotated.size);
        assert_eq!(packed[0].rotation_radians, rotated.rotation_radians);
        assert_eq!(packed[0].uv_min, [0.25, 0.25]);
        assert_eq!(packed[0].uv_max, [0.5, 0.5]);
        assert_eq!(batch.len(), 8);
    }

    #[test]
    fn clip_keeps_a_rotated_edge_rounded_into_view_by_the_vertex_shader() {
        let mut textures = Assets::new();
        let region = region(&mut textures);
        let camera = Camera2d::new([5_000_120.0, 5_000_054.0], 13.3);
        let viewport = RenderViewport::new(5, 4, 113, 91).unwrap();
        let tile = SpriteDraw::new(region)
            .with_position([5_000_120.5, 5_000_053.5])
            .with_size([-1.5, -0.72])
            .with_rotation(1.467);
        // The left corner rounds to the camera's x coordinate in WGSL world space.
        let (s, c) = tile.rotation_radians.sin_cos();
        assert_eq!(tile.position[0] - (0.75 * c + 0.36 * s), camera.position[0]);
        let mut batch = prepare_sprite_batch(
            region.texture(),
            region.size(),
            [tile, tile.with_position([5_000_200.0, 5_000_053.5])],
        )
        .unwrap();
        batch.clip = Some(SpriteClipRect2d::new(19, 7, 43, 41));
        let mut packed = Vec::new();
        batch.pack_into(&mut packed, camera, viewport, 1).unwrap();
        assert_eq!(packed.len(), 1);
        assert_eq!(packed[0].position, tile.position);
    }

    #[test]
    fn empty_and_extreme_clips_stay_inside_the_viewport() {
        let mut textures = Assets::new();
        let region = region(&mut textures);
        let mut batch = prepare_sprite_batch(
            region.texture(),
            region.size(),
            [
                SpriteDraw::new(region),
                SpriteDraw::new(region).with_position([500.0, 0.0]),
            ],
        )
        .unwrap();
        let viewport = RenderViewport::new(30, 40, 80, 60).unwrap();
        let mut packed = Vec::new();
        for clip in [
            SpriteClipRect2d::new(40, 50, 0, 20),
            SpriteClipRect2d::new(40, 50, 20, 0),
            SpriteClipRect2d::new(-10, 40, 40, 30),
            SpriteClipRect2d::new(i32::MAX, 0, u32::MAX, u32::MAX),
        ] {
            batch.clip = Some(clip);
            assert_eq!(
                batch.pack_into(&mut packed, Camera2d::default(), viewport, 0),
                Ok(None)
            );
        }
        assert!(packed.is_empty());
        batch.clip = Some(SpriteClipRect2d::new(
            i32::MIN,
            i32::MIN,
            u32::MAX,
            u32::MAX,
        ));
        assert_eq!(
            batch.pack_into(&mut packed, Camera2d::default(), viewport, 1),
            Ok(Some(viewport))
        );
        assert_eq!(packed.len(), 1);
        batch.clip = None;
        packed.clear();
        batch
            .pack_into(&mut packed, Camera2d::default(), viewport, 2)
            .unwrap();
        assert_eq!(packed.len(), 2);
    }

    #[test]
    fn array_instance_buffer_checks_the_combined_size_after_clipping() {
        assert_eq!(instance_capacity(5, instance_bytes(8)), 8);
        assert_eq!(instance_capacity(5, instance_bytes(7)), 5);
        assert_eq!(instance_capacity(u32::MAX, u64::MAX), u32::MAX);

        let mut textures = Assets::new();
        let region = region(&mut textures);
        let draw = SpriteDraw::new(region);
        let mut batch = prepare_sprite_batch(
            region.texture(),
            region.size(),
            [draw, draw.with_position([500.0, 0.0])],
        )
        .unwrap();
        let viewport = RenderViewport::new(0, 0, 32, 32).unwrap();
        let camera = Camera2d::default();
        let mut packed = Vec::new();
        let error = Err(SpriteRenderError::TooManySprites { actual: 2 });
        assert_eq!(batch.pack_into(&mut packed, camera, viewport, 1), error);
        assert!(packed.is_empty());
        batch.clip = Some(SpriteClipRect2d::new(0, 0, 32, 32));
        batch.pack_into(&mut packed, camera, viewport, 1).unwrap();
        assert_eq!(batch.pack_into(&mut packed, camera, viewport, 1), error);
        assert_eq!(packed.len(), 1);
    }

    #[test]
    fn large_layered_map_packs_only_the_window_as_the_camera_moves() {
        let mut textures = Assets::new();
        let region = region(&mut textures);
        let tiles = (0..4).rev().flat_map(|layer| {
            (0..128).flat_map(move |y| {
                (0..256).map(move |x| {
                    SpriteDraw::new(region)
                        .with_position([x as f32 + 0.5, y as f32 + 0.5])
                        .with_layer(layer)
                        .with_tint([1.0, 1.0, 1.0, (layer + 1) as f32 * 0.25])
                })
            })
        });
        let mut batch = prepare_sprite_batch(region.texture(), region.size(), tiles).unwrap();
        batch.clip = Some(SpriteClipRect2d::new(240, 120, 32, 16));
        let viewport = RenderViewport::new(0, 0, 512, 256).unwrap();
        for x in [128.0, 192.0] {
            let mut packed = Vec::new();
            batch
                .pack_into(&mut packed, Camera2d::new([x, 64.0], 2.0), viewport, 2048)
                .unwrap();
            assert_eq!(packed.len(), 4 * 16 * 8);
            let (layers, remainder) = packed.as_chunks::<128>();
            assert!(remainder.is_empty());
            for (layer, tiles) in layers.iter().enumerate() {
                assert_eq!(tiles[0].position, [x - 7.5, 60.5]);
                assert_eq!(tiles[127].position, [x + 7.5, 67.5]);
                assert!(
                    tiles
                        .iter()
                        .all(|tile| tile.tint[3] == (layer + 1) as f32 * 0.25)
                );
            }
        }
        assert_eq!(batch.len(), 131_072);
    }

    #[test]
    #[ignore = "requires a DX12 or Vulkan adapter"]
    fn offscreen_atlas_keeps_neighbour_texels_out_at_half_pixel_boundaries() {
        use yuyib_render::{ClearColor, OffscreenRenderer};

        let mut target = OffscreenRenderer::new(420, 460).unwrap();
        let mut textures = Assets::new();
        let size = TextureSize::new(192, 192).unwrap();
        let texture = Texture::new(size);
        let handle = textures.insert(texture.clone());
        let cell = TextureRegion::new(
            handle,
            size,
            PixelPoint { x: 96, y: 96 },
            TextureSize::new(24, 24).unwrap(),
        )
        .unwrap();
        let green = [0, 255, 0, 255];
        let red = [255, 0, 0, 255];
        let mut pixels = red.repeat(192 * 192);
        for y in 96..120 {
            pixels[4 * (y * 192 + 96)..4 * (y * 192 + 120)].copy_from_slice(&green.repeat(24));
        }
        let capture = target
            .render_and_capture_rgba8(ClearColor::linear(0., 0., 0., 1.), |frame| {
                let mut renderer = SpriteRenderer::new_for_frame(frame);
                let gpu = renderer
                    .upload_pixels_for_frame(frame, handle, &texture, &pixels)
                    .unwrap();
                // Every second row starts at a pixel centre. Cover both
                // orientations and require a seamless sheet of solid green.
                let batch = gpu
                    .prepare((0..28).flat_map(|y| (0..32).map(move |x| {
                        let scale = if x < 15 { 1. } else { -1. };
                        SpriteDraw::new(cell)
                            .with_position([x as f32 + 0.5, y as f32 + 0.5])
                            .with_size([scale; 2])
                    })))
                    .unwrap();
                renderer
                    .draw(frame, Camera2d::new([15.5, 14.], 16.5), &gpu, &batch)
                    .unwrap();
            })
            .unwrap();
        for (i, &pixel) in capture.pixels().as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(pixel, green, "atlas seam at ({}, {})", i % 420, i / 420);
        }
    }

    #[test]
    #[ignore = "requires a DX12 or Vulkan adapter"]
    fn offscreen_sprite_clip_preserves_atlas_sampling_and_restores_scissor() {
        use yuyib_render::{ClearColor, OffscreenRenderer};

        let mut target = OffscreenRenderer::new(20, 12).unwrap();
        let viewport = RenderViewport::new(2, 2, 16, 8).unwrap();
        let camera = Camera2d::new([10.0, -8.0], 2.0);
        let mut textures = Assets::new();
        let size = TextureSize::new(4, 1).unwrap();
        let texture = Texture::new(size);
        let atlas = textures.insert(texture.clone());
        let overlay = textures.insert(texture.clone());
        let draw = |handle| {
            SpriteDraw::new(TextureRegion::new(handle, size, PixelPoint::default(), size).unwrap())
        };
        let hidden = draw(atlas).with_position([6.5, -8.0]);
        let background = draw(atlas)
            .with_position(camera.position)
            .with_size([-8.0, 4.0]);
        let mut map = prepare_sprite_batch(atlas, size, [hidden, background]).unwrap();
        map.clip = Some(SpriteClipRect2d::new(5, 0, 9, 12));
        let mut skipped = prepare_sprite_batch(atlas, size, [hidden]).unwrap();
        skipped.clip = map.clip;
        let marker = prepare_sprite_batch(
            overlay,
            size,
            [draw(overlay)
                .with_position([12.0, -7.0])
                .with_size([2.0, 2.0])],
        )
        .unwrap();
        let black = [0, 0, 0, 255];
        let red = [255, 0, 0, 255];
        let green = [0, 255, 0, 255];
        let blue = [0, 0, 255, 255];
        let yellow = [255, 255, 0, 255];
        let pixels = [red, green, blue, yellow].concat();
        let capture = target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                frame
                    .with_viewport(viewport, |frame| {
                        let mut renderer = SpriteRenderer::new_for_frame(frame);
                        let huge = Texture::new(TextureSize::new(u32::MAX, u32::MAX).unwrap());
                        assert!(matches!(
                            renderer.upload_pixels_for_frame(frame, atlas, &huge, &[]),
                            Err(TextureUploadError::ByteSizeOverflow { .. })
                        ));
                        assert!(matches!(
                            renderer.upload_pixels_for_frame(frame, atlas, &texture, &[0; 15]),
                            Err(TextureUploadError::ByteLengthMismatch { expected: 16, .. })
                        ));
                        let upload = |handle, data: &[u8]| {
                            renderer
                                .upload_pixels_for_frame(frame, handle, &texture, data)
                                .unwrap()
                        };
                        let tiles = upload(atlas, &pixels);
                        let icon = upload(overlay, &red.repeat(4));
                        assert!(matches!(
                            renderer.draw(frame, camera, &icon, &skipped),
                            Err(SpriteRenderError::BatchTextureMismatch { .. })
                        ));
                        assert_eq!(
                            renderer.draw(frame, camera, &tiles, &skipped).unwrap(),
                            SpriteDrawStats::default()
                        );
                        assert!(renderer.uploads.iter().all(Option::is_none));
                        let stats = renderer
                            .draw_prepared_batches(
                                frame,
                                camera,
                                &[(&tiles, &map), (&tiles, &skipped), (&icon, &marker)],
                            )
                            .unwrap();
                        assert_eq!(
                            stats,
                            SpriteDrawStats {
                                sprites: 2,
                                draw_calls: 2
                            }
                        );
                    })
                    .unwrap();
            })
            .unwrap();
        let (rgba, remainder) = capture.pixels().as_chunks::<4>();
        assert!(remainder.is_empty());
        assert_eq!(rgba.len(), 20 * 12);
        for (i, &pixel) in rgba.iter().enumerate() {
            let (x, y) = (i % 20, i / 20);
            let expected = match (x, y) {
                (12..16, 6..10) => red,
                (5, 2..10) => yellow,
                (6..10, 2..10) => blue,
                (10..14, 2..10) => green,
                _ => black,
            };
            assert_eq!(pixel, expected, "pixel ({x}, {y})");
        }
    }

    #[test]
    fn projection_uses_downward_world_y_axis() {
        let projection = Camera2d::new([0.0, 0.0], 1.0)
            .projection([100, 50])
            .expect("valid camera");

        assert_eq!(projection[0], 0.02);
        assert_eq!(projection[5], -0.04);
    }

    #[test]
    fn camera_screen_world_conversion_round_trips_with_zoom() {
        let camera = Camera2d::new([100.0, 50.0], 2.0);
        let screen = [25.0, 75.0];
        let world = camera
            .screen_to_world(screen, [200, 100])
            .expect("valid coordinate");
        assert_eq!(world, [62.5, 62.5]);
        assert_eq!(
            camera
                .world_to_screen(world, [200, 100])
                .expect("valid coordinate"),
            screen
        );
    }
}
