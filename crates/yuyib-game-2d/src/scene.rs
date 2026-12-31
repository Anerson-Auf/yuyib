//! High-level composition of 2D extraction, texture residency and GPU drawing.

use std::{
    collections::{HashMap, VecDeque},
    error::Error,
    fmt,
};

use yuyib_2d::TextureHandle;
use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_image::DecodedImage;
use yuyib_render::{RenderFrame, wgpu};
use yuyib_render_2d::{
    Camera2d, GpuSpriteTexture, SpriteArrayError2d, SpriteDraw, SpriteRenderError, SpriteRenderer,
    TextureUploadError,
};

use crate::{
    SpriteExtractionLimits2d, SpriteViewport2d, SpriteViewportError, TileChunkConfig2d,
    TileChunkExtractError, TileMapError, TileViewport2d, VisibleSpriteExtractError,
    extract_view_sprites, extract_view_tiles,
};

mod lighting;
pub use lighting::{LitSceneError2d, LitSceneSnapshot2d, LitSceneStats2d};

/// Bounded GPU residency and per-frame upload policy for a [`Game2dScene`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextureCacheConfig2d {
    max_resident_textures: usize,
    max_pending_bytes: usize,
    upload_bytes_per_frame: usize,
}

impl TextureCacheConfig2d {
    /// Creates a texture cache policy with non-zero hard limits.
    ///
    /// # Errors
    ///
    /// Returns [`Game2dSceneConfigError`] when any limit is zero.
    pub const fn new(
        max_resident_textures: usize,
        max_pending_bytes: usize,
        upload_bytes_per_frame: usize,
    ) -> Result<Self, Game2dSceneConfigError> {
        if max_resident_textures == 0 {
            return Err(Game2dSceneConfigError::ZeroResidentTextures);
        }
        if max_pending_bytes == 0 {
            return Err(Game2dSceneConfigError::ZeroPendingBytes);
        }
        if upload_bytes_per_frame == 0 {
            return Err(Game2dSceneConfigError::ZeroUploadBudget);
        }
        Ok(Self {
            max_resident_textures,
            max_pending_bytes,
            upload_bytes_per_frame,
        })
    }

    /// Returns the maximum number of simultaneously resident GPU textures.
    #[must_use]
    pub const fn max_resident_textures(self) -> usize {
        self.max_resident_textures
    }

    /// Returns the maximum decoded bytes waiting for GPU publication.
    #[must_use]
    pub const fn max_pending_bytes(self) -> usize {
        self.max_pending_bytes
    }

    /// Returns the soft upload-byte budget for one rendered frame.
    #[must_use]
    pub const fn upload_bytes_per_frame(self) -> usize {
        self.upload_bytes_per_frame
    }
}

impl Default for TextureCacheConfig2d {
    fn default() -> Self {
        Self {
            max_resident_textures: 256,
            max_pending_bytes: 128 * 1024 * 1024,
            upload_bytes_per_frame: 16 * 1024 * 1024,
        }
    }
}

/// Hard extraction and draw limits for one 2D frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DrawBudget2d {
    sprites: usize,
    tiles: usize,
    draw_calls: usize,
}

impl DrawBudget2d {
    /// Creates a non-zero frame budget.
    ///
    /// # Errors
    ///
    /// Returns [`Game2dSceneConfigError`] when any limit is zero.
    pub const fn new(
        max_sprites: usize,
        max_tiles: usize,
        max_draw_calls: usize,
    ) -> Result<Self, Game2dSceneConfigError> {
        if max_sprites == 0 {
            return Err(Game2dSceneConfigError::ZeroSpriteBudget);
        }
        if max_tiles == 0 {
            return Err(Game2dSceneConfigError::ZeroTileBudget);
        }
        if max_draw_calls == 0 {
            return Err(Game2dSceneConfigError::ZeroDrawCallBudget);
        }
        Ok(Self {
            sprites: max_sprites,
            tiles: max_tiles,
            draw_calls: max_draw_calls,
        })
    }

    /// Returns the visible ordinary-sprite limit.
    #[must_use]
    pub const fn max_sprites(self) -> usize {
        self.sprites
    }

    /// Returns the visible tile limit.
    #[must_use]
    pub const fn max_tiles(self) -> usize {
        self.tiles
    }

    /// Returns the maximum texture batches submitted in one frame.
    #[must_use]
    pub const fn max_draw_calls(self) -> usize {
        self.draw_calls
    }
}

impl Default for DrawBudget2d {
    fn default() -> Self {
        Self {
            sprites: 65_536,
            tiles: 65_536,
            draw_calls: 2_048,
        }
    }
}

/// High-level 2D scene policies. All allocations remain explicitly bounded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Game2dSceneConfig {
    /// World camera used for culling and drawing.
    pub camera: Camera2d,
    /// GPU texture residency and upload policy.
    pub texture_cache: TextureCacheConfig2d,
    /// CPU extraction and GPU draw limits.
    pub draw_budget: DrawBudget2d,
    /// Tile traversal chunk dimensions.
    pub tile_chunk_size: [u32; 2],
}

impl Default for Game2dSceneConfig {
    fn default() -> Self {
        Self {
            camera: Camera2d::default(),
            texture_cache: TextureCacheConfig2d::default(),
            draw_budget: DrawBudget2d::default(),
            tile_chunk_size: [32, 32],
        }
    }
}

/// Invalid high-level scene policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Game2dSceneConfigError {
    /// No GPU texture could become resident.
    ZeroResidentTextures,
    /// No decoded texture could wait for upload.
    ZeroPendingBytes,
    /// The upload loop could never make progress.
    ZeroUploadBudget,
    /// Ordinary sprites could never be extracted.
    ZeroSpriteBudget,
    /// Tiles could never be extracted.
    ZeroTileBudget,
    /// No draw call could be submitted.
    ZeroDrawCallBudget,
}

impl fmt::Display for Game2dSceneConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid Game2dScene configuration: {self:?}")
    }
}

impl Error for Game2dSceneConfigError {}

struct PendingTexture {
    handle: TextureHandle,
    image: DecodedImage,
    bytes: usize,
}

/// End-to-end 2D scene facade over ECS extraction and the low-level sprite renderer.
pub struct Game2dScene {
    config: Game2dSceneConfig,
    mask: ViewMask,
    renderer: Option<SpriteRenderer>,
    light_renderer: Option<Box<yuyib_render_2d::LightRenderer2d>>,
    shadow_limits: crate::TileShadowLimits2d,
    resident: HashMap<TextureHandle, GpuSpriteTexture>,
    array_aliases: HashMap<TextureHandle, TextureHandle>,
    pending: VecDeque<PendingTexture>,
    pending_bytes: usize,
}

/// Owned painter-ordered draws, independent of the ECS world and GPU.
pub struct SceneSnapshot2d {
    size: [u32; 2],
    camera: Camera2d,
    sprites: usize,
    tiles: usize,
    draws: Vec<SpriteDraw>,
}

impl SceneSnapshot2d {
    /// Camera used for culling and projection in this frame.
    #[must_use]
    pub const fn camera(&self) -> Camera2d {
        self.camera
    }

    /// View dimensions in physical pixels.
    #[must_use]
    pub const fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Tiles and sprites in stable compositing order, before texture residency checks.
    #[must_use]
    pub fn draws(&self) -> &[SpriteDraw] {
        &self.draws
    }
}

impl Game2dScene {
    /// Creates an empty scene with explicit policies.
    #[must_use]
    pub fn new(config: Game2dSceneConfig) -> Self {
        Self {
            config,
            mask: ViewMask::ALL,
            renderer: None,
            light_renderer: None,
            shadow_limits: crate::TileShadowLimits2d::default(),
            resident: HashMap::new(),
            array_aliases: HashMap::new(),
            pending: VecDeque::new(),
            pending_bytes: 0,
        }
    }

    /// Filter sprites, tile maps and active tile levels before applying draw limits.
    #[must_use]
    pub fn with_view_mask(mut self, mask: ViewMask) -> Self {
        self.mask = mask;
        self
    }

    /// Change membership for future snapshots without clearing GPU resources.
    pub fn set_view_mask(&mut self, mask: ViewMask) {
        self.mask = mask;
    }

    /// Камера следующего кадра без извлечения сцены.
    #[must_use]
    pub const fn camera(&self) -> Camera2d {
        self.config.camera
    }

    /// Returns the mutable camera used by the next extraction and render.
    #[must_use]
    pub const fn camera_mut(&mut self) -> &mut Camera2d {
        &mut self.config.camera
    }

    /// Queues a decoded image for bounded upload on the render thread.
    ///
    /// The typed handle remains owned by the caller and can already be used by
    /// sprites. Until upload completes, draws referencing it are counted as
    /// `missing_texture_draws` rather than causing a panic.
    ///
    /// # Errors
    ///
    /// Returns [`TextureQueueError2d`] for duplicate handles or if the pending
    /// decoded-byte bound would be exceeded.
    pub fn queue_texture(
        &mut self,
        handle: TextureHandle,
        image: DecodedImage,
    ) -> Result<(), TextureQueueError2d> {
        if self.resident.contains_key(&handle)
            || self.array_aliases.contains_key(&handle)
            || self.pending.iter().any(|pending| pending.handle == handle)
        {
            return Err(TextureQueueError2d::AlreadyKnown);
        }
        let bytes = image.pixels().len();
        let next = self.pending_bytes.checked_add(bytes).ok_or(
            TextureQueueError2d::PendingBytesExceeded {
                maximum: self.config.texture_cache.max_pending_bytes,
            },
        )?;
        if next > self.config.texture_cache.max_pending_bytes {
            return Err(TextureQueueError2d::PendingBytesExceeded {
                maximum: self.config.texture_cache.max_pending_bytes,
            });
        }
        self.pending.push_back(PendingTexture {
            handle,
            image,
            bytes,
        });
        self.pending_bytes = next;
        Ok(())
    }

    /// Привязывает готовый GPU-массив как один резидентный ресурс.
    ///
    /// Передайте слои в порядке загрузки из `yuyib_render_texture` и пару
    /// `array.view().texture()`, `array.sampler()` с устройства кадра. Каждый
    /// [`TextureHandle`] остаётся обычным идентификатором в тайлах и спрайтах.
    /// Только соседние экземпляры одного массива объединяются в вызов отрисовки.
    /// Очередь декодированных изображений и её бюджет загрузки не затрагиваются.
    ///
    /// # Errors
    /// При занятом идентификаторе, нехватке места или ошибке
    /// [`SpriteRenderer::bind_texture_array`] ни один слой не публикуется.
    pub fn bind_texture_array(
        &mut self,
        frame: &RenderFrame<'_>,
        handles: &[TextureHandle],
        texture: &wgpu::Texture,
        sampler: &wgpu::Sampler,
    ) -> Result<(), TextureArrayBindError2d> {
        let maximum = self.config.texture_cache.max_resident_textures;
        if self.resident.len() >= maximum {
            return Err(TextureArrayBindError2d::ResidentLimit { maximum });
        }
        let renderer = self
            .renderer
            .get_or_insert_with(|| SpriteRenderer::new_for_frame(frame));
        let binding = renderer
            .bind_texture_array(handles, texture, sampler)
            .map_err(TextureArrayBindError2d::Array)?;
        for &handle in handles {
            if self.resident.contains_key(&handle) || self.array_aliases.contains_key(&handle) {
                return Err(TextureArrayBindError2d::AlreadyKnown(handle));
            }
        }
        if let Some(pending) = self
            .pending
            .iter()
            .find(|p| binding.layer_index(p.handle).is_some())
        {
            return Err(TextureArrayBindError2d::AlreadyKnown(pending.handle));
        }
        let primary = binding.asset();
        for &handle in &handles[1..] {
            self.array_aliases.insert(handle, primary);
        }
        self.resident.insert(primary, binding);
        Ok(())
    }

    fn primary(&self, handle: TextureHandle) -> TextureHandle {
        self.array_aliases.get(&handle).copied().unwrap_or(handle)
    }

    /// Removes a resident or pending texture and returns whether it was known.
    /// Удаление любого слоя освобождает весь массив и все его идентификаторы.
    pub fn remove_texture(&mut self, handle: TextureHandle) -> bool {
        if let Some(binding) = self.resident.remove(&self.primary(handle)) {
            for alias in &binding.assets()[1..] {
                self.array_aliases.remove(alias);
            }
            return true;
        }
        let Some(index) = self
            .pending
            .iter()
            .position(|pending| pending.handle == handle)
        else {
            return false;
        };
        if let Some(removed) = self.pending.remove(index) {
            self.pending_bytes = self.pending_bytes.saturating_sub(removed.bytes);
        }
        true
    }

    /// Число текстур на GPU. Один массив занимает одно место.
    #[must_use]
    pub fn resident_texture_count(&self) -> usize {
        self.resident.len()
    }

    /// Returns decoded images currently waiting for render-thread upload.
    #[must_use]
    pub fn pending_texture_count(&self) -> usize {
        self.pending.len()
    }

    /// Whether a new draw can upload at least one queued image without eviction.
    #[must_use]
    pub fn can_upload_pending(&self) -> bool {
        !self.pending.is_empty()
            && self.resident.len() < self.config.texture_cache.max_resident_textures
    }

    /// Extracts visible ECS sprites and tiles, uploads bounded texture work and draws.
    ///
    /// Tiles win equal-layer ties before ordinary sprites. Within each source,
    /// existing deterministic ordering is preserved. Adjacent draws using one
    /// texture become one instanced draw call.
    ///
    /// # Errors
    ///
    /// Returns [`Game2dSceneError`] when authored camera/viewport data is invalid,
    /// an extraction bound is exceeded, or GPU preparation/upload rejects data.
    pub fn render(
        &mut self,
        frame: &mut RenderFrame<'_>,
        world: &mut World,
    ) -> Result<Game2dSceneStats, Game2dSceneError> {
        let snapshot = self.extract_snapshot(world, frame.draw_size())?;
        self.draw_snapshot(frame, &snapshot)
    }

    /// Cull and sort against the target view without uploading textures or drawing.
    /// Maps with [`crate::TileQueryCache2d`] skip empty cells through their occupancy index.
    ///
    /// # Errors
    /// Rejects invalid camera data and over-budget sprite or tile extraction.
    pub fn extract_snapshot(
        &self,
        world: &mut World,
        size: [u32; 2],
    ) -> Result<SceneSnapshot2d, Game2dSceneError> {
        let (sprite_viewport, tile_viewport) = self.viewports(size)?;
        let sprites = extract_view_sprites(
            world,
            sprite_viewport,
            SpriteExtractionLimits2d::new(self.config.draw_budget.sprites)
                .map_err(|_| Game2dSceneError::InvalidInternalPolicy)?,
            self.mask,
        )?;
        let tiles = extract_view_tiles(
            world,
            tile_viewport,
            TileChunkConfig2d::new(self.config.tile_chunk_size, self.config.draw_budget.tiles)
                .map_err(|_| Game2dSceneError::InvalidInternalPolicy)?,
            self.mask,
        )?;

        let tile_count = tiles.len();
        let mut draws = tiles.draws;
        draws.reserve_exact(sprites.sprite_count());
        for batch in sprites.batches() {
            draws.extend_from_slice(batch.draws());
        }
        // Оба диапазона упорядочены. На общем слое тайлы остаются перед спрайтами.
        if tile_count > 0
            && draws
                .get(tile_count)
                .is_some_and(|s| s.layer < draws[tile_count - 1].layer)
        {
            draws.sort_by_key(|draw| draw.layer);
        }
        Ok(SceneSnapshot2d {
            size,
            camera: self.config.camera,
            sprites: sprites.sprite_count(),
            tiles: tile_count,
            draws,
        })
    }

    /// Submit an extracted view without accessing ECS. Texture handles must
    /// refer to the same asset store as the textures queued on this scene.
    ///
    /// # Errors
    /// Rejects a resized viewport or incompatible budgets before uploading.
    /// Texture upload and renderer failures retain their underlying errors.
    pub fn draw_snapshot(
        &mut self,
        frame: &mut RenderFrame<'_>,
        snapshot: &SceneSnapshot2d,
    ) -> Result<Game2dSceneStats, Game2dSceneError> {
        self.submit_snapshot(frame, snapshot, false)
    }

    fn submit_snapshot(
        &mut self,
        frame: &mut RenderFrame<'_>,
        snapshot: &SceneSnapshot2d,
        require_complete: bool,
    ) -> Result<Game2dSceneStats, Game2dSceneError> {
        if snapshot.size != frame.draw_size()
            || snapshot.sprites > self.config.draw_budget.sprites
            || snapshot.tiles > self.config.draw_budget.tiles
        {
            return Err(Game2dSceneError::IncompatibleSnapshot);
        }
        if self.renderer.is_none() {
            self.renderer = Some(SpriteRenderer::new_for_frame(frame));
        }
        let mut stats = self.upload_pending(frame)?;
        stats.visible_sprites = snapshot.sprites;
        stats.visible_tiles = snapshot.tiles;
        self.draw_batches(
            frame,
            snapshot.camera,
            &snapshot.draws,
            &mut stats,
            require_complete,
        )?;
        Ok(stats)
    }

    fn upload_pending(
        &mut self,
        frame: &RenderFrame<'_>,
    ) -> Result<Game2dSceneStats, Game2dSceneError> {
        let mut stats = Game2dSceneStats::default();
        let mut uploaded_bytes = 0_usize;
        while self.resident.len() < self.config.texture_cache.max_resident_textures {
            let Some(next) = self.pending.front() else {
                break;
            };
            let exceeds_budget = uploaded_bytes
                .checked_add(next.bytes)
                .is_none_or(|bytes| bytes > self.config.texture_cache.upload_bytes_per_frame);
            if exceeds_budget && stats.uploaded_textures > 0 {
                break;
            }
            let Some(next) = self.pending.pop_front() else {
                break;
            };
            self.pending_bytes = self.pending_bytes.saturating_sub(next.bytes);
            let texture = self
                .renderer
                .as_ref()
                .ok_or(Game2dSceneError::InvalidInternalPolicy)?
                .upload_rgba8_for_frame(frame, next.handle, &next.image)?;
            uploaded_bytes = uploaded_bytes.saturating_add(next.bytes);
            stats.uploaded_textures += 1;
            self.resident.insert(next.handle, texture);
        }
        stats.uploaded_bytes = uploaded_bytes;
        stats.pending_textures = self.pending.len();
        stats.resident_textures = self.resident.len();
        Ok(stats)
    }

    fn viewports(
        &self,
        surface: [u32; 2],
    ) -> Result<(SpriteViewport2d, TileViewport2d), Game2dSceneError> {
        let (origin, size) = self.config.camera.viewport(surface)?;
        Ok((
            SpriteViewport2d::new(origin, size)?,
            TileViewport2d::new(origin, size)?,
        ))
    }

    fn draw_batches(
        &mut self,
        frame: &mut RenderFrame<'_>,
        camera: Camera2d,
        draws: &[SpriteDraw],
        stats: &mut Game2dSceneStats,
        require_complete: bool,
    ) -> Result<(), Game2dSceneError> {
        let mut jobs = Vec::new();
        let mut start = 0;
        while start < draws.len() {
            let texture_handle = self.primary(draws[start].region.texture());
            let Some(texture) = self.resident.get(&texture_handle) else {
                stats.missing_texture_draws += 1;
                start += 1;
                continue;
            };
            if jobs.len() == self.config.draw_budget.draw_calls {
                stats.budget_limited_draws += draws.len() - start;
                break;
            }
            let batch = texture.prepare_ordered_run(&draws[start..])?;
            start += batch.len();
            jobs.push((texture, batch));
        }
        if jobs.is_empty()
            || (require_complete
                && (stats.missing_texture_draws > 0 || stats.budget_limited_draws > 0))
        {
            return Ok(());
        }
        let renderer = self
            .renderer
            .as_mut()
            .ok_or(Game2dSceneError::InvalidInternalPolicy)?;
        let prepared: Vec<_> = jobs
            .iter()
            .map(|(texture, batch)| (*texture, batch))
            .collect();
        let submitted = renderer.draw_prepared_batches(frame, camera, &prepared)?;
        stats.draw_calls = submitted.draw_calls as usize;
        stats.drawn_sprites += submitted.sprites as usize;
        Ok(())
    }
}

impl Default for Game2dScene {
    fn default() -> Self {
        Self::new(Game2dSceneConfig::default())
    }
}

/// Observable work and degradation for one high-level 2D render.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Game2dSceneStats {
    /// Ordinary sprites intersecting the camera viewport.
    pub visible_sprites: usize,
    /// Tiles intersecting the camera viewport.
    pub visible_tiles: usize,
    /// Instances submitted to the GPU.
    pub drawn_sprites: usize,
    /// Texture batches submitted to the GPU.
    pub draw_calls: usize,
    /// Draws skipped because their texture is not resident yet.
    pub missing_texture_draws: usize,
    /// Draws skipped after exhausting the draw-call budget.
    pub budget_limited_draws: usize,
    /// Textures uploaded during this frame.
    pub uploaded_textures: usize,
    /// Decoded bytes uploaded during this frame.
    pub uploaded_bytes: usize,
    /// Textures still waiting for upload.
    pub pending_textures: usize,
    /// Textures resident after this frame.
    pub resident_textures: usize,
}

/// Ошибка регистрации готового массива в [`Game2dScene`].
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum TextureArrayBindError2d {
    /// Нет свободного места для ещё одной GPU-текстуры.
    ResidentLimit {
        /// Лимит физических текстур, включая массивы.
        maximum: usize,
    },
    /// Слой уже зарегистрирован или ожидает загрузки.
    AlreadyKnown(TextureHandle),
    /// Некорректные слои или GPU-ресурсы.
    Array(SpriteArrayError2d),
}

impl fmt::Display for TextureArrayBindError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ResidentLimit { maximum } => {
                write!(f, "2D scene texture limit {maximum} reached")
            }
            Self::AlreadyKnown(handle) => write!(f, "2D scene already knows {handle:?}"),
            Self::Array(error) => error.fmt(f),
        }
    }
}

impl Error for TextureArrayBindError2d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Array(error) => Some(error),
            _ => None,
        }
    }
}

/// Failure to admit decoded texture work into a scene cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextureQueueError2d {
    /// This handle is already pending or resident.
    AlreadyKnown,
    /// Adding the image would exceed the decoded pending-byte limit.
    PendingBytesExceeded {
        /// Configured maximum decoded pending bytes.
        maximum: usize,
    },
}

impl fmt::Display for TextureQueueError2d {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "could not queue 2D texture: {self:?}")
    }
}

impl Error for TextureQueueError2d {}

/// Failure in high-level 2D extraction, upload or drawing.
#[derive(Debug)]
pub enum Game2dSceneError {
    /// Re-extract for the current viewport dimensions and scene budgets.
    IncompatibleSnapshot,
    /// Ordinary sprite culling failed.
    SpriteExtraction(VisibleSpriteExtractError),
    /// Camera-derived ordinary-sprite viewport was invalid.
    SpriteViewport(SpriteViewportError),
    /// Tile extraction failed.
    TileExtraction(TileChunkExtractError),
    /// Camera-derived tile viewport was invalid.
    TileViewport(TileMapError),
    /// GPU upload rejected decoded image data.
    TextureUpload(TextureUploadError),
    /// Batch preparation or drawing failed.
    SpriteRender(SpriteRenderError),
    /// An invariant guaranteed by the public default/constructors was bypassed.
    InvalidInternalPolicy,
}

impl fmt::Display for Game2dSceneError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IncompatibleSnapshot => {
                formatter.write_str("2D snapshot does not fit the active view or extraction budget")
            }
            Self::SpriteExtraction(error) => {
                write!(formatter, "2D sprite extraction failed: {error}")
            }
            Self::SpriteViewport(error) => write!(formatter, "2D sprite viewport failed: {error}"),
            Self::TileExtraction(error) => write!(formatter, "2D tile extraction failed: {error}"),
            Self::TileViewport(error) => write!(formatter, "2D tile viewport failed: {error}"),
            Self::TextureUpload(error) => write!(formatter, "2D texture upload failed: {error}"),
            Self::SpriteRender(error) => write!(formatter, "2D sprite rendering failed: {error}"),
            Self::InvalidInternalPolicy => {
                formatter.write_str("invalid internal Game2dScene policy")
            }
        }
    }
}

impl Error for Game2dSceneError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::SpriteExtraction(error) => Some(error),
            Self::SpriteViewport(error) => Some(error),
            Self::TileExtraction(error) => Some(error),
            Self::TileViewport(error) => Some(error),
            Self::TextureUpload(error) => Some(error),
            Self::SpriteRender(error) => Some(error),
            Self::IncompatibleSnapshot | Self::InvalidInternalPolicy => None,
        }
    }
}

impl From<VisibleSpriteExtractError> for Game2dSceneError {
    fn from(value: VisibleSpriteExtractError) -> Self {
        Self::SpriteExtraction(value)
    }
}

impl From<SpriteViewportError> for Game2dSceneError {
    fn from(value: SpriteViewportError) -> Self {
        Self::SpriteViewport(value)
    }
}

impl From<TileChunkExtractError> for Game2dSceneError {
    fn from(value: TileChunkExtractError) -> Self {
        Self::TileExtraction(value)
    }
}

impl From<TileMapError> for Game2dSceneError {
    fn from(value: TileMapError) -> Self {
        Self::TileViewport(value)
    }
}

impl From<TextureUploadError> for Game2dSceneError {
    fn from(value: TextureUploadError) -> Self {
        Self::TextureUpload(value)
    }
}

impl From<SpriteRenderError> for Game2dSceneError {
    fn from(value: SpriteRenderError) -> Self {
        Self::SpriteRender(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_policies_reject_inert_limits() {
        assert_eq!(
            TextureCacheConfig2d::new(0, 1, 1),
            Err(Game2dSceneConfigError::ZeroResidentTextures)
        );
        assert_eq!(
            TextureCacheConfig2d::new(1, 0, 1),
            Err(Game2dSceneConfigError::ZeroPendingBytes)
        );
        assert_eq!(
            TextureCacheConfig2d::new(1, 1, 0),
            Err(Game2dSceneConfigError::ZeroUploadBudget)
        );
        assert_eq!(
            DrawBudget2d::new(0, 1, 1),
            Err(Game2dSceneConfigError::ZeroSpriteBudget)
        );
        assert_eq!(
            DrawBudget2d::new(1, 0, 1),
            Err(Game2dSceneConfigError::ZeroTileBudget)
        );
        assert_eq!(
            DrawBudget2d::new(1, 1, 0),
            Err(Game2dSceneConfigError::ZeroDrawCallBudget)
        );
    }

    #[test]
    fn empty_scene_has_no_hidden_residency() {
        let scene = Game2dScene::default();
        assert_eq!(scene.resident_texture_count(), 0);
        assert_eq!(scene.pending_texture_count(), 0);
    }
}
