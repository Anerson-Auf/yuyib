//! ECS-facing 2D sprite extraction.
//!
//! [`Sprite2d`] belongs on a gameplay entity; [`extract_sprites`] converts the
//! complete ECS state into renderer-facing [`SpriteDraw`] batches, while
//! [`extract_visible_sprites_2d`] builds a bounded viewport-culled snapshot.
//! Extraction is deliberately CPU-only. GPU uploads and render passes remain
//! the responsibility of `yuyib-render-2d`.
//!
//! Add [`TileQueryCache2d`] to a map or level entity to index occupied cells
//! for camera extraction, regional collision queries and kinematic steps.
//! [`TileLevels2d::with_saves`] сохраняет отличия от исходных карт между запусками.
//! Формат блока и бюджеты загрузки описаны в [`TileSaveLimits2d`].
//! [`TileNavGrid2d`] учитывает правки этажей и временные препятствия при поиске пути.
//! [`Game2dScene::render_lit`] освещает мир с тенями от стен активного этажа.
//! С фичей `rapier2d` компонент `TileRapier2d` синхронизирует стены активного этажа
//! с работающим миром. Пример `rapier_tiles_2d` проверяет движение и отмену правок.
//! [`Game2dScene::bind_texture_array`] объединяет соседние тайлы и спрайты из разных
//! слоёв массива. Пример `sprite_array_2d` сравнивает каждый пиксель с отдельными D2.
//!
//! # Painter-order guarantee
//!
//! Sprites are sorted by ascending [`Sprite2d::layer`]. Equal layers use the
//! entity's full generational ID as a deterministic tie-breaker. Batches only
//! join *adjacent* sprites using the same texture. Consequently a texture may
//! produce more than one batch in a frame, but a texture change never moves a
//! sprite across another sprite's painter order.
//!
//! ```
//! use yuyib_ecs::prelude::*;
//! use yuyib_game_2d::{Sprite2d, extract_sprites};
//!
//! # use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
//! # use yuyib_assets::Assets;
//! # let mut textures = Assets::new();
//! # let size = TextureSize::new(1, 1).unwrap();
//! # let texture = textures.insert(Texture::new(size));
//! # let region = TextureRegion::new(texture, size, PixelPoint::default(), size).unwrap();
//! let mut world = World::new();
//! world.spawn(Sprite2d::new(region).with_position([48.0, 64.0]));
//!
//! let extracted = extract_sprites(&mut world);
//! assert_eq!(extracted.sprite_count(), 1);
//! ```

#![forbid(unsafe_code)]

mod animator;
mod batch;
mod cache;
mod composer;
mod fog;
mod levels;
mod nav;
#[cfg(feature = "rapier2d")]
mod rapier_tiles;
mod scene;
mod vector;

pub use animator::{
    Cardinal2d, CardinalClipPolicy2d, SpriteAnimator2d, SpriteAnimatorError2d, SpriteFacing2d,
    VelocityFacingPolicy2d, VelocityFacingPose2d, apply_cardinal_clips_2d,
    apply_velocity_facing_2d, resolve_cardinal_clips_2d, resolve_velocity_facing_2d,
    step_sprite_animators_2d,
};
pub use batch::{
    SpriteBatch2d, SpriteBatch2dConfig, SpriteBatch2dConfigError, SpriteBatch2dError,
    SpriteBatch2dStats, SpriteInstance2d,
};
pub use cache::shadows::{TileShadowLimits2d, TileShadowStats2d};
pub use cache::{
    TileCacheError2d, TileCacheLimits2d, TileCacheStats2d, TileQueryCache2d,
    extract_tile_collisions_in_2d,
};
pub use composer::{TileMapComposer2d, TileMapComposerError2d, TileStamp2d};
pub use fog::{
    TileFog2d, TileFogError2d, TileFogLimits2d, TileFogSaveError2d, TileFogStats2d,
    TileVisibility2d, TileVision2d,
};
pub use levels::{
    TileCellChange2d, TileChanges2d, TileEdit2d, TileEditError2d, TileEditLimits2d, TileLevel2d,
    TileLevelError2d, TileLevelHit2d, TileLevels2d, TileSaveError2d, TileSaveLimits2d,
};
pub use nav::{
    TileNavError2d, TileNavGrid2d, TileNavLimits2d, TileNavOutcome2d, TileNavSearch2d,
    TileNavStats2d, TileNavSync2d, TileNavUpdateError2d,
};
#[cfg(feature = "rapier2d")]
pub use rapier_tiles::{TileRapier2d, TileRapierError2d, TileRapierLimits2d, TileRapierSync2d};
pub use scene::{
    DrawBudget2d, Game2dScene, Game2dSceneConfig, Game2dSceneConfigError, Game2dSceneError,
    Game2dSceneStats, LitSceneError2d, LitSceneSnapshot2d, LitSceneStats2d, SceneSnapshot2d,
    TextureArrayBindError2d, TextureCacheConfig2d, TextureQueueError2d,
};
pub use vector::{
    Decal2d, ExtractedVectorShapes2d, Layer2d, Particle2d, ParticleEmitter2d, VectorShape2d,
    extract_vector_shapes_2d, step_vector_particles_2d,
};
pub use yuyib_animation::{
    AnimationError, AnimationSet, AnimationStateDef, AnimationStateMachine, PlayOutcome,
};

use std::{sync::Arc, time::Duration};

use yuyib_2d::{
    AnimationAdvance, SpriteAnimation, SpriteAnimationState, TextureHandle, TextureRegion,
};
use yuyib_ecs::{bevy_ecs::entity::Entity, prelude::*};
use yuyib_physics::{
    Aabb2d, KinematicAabbMove2d, KinematicAabbMoveError, KinematicAabbMoveLimits2d,
    PhysicsConfigError, StaticAabb2d, Vec2, resolve_kinematic_aabb_2d,
};
use yuyib_render_2d::SpriteDraw;

/// An ECS component describing one 2D sprite in world space.
///
/// Coordinates use the renderer's screen-like convention: world Y grows
/// downward, and positive [`rotation_radians`](Self::rotation_radians) rotates
/// clockwise. [`size`](Self::size) is measured in world units; a negative axis
/// mirrors the sprite on that axis.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Sprite2d {
    /// Validated source rectangle in a texture asset.
    pub region: TextureRegion,
    /// World-space centre position.
    pub position: [f32; 2],
    /// World-space width and height. Negative values mirror the sprite.
    pub size: [f32; 2],
    /// Clockwise rotation in radians because world Y grows downward.
    pub rotation_radians: f32,
    /// Straight-alpha tint multiplied with sampled texture colour.
    pub tint: [f32; 4],
    /// Painter order. Higher layers are rendered after lower layers.
    pub layer: i32,
}

impl Sprite2d {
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

    /// Sets clockwise rotation in radians.
    #[must_use]
    pub const fn with_rotation(mut self, rotation_radians: f32) -> Self {
        self.rotation_radians = rotation_radians;
        self
    }

    /// Sets the sprite's straight-alpha tint.
    #[must_use]
    pub const fn with_tint(mut self, tint: [f32; 4]) -> Self {
        self.tint = tint;
        self
    }

    /// Sets the painter-order layer.
    #[must_use]
    pub const fn with_layer(mut self, layer: i32) -> Self {
        self.layer = layer;
        self
    }

    /// Converts this component to the renderer's user-facing draw type.
    #[must_use]
    pub const fn to_draw(self) -> SpriteDraw {
        SpriteDraw {
            region: self.region,
            position: self.position,
            size: self.size,
            rotation_radians: self.rotation_radians,
            tint: self.tint,
            layer: self.layer,
        }
    }
}

/// One ordered, single-texture group ready for `prepare_sprite_batch`.
///
/// Multiple groups may refer to the same texture when other textures appear
/// between them in painter order. Do not merge those groups: doing so changes
/// the visual result for transparent sprites.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteDrawBatch {
    texture: TextureHandle,
    draws: Vec<SpriteDraw>,
}

impl SpriteDrawBatch {
    /// Returns the texture used by every draw in this batch.
    #[must_use]
    pub const fn texture(&self) -> TextureHandle {
        self.texture
    }

    /// Returns draws in the exact painter order for this batch.
    #[must_use]
    pub fn draws(&self) -> &[SpriteDraw] {
        &self.draws
    }

    /// Returns the number of draws in this batch.
    #[must_use]
    pub fn len(&self) -> usize {
        self.draws.len()
    }

    /// Returns whether the batch contains no draws.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }
}

/// Renderer-facing 2D snapshot extracted from an ECS [`World`].
///
/// The snapshot owns its draws, so it can safely outlive mutable gameplay
/// updates until the render phase begins.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtractedSprites {
    batches: Vec<SpriteDrawBatch>,
    sprite_count: usize,
}

impl ExtractedSprites {
    /// Returns texture groups in global painter order.
    #[must_use]
    pub fn batches(&self) -> &[SpriteDrawBatch] {
        &self.batches
    }

    /// Returns how many sprite components were extracted.
    #[must_use]
    pub const fn sprite_count(&self) -> usize {
        self.sprite_count
    }

    /// Returns whether no sprite components were extracted.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.sprite_count == 0
    }
}

/// A finite, positive world-space rectangle for ordinary sprite culling.
///
/// The rectangle uses the screen-like convention shared by [`Sprite2d`]:
/// `origin` is its top-left corner and world Y grows downward. A sprite that
/// merely touches an edge is outside; this makes neighbouring viewports form
/// non-overlapping half-open ranges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteViewport2d {
    origin: [f32; 2],
    size: [f32; 2],
}

impl SpriteViewport2d {
    /// Creates a finite viewport with positive dimensions and finite end point.
    ///
    /// # Errors
    ///
    /// Returns [`SpriteViewportError`] when an input is non-finite, a dimension
    /// is not positive, or adding the size to the origin would overflow.
    pub fn new(origin: [f32; 2], size: [f32; 2]) -> Result<Self, SpriteViewportError> {
        if !origin.iter().all(|value| value.is_finite()) {
            return Err(SpriteViewportError::NonFiniteOrigin);
        }
        if !size.iter().all(|value| value.is_finite() && *value > 0.0) {
            return Err(SpriteViewportError::InvalidSize);
        }
        if !(origin[0] + size[0]).is_finite() || !(origin[1] + size[1]).is_finite() {
            return Err(SpriteViewportError::EndOverflow);
        }
        Ok(Self { origin, size })
    }

    /// Returns the top-left world-space corner.
    #[must_use]
    pub const fn origin(self) -> [f32; 2] {
        self.origin
    }

    /// Returns the positive world-space width and height.
    #[must_use]
    pub const fn size(self) -> [f32; 2] {
        self.size
    }

    /// Tests whether a finite sprite draw intersects this viewport.
    ///
    /// The test uses the draw's conservative rotated AABB, so it can keep a
    /// sprite that is just outside the viewport. That is intentional: culling
    /// must never hide pixels that could be visible. A draw touching only an
    /// edge is excluded, matching [`Self::new`]'s half-open viewport contract.
    ///
    /// # Errors
    ///
    /// Returns [`SpriteCullingError2d`] when the draw contains non-finite
    /// geometry or its derived rotated bounds are non-finite.
    pub fn intersects_draw(self, draw: SpriteDraw) -> Result<bool, SpriteCullingError2d> {
        if !draw.position.iter().all(|value| value.is_finite())
            || !draw.size.iter().all(|value| value.is_finite())
            || !draw.rotation_radians.is_finite()
        {
            return Err(SpriteCullingError2d::InvalidGeometry);
        }

        let half_width = draw.size[0].abs() * 0.5;
        let half_height = draw.size[1].abs() * 0.5;
        let cosine = draw.rotation_radians.cos().abs();
        let sine = draw.rotation_radians.sin().abs();
        let extent_x = cosine * half_width + sine * half_height;
        let extent_y = sine * half_width + cosine * half_height;
        let left = draw.position[0] - extent_x;
        let right = draw.position[0] + extent_x;
        let top = draw.position[1] - extent_y;
        let bottom = draw.position[1] + extent_y;
        if ![
            half_width,
            half_height,
            cosine,
            sine,
            extent_x,
            extent_y,
            left,
            right,
            top,
            bottom,
        ]
        .iter()
        .all(|value| value.is_finite())
        {
            return Err(SpriteCullingError2d::InvalidGeometry);
        }

        let viewport_end = self.end();
        Ok(right > self.origin[0]
            && left < viewport_end[0]
            && bottom > self.origin[1]
            && top < viewport_end[1])
    }

    fn end(self) -> [f32; 2] {
        [self.origin[0] + self.size[0], self.origin[1] + self.size[1]]
    }
}

/// Invalid [`SpriteViewport2d`] authoring input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteViewportError {
    /// At least one origin coordinate was `NaN` or infinite.
    NonFiniteOrigin,
    /// At least one size coordinate was `NaN`, infinite, zero or negative.
    InvalidSize,
    /// Adding size to origin did not produce a finite viewport endpoint.
    EndOverflow,
}

impl std::fmt::Display for SpriteViewportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid sprite viewport: {self:?}")
    }
}

impl std::error::Error for SpriteViewportError {}

/// A sprite draw could not be safely tested against a [`SpriteViewport2d`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteCullingError2d {
    /// Position, size, rotation, or a derived rotated AABB was `NaN` or infinite.
    InvalidGeometry,
}

impl std::fmt::Display for SpriteCullingError2d {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid sprite culling input: {self:?}")
    }
}

impl std::error::Error for SpriteCullingError2d {}

/// Validated maximum for one viewport-culled sprite snapshot.
///
/// The limit covers visible sprites, not the total entity count inspected by
/// the ECS query. It bounds all snapshot draws and batches returned by
/// [`extract_visible_sprites_2d`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpriteExtractionLimits2d {
    max_visible_sprites: usize,
}

impl SpriteExtractionLimits2d {
    /// Creates a positive visible-sprite limit.
    ///
    /// # Errors
    ///
    /// Returns [`SpriteExtractionLimitsError::ZeroVisibleSpriteLimit`] when
    /// `max_visible_sprites` is zero.
    pub const fn new(max_visible_sprites: usize) -> Result<Self, SpriteExtractionLimitsError> {
        if max_visible_sprites == 0 {
            return Err(SpriteExtractionLimitsError::ZeroVisibleSpriteLimit);
        }
        Ok(Self {
            max_visible_sprites,
        })
    }

    /// Returns the maximum visible sprites this extractor may snapshot.
    #[must_use]
    pub const fn max_visible_sprites(self) -> usize {
        self.max_visible_sprites
    }
}

impl Default for SpriteExtractionLimits2d {
    fn default() -> Self {
        // This constant satisfies the constructor invariant.
        Self {
            max_visible_sprites: 65_536,
        }
    }
}

/// Invalid [`SpriteExtractionLimits2d`] authoring input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteExtractionLimitsError {
    /// The visible-sprite maximum was zero.
    ZeroVisibleSpriteLimit,
}

impl std::fmt::Display for SpriteExtractionLimitsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid sprite extraction limits: {self:?}")
    }
}

impl std::error::Error for SpriteExtractionLimitsError {}

/// Failure while extracting a viewport-culled [`Sprite2d`] snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VisibleSpriteExtractError {
    /// A component had non-finite position, size, rotation or derived AABB.
    InvalidSpriteGeometry {
        /// Entity that owns the invalid component.
        entity: Entity,
    },
    /// The visible snapshot would exceed its configured allocation budget.
    VisibleSpriteLimitExceeded {
        /// Configured maximum number of visible sprites.
        maximum: usize,
    },
}

impl std::fmt::Display for VisibleSpriteExtractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "visible sprite extraction failed: {self:?}")
    }
}

impl std::error::Error for VisibleSpriteExtractError {}

fn batches_from_ordered_sprite_draws(extracted: Vec<(u64, SpriteDraw)>) -> ExtractedSprites {
    let mut extracted = extracted;
    extracted.sort_by_key(|(entity_bits, draw)| (draw.layer, *entity_bits));
    let sprite_count = extracted.len();
    let mut batches: Vec<SpriteDrawBatch> = Vec::new();

    for (_, draw) in extracted {
        let texture = draw.region.texture();
        match batches.last_mut() {
            Some(batch) if batch.texture == texture => batch.draws.push(draw),
            _ => {
                batches.push(SpriteDrawBatch {
                    texture,
                    draws: vec![draw],
                });
            }
        }
    }

    ExtractedSprites {
        batches,
        sprite_count,
    }
}

/// Extracts [`Sprite2d`] components on any visible layer into ordered texture groups.
///
/// Needs mutable world access because Bevy ECS query
/// state is initialized lazily. It does not mutate any gameplay component or
/// resource.
#[must_use]
pub fn extract_sprites(world: &mut World) -> ExtractedSprites {
    let extracted: Vec<(u64, SpriteDraw)> = world
        .query::<(Entity, &Sprite2d, Option<&ViewMask>)>()
        .iter(world)
        .filter(|(_, _, member)| ViewMask::ALL.sees(*member))
        .map(|(entity, sprite, _)| (entity.to_bits(), sprite.to_draw()))
        .collect();
    batches_from_ordered_sprite_draws(extracted)
}

/// Extracts a bounded, viewport-visible [`Sprite2d`] snapshot.
///
/// Every sprite uses a conservative rotated AABB. Negative sizes mirror the
/// draw but use their absolute dimensions for culling. The output preserves the
/// same layer/entity painter order and adjacent-only texture batching as
/// [`extract_sprites`]. A sprite touching only a viewport edge is excluded.
///
/// This is CPU culling only: it performs no camera transform, GPU upload,
/// occlusion test, spatial index lookup, or texture residency management.
///
/// # Errors
///
/// Returns [`VisibleSpriteExtractError::InvalidSpriteGeometry`] for non-finite
/// component geometry or a non-finite derived AABB. Returns
/// [`VisibleSpriteExtractError::VisibleSpriteLimitExceeded`] before adding a
/// draw beyond `limits`, so it does not construct an unbounded snapshot.
pub fn extract_visible_sprites_2d(
    world: &mut World,
    viewport: SpriteViewport2d,
    limits: SpriteExtractionLimits2d,
) -> Result<ExtractedSprites, VisibleSpriteExtractError> {
    extract_view_sprites(world, viewport, limits, ViewMask::ALL)
}

fn extract_view_sprites(
    world: &mut World,
    viewport: SpriteViewport2d,
    limits: SpriteExtractionLimits2d,
    mask: ViewMask,
) -> Result<ExtractedSprites, VisibleSpriteExtractError> {
    let mut visible = Vec::new();
    let mut query = world.query::<(Entity, &Sprite2d, Option<&ViewMask>)>();
    for (entity, sprite, member) in query.iter(world) {
        if !mask.sees(member) {
            continue;
        }
        let intersects = viewport
            .intersects_draw(sprite.to_draw())
            .map_err(|_| VisibleSpriteExtractError::InvalidSpriteGeometry { entity })?;
        if !intersects {
            continue;
        }
        if visible.len() == limits.max_visible_sprites {
            return Err(VisibleSpriteExtractError::VisibleSpriteLimitExceeded {
                maximum: limits.max_visible_sprites,
            });
        }
        visible.push((entity.to_bits(), sprite.to_draw()));
    }
    Ok(batches_from_ordered_sprite_draws(visible))
}

/// Mutable ECS animation state linked to an existing [`Sprite2d`] component.
///
/// [`SpriteAnimation`] frames already carry [`TextureRegion`] values, so this
/// supports both atlas regions and separate texture files without a second
/// format. Image decode, asset streaming and GPU upload remain external.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct AnimatedSprite2d {
    animation: SpriteAnimation,
    state: SpriteAnimationState,
    playing: bool,
}

impl AnimatedSprite2d {
    /// Creates a playing animation at its first source frame.
    #[must_use]
    pub fn new(animation: SpriteAnimation) -> Self {
        Self {
            state: animation.state(),
            animation,
            playing: true,
        }
    }
    /// Returns immutable authored frames/playback data.
    #[must_use]
    pub const fn animation(&self) -> &SpriteAnimation {
        &self.animation
    }
    /// Returns current deterministic playback state.
    #[must_use]
    pub const fn state(&self) -> &SpriteAnimationState {
        &self.state
    }
    /// Returns whether this component advances when stepped.
    #[must_use]
    pub const fn is_playing(&self) -> bool {
        self.playing
    }
    /// Sets playback without resetting the frame.
    pub const fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
    }
    /// Restarts from frame zero and resumes playback.
    pub const fn restart(&mut self) {
        self.state.reset();
        self.playing = true;
    }

    /// Replaces authored frames and restarts from the first frame.
    pub fn replace_animation(&mut self, animation: SpriteAnimation) {
        self.state = animation.state();
        self.animation = animation;
        self.playing = true;
    }
}

/// Observable transition emitted by [`step_sprite_animations_2d`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteAnimationEvent2d {
    /// The sprite region changed to a new source frame.
    FrameChanged {
        /// Entity whose [`Sprite2d::region`] changed.
        entity: Entity,
    },
    /// A once animation reached its final frame and stopped advancing.
    Finished {
        /// Entity whose once animation finished.
        entity: Entity,
    },
}

/// Advances every animated sprite by caller-supplied simulation time.
///
/// The current visible region is copied into [`Sprite2d`] even for zero delta,
/// so spawning an animation with any atlas/standalone first frame becomes
/// renderable immediately. Returned events are sorted by full entity ID, with
/// `FrameChanged` before `Finished` for the same entity.
///
/// This is a pure ECS/data update: no wall clock, texture decode, GPU upload,
/// render pass or asset validity check is performed.
pub fn step_sprite_animations_2d(
    world: &mut World,
    delta: Duration,
) -> Vec<SpriteAnimationEvent2d> {
    let mut ordered = Vec::new();
    let mut query = world.query::<(Entity, &mut Sprite2d, &mut AnimatedSprite2d)>();
    for (entity, mut sprite, mut animated) in query.iter_mut(world) {
        let animation = animated.animation.clone();
        let advance = if animated.playing {
            animated.state.advance(&animation, delta)
        } else {
            AnimationAdvance::default()
        };
        sprite.region = animated.state.frame(&animation).region();
        if advance.frame_changed {
            ordered.push((
                entity.to_bits(),
                0_u8,
                SpriteAnimationEvent2d::FrameChanged { entity },
            ));
        }
        if advance.finished_now {
            ordered.push((
                entity.to_bits(),
                1_u8,
                SpriteAnimationEvent2d::Finished { entity },
            ));
        }
    }
    ordered.sort_by_key(|(bits, kind, _)| (*bits, *kind));
    ordered.into_iter().map(|(_, _, event)| event).collect()
}

/// Explicit finite 2D viewport used for renderer-neutral tile culling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileViewport2d {
    /// Top-left world position.
    pub origin: [f32; 2],
    /// Positive world-space width and height.
    pub size: [f32; 2],
}
impl TileViewport2d {
    /// Creates a finite viewport with positive dimensions.
    ///
    /// # Errors
    ///
    /// Returns [`TileMapError::InvalidViewport`] for non-finite origin or non-positive size.
    pub fn new(origin: [f32; 2], size: [f32; 2]) -> Result<Self, TileMapError> {
        if !origin.iter().all(|value| value.is_finite())
            || !size.iter().all(|value| value.is_finite() && *value > 0.0)
        {
            return Err(TileMapError::InvalidViewport);
        }
        Ok(Self { origin, size })
    }
}

/// Tiled-compatible tile flip flags (GID high bits H / V / D).
///
/// Applied at extract time: diagonal becomes a 90° clockwise rotation plus
/// remapped axis flips; horizontal/vertical become negative [`SpriteDraw`] size.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TileFlip2d {
    /// Flip across the vertical axis (Tiled `FLIPPED_HORIZONTALLY`).
    pub horizontal: bool,
    /// Flip across the horizontal axis (Tiled `FLIPPED_VERTICALLY`).
    pub vertical: bool,
    /// Flip across the main diagonal (Tiled `FLIPPED_DIAGONALLY`).
    pub diagonal: bool,
}

impl TileFlip2d {
    /// No flips.
    pub const NONE: Self = Self {
        horizontal: false,
        vertical: false,
        diagonal: false,
    };

    /// Decodes the three high bits of a Tiled global tile id.
    #[must_use]
    pub const fn from_tiled_gid_flags(raw_gid: u32) -> Self {
        const FLIPPED_HORIZONTALLY: u32 = 0x8000_0000;
        const FLIPPED_VERTICALLY: u32 = 0x4000_0000;
        const FLIPPED_DIAGONALLY: u32 = 0x2000_0000;
        Self {
            horizontal: raw_gid & FLIPPED_HORIZONTALLY != 0,
            vertical: raw_gid & FLIPPED_VERTICALLY != 0,
            diagonal: raw_gid & FLIPPED_DIAGONALLY != 0,
        }
    }

    /// Returns whether any flip bit is set.
    #[must_use]
    pub const fn is_any(self) -> bool {
        self.horizontal || self.vertical || self.diagonal
    }

    /// Converts flags into [`SpriteDraw`] size (signs = mirror) + clockwise rotation.
    ///
    /// Diagonal uses the common Tiled → sprite mapping: rotate 90° clockwise,
    /// then remap H/V (`flip_x' = flip_y`, `flip_y' = !flip_x`).
    #[must_use]
    pub fn to_draw_size_rotation(self, tile_size: [f32; 2]) -> ([f32; 2], f32) {
        let mut flip_x = self.horizontal;
        let mut flip_y = self.vertical;
        let mut rotation = 0.0_f32;
        if self.diagonal {
            rotation = std::f32::consts::FRAC_PI_2;
            let old_x = flip_x;
            flip_x = flip_y;
            flip_y = !old_x;
        }
        (
            [
                if flip_x {
                    -tile_size[0]
                } else {
                    tile_size[0]
                },
                if flip_y {
                    -tile_size[1]
                } else {
                    tile_size[1]
                },
            ],
            rotation,
        )
    }
}

/// One-atlas **or** multi-atlas tile map. Tile coordinates increase right/down.
///
/// Each `Some(index)` selects a region in [`Self::regions`]; regions may use
/// different texture handles (Tiled multi-tileset). `None` is empty. Optional
/// [`TileFlip2d`] flags are applied at extract time.
///
/// [`Self::parallax_factor`] scales camera motion for visual depth. Collision
/// maps are separate and never use this factor.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct TileMap2d {
    grid: [u32; 2],
    tile_size: [f32; 2],
    regions: Vec<TextureRegion>,
    tiles: Vec<Option<u32>>,
    // Clones share a stamp only while the private grid is unchanged.
    cell_version: Arc<()>,
    flips: Vec<TileFlip2d>,
    /// Top-left world position of tile `(0, 0)` (authored, pre-parallax).
    pub position: [f32; 2],
    /// Camera-relative scroll factors per axis (Tiled `parallaxx` / `parallaxy`).
    ///
    /// `1.0` moves with the world; `0.0` is screen-locked; `0.5` is half speed.
    pub parallax_factor: [f32; 2],
    /// Painter layer inherited by every tile.
    pub layer: i32,
    /// Whether extraction includes this map.
    pub visible: bool,
    /// Shared whole-map animation (legacy); ignored when `region_animations` is set.
    animation: Option<AnimatedSprite2d>,
    /// Per-authored-region looping animations (Tiled tile animations).
    region_animations: Vec<TileRegionAnimation2d>,
}
impl TileMap2d {
    /// Creates a validated one-atlas tile map in row-major order.
    ///
    /// # Errors
    ///
    /// Returns [`TileMapError`] for invalid dimensions/data, atlas mismatch or tile indices outside `regions`.
    pub fn new(
        grid: [u32; 2],
        tile_size: [f32; 2],
        regions: Vec<TextureRegion>,
        tiles: Vec<Option<u32>>,
    ) -> Result<Self, TileMapError> {
        if grid[0] == 0 || grid[1] == 0 {
            return Err(TileMapError::ZeroGrid);
        }
        if !tile_size
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
        {
            return Err(TileMapError::InvalidTileSize);
        }
        let expected = usize::try_from(u64::from(grid[0]) * u64::from(grid[1]))
            .map_err(|_| TileMapError::GridTooLarge)?;
        if tiles.len() != expected {
            return Err(TileMapError::TileCount {
                expected,
                actual: tiles.len(),
            });
        }
        let _ = regions.first().ok_or(TileMapError::NoRegions)?;
        if tiles
            .iter()
            .flatten()
            .any(|index| usize::try_from(*index).map_or(true, |value| value >= regions.len()))
        {
            return Err(TileMapError::InvalidTileIndex);
        }
        Ok(Self {
            grid,
            tile_size,
            regions,
            flips: vec![TileFlip2d::NONE; tiles.len()],
            tiles,
            cell_version: Arc::default(),
            position: [0.0; 2],
            parallax_factor: [1.0, 1.0],
            layer: 0,
            visible: true,
            animation: None,
            region_animations: Vec::new(),
        })
    }

    /// Replaces per-cell flip flags (same length as the tile grid).
    ///
    /// # Errors
    ///
    /// Returns [`TileMapError::FlipCount`] when `flips.len()` ≠ tile count.
    pub fn with_flips(mut self, flips: Vec<TileFlip2d>) -> Result<Self, TileMapError> {
        if flips.len() != self.tiles.len() {
            return Err(TileMapError::FlipCount {
                expected: self.tiles.len(),
                actual: flips.len(),
            });
        }
        self.flips = flips;
        Ok(self)
    }

    /// Per-cell flip flags in row-major order.
    #[must_use]
    pub fn flips(&self) -> &[TileFlip2d] {
        &self.flips
    }
    /// Sets top-left world position.
    #[must_use]
    pub const fn with_position(mut self, position: [f32; 2]) -> Self {
        self.position = position;
        self
    }

    /// Sets camera-relative parallax factors (typically in `[0, 1]`).
    ///
    /// # Errors
    ///
    /// Returns [`TileMapError::InvalidParallax`] when a factor is non-finite.
    pub fn with_parallax_factor(mut self, parallax_factor: [f32; 2]) -> Result<Self, TileMapError> {
        if !parallax_factor.iter().all(|value| value.is_finite()) {
            return Err(TileMapError::InvalidParallax);
        }
        self.parallax_factor = parallax_factor;
        Ok(self)
    }

    /// Authored position shifted for the current camera origin (Tiled-compatible).
    ///
    /// `draw = position + camera_origin * (1 - parallax_factor)`.
    #[must_use]
    pub fn draw_origin_for_camera(&self, camera_origin: [f32; 2]) -> [f32; 2] {
        parallax_draw_origin(self.position, camera_origin, self.parallax_factor)
    }

    /// Sets painter layer.
    #[must_use]
    pub const fn with_layer(mut self, layer: i32) -> Self {
        self.layer = layer;
        self
    }
    /// Sets visibility.
    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
    /// Returns grid width/height.
    #[must_use]
    pub const fn grid(&self) -> [u32; 2] {
        self.grid
    }
    /// Returns all atlas regions.
    #[must_use]
    pub fn regions(&self) -> &[TextureRegion] {
        &self.regions
    }
    /// Attaches one shared timeline for every non-empty tile in this map.
    ///
    /// Prefer [`Self::with_region_animations`] for Tiled per-tile animations.
    ///
    /// # Errors
    ///
    /// Returns [`TileMapError::AnimationTextureMismatch`] for a frame outside the atlas texture.
    pub fn with_animation(mut self, animation: SpriteAnimation) -> Result<Self, TileMapError> {
        let texture = self.regions[0].texture();
        if animation
            .frames()
            .iter()
            .any(|frame| frame.region().texture() != texture)
        {
            return Err(TileMapError::AnimationTextureMismatch);
        }
        self.animation = Some(AnimatedSprite2d::new(animation));
        Ok(self)
    }

    /// Attaches per-region looping tile animations (Tiled `animation` frames).
    ///
    /// # Errors
    ///
    /// Returns [`TileMapError::InvalidTileIndex`] when a frame/base region is out of range,
    /// or [`TileMapError::EmptyTileAnimation`] for an empty frame list.
    pub fn with_region_animations(
        mut self,
        animations: Vec<TileRegionAnimation2d>,
    ) -> Result<Self, TileMapError> {
        for animation in &animations {
            if animation.frames.is_empty() {
                return Err(TileMapError::EmptyTileAnimation);
            }
            if usize::try_from(animation.base_region).map_or(true, |i| i >= self.regions.len()) {
                return Err(TileMapError::InvalidTileIndex);
            }
            for frame in &animation.frames {
                if usize::try_from(frame.region_index).map_or(true, |i| i >= self.regions.len()) {
                    return Err(TileMapError::InvalidTileIndex);
                }
            }
        }
        self.region_animations = animations;
        Ok(self)
    }

    /// Region-keyed tile animations.
    #[must_use]
    pub fn region_animations(&self) -> &[TileRegionAnimation2d] {
        &self.region_animations
    }

    fn resolved_region_index(&self, authored_index: usize) -> usize {
        let Ok(key) = u32::try_from(authored_index) else {
            return authored_index;
        };
        self.region_animations
            .iter()
            .find(|animation| animation.base_region == key)
            .map_or(authored_index, TileRegionAnimation2d::current_region_index)
    }

    #[allow(clippy::cast_precision_loss)] // Tile-grid dimensions are practical renderer coordinates below f32 precision limits.
    fn draw_at(&self, column: u32, row: u32, draw_origin: [f32; 2]) -> Option<SpriteDraw> {
        let offset =
            usize::try_from(u64::from(row) * u64::from(self.grid[0]) + u64::from(column)).ok()?;
        let index = usize::try_from(self.tiles.get(offset).copied().flatten()?).ok()?;
        let flip = self.flips.get(offset).copied().unwrap_or(TileFlip2d::NONE);
        // Диагональное отражение меняет оси UV. До поворота на 90°
        // меняем стороны местами, чтобы тайл остался внутри своей ячейки.
        let [width, height] = self.tile_size;
        let local_size = if flip.diagonal {
            [height, width]
        } else {
            self.tile_size
        };
        let (size, rotation_radians) = flip.to_draw_size_rotation(local_size);
        let region = if !self.region_animations.is_empty() {
            let resolved = self.resolved_region_index(index);
            self.regions[resolved]
        } else {
            self.animation
                .as_ref()
                .map_or(self.regions[index], |animation| {
                    animation.state.frame(&animation.animation).region()
                })
        };
        Some(SpriteDraw {
            region,
            position: [
                draw_origin[0] + (column as f32 + 0.5) * self.tile_size[0],
                draw_origin[1] + (row as f32 + 0.5) * self.tile_size[1],
            ],
            size,
            rotation_radians,
            tint: [1.0; 4],
            layer: self.layer,
        })
    }
}

/// One frame of a Tiled-style tile animation (region index + dwell time).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileAnimFrame2d {
    /// Index into [`TileMap2d::regions`].
    pub region_index: u32,
    /// How long this frame is shown.
    pub duration: Duration,
}

/// Looping animation keyed by the authored cell region index.
#[derive(Clone, Debug, PartialEq)]
pub struct TileRegionAnimation2d {
    /// Region index stored in the tile grid (usually the first frame).
    pub base_region: u32,
    frames: Vec<TileAnimFrame2d>,
    // None means even u128 nanoseconds cannot cover the full cycle.
    // In that case no single Duration can contain a complete cycle.
    cycle_ns: Option<u128>,
    index: usize,
    elapsed_ns: u128,
}

impl TileRegionAnimation2d {
    /// Creates a looping animation. Durations must be non-zero.
    ///
    /// # Errors
    ///
    /// Returns [`TileMapError::EmptyTileAnimation`] or
    /// [`TileMapError::ZeroTileAnimDuration`].
    pub fn new(
        base_region: u32,
        frames: Vec<TileAnimFrame2d>,
    ) -> Result<Self, TileMapError> {
        if frames.is_empty() {
            return Err(TileMapError::EmptyTileAnimation);
        }
        if frames.iter().any(|frame| frame.duration.is_zero()) {
            return Err(TileMapError::ZeroTileAnimDuration);
        }
        let cycle_ns = frames.iter().try_fold(0_u128, |sum, frame| {
            sum.checked_add(frame.duration.as_nanos())
        });
        Ok(Self {
            base_region,
            frames,
            cycle_ns,
            index: 0,
            elapsed_ns: 0,
        })
    }

    /// Authored frames.
    #[must_use]
    pub fn frames(&self) -> &[TileAnimFrame2d] {
        &self.frames
    }

    /// Advances at most one cycle's worth of frames, even after a long pause.
    pub fn advance(&mut self, delta: Duration) {
        let ns = delta.as_nanos();
        self.elapsed_ns += self.cycle_ns.map_or(ns, |cycle| ns % cycle);
        while self.elapsed_ns >= self.frames[self.index].duration.as_nanos() {
            self.elapsed_ns -= self.frames[self.index].duration.as_nanos();
            self.index = (self.index + 1) % self.frames.len();
        }
    }

    /// Constant-time lookup shared by every tile using this timeline.
    #[must_use]
    pub fn current_region_index(&self) -> usize {
        usize::try_from(self.frames[self.index].region_index).unwrap_or(0)
    }
}

/// Applies Tiled-compatible parallax: `authored + camera * (1 - factor)`.
#[must_use]
pub fn parallax_draw_origin(
    authored_position: [f32; 2],
    camera_origin: [f32; 2],
    parallax_factor: [f32; 2],
) -> [f32; 2] {
    [
        authored_position[0] + camera_origin[0] * (1.0 - parallax_factor[0]),
        authored_position[1] + camera_origin[1] * (1.0 - parallax_factor[1]),
    ]
}

/// Tile-map authoring or viewport validation failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileMapError {
    /// Grid has a zero dimension.
    ZeroGrid,
    /// Tile size was non-finite or not positive.
    InvalidTileSize,
    /// Grid product cannot fit memory indexing.
    GridTooLarge,
    /// Tile count differs from grid area.
    TileCount {
        /// Expected cells.
        expected: usize,
        /// Supplied cells.
        actual: usize,
    },
    /// No atlas regions supplied.
    NoRegions,
    /// Atlas regions use different texture handles.
    ///
    /// Retained for composer / callers that still enforce a single atlas.
    /// [`TileMap2d::new`] itself allows multi-texture regions.
    MultipleTextures,
    /// A tile referred outside atlas regions.
    InvalidTileIndex,
    /// Flip flag count differs from grid area.
    FlipCount {
        /// Expected cells.
        expected: usize,
        /// Supplied flips.
        actual: usize,
    },
    /// Viewport origin/size was invalid.
    InvalidViewport,
    /// Parallax factor was non-finite.
    InvalidParallax,
    /// Animated frame belongs to another texture than the map atlas.
    AnimationTextureMismatch,
    /// Tile region animation has no frames.
    EmptyTileAnimation,
    /// A tile animation frame duration was zero.
    ZeroTileAnimDuration,
}
impl std::fmt::Display for TileMapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid tile map: {self:?}")
    }
}
impl std::error::Error for TileMapError {}

/// Renderer-neutral visible tile snapshot preserving global painter order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtractedTiles2d {
    draws: Vec<SpriteDraw>,
}
impl ExtractedTiles2d {
    /// Returns visible tile draws ordered by layer, entity, row and column.
    #[must_use]
    pub fn draws(&self) -> &[SpriteDraw] {
        &self.draws
    }
    /// Returns visible tile count.
    #[must_use]
    pub fn len(&self) -> usize {
        self.draws.len()
    }
    /// Returns whether no tile is visible.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }
}

/// Validated CPU extraction limits for chunked tile maps.
///
/// Chunk dimensions are measured in tiles. They affect CPU traversal only:
/// the returned snapshot remains globally painter-sorted and does not imply a
/// GPU texture or geometry allocation per chunk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileChunkConfig2d {
    size: [u32; 2],
    max_draws: usize,
}
impl TileChunkConfig2d {
    /// Creates chunk traversal configuration with a strict output limit.
    ///
    /// # Errors
    ///
    /// Returns [`TileChunkConfigError`] when a chunk dimension or draw limit is zero.
    pub const fn new(size: [u32; 2], max_draws: usize) -> Result<Self, TileChunkConfigError> {
        if size[0] == 0 || size[1] == 0 {
            return Err(TileChunkConfigError::ZeroChunkSize);
        }
        if max_draws == 0 {
            return Err(TileChunkConfigError::ZeroDrawLimit);
        }
        Ok(Self { size, max_draws })
    }

    /// Returns chunk width and height in tiles.
    #[must_use]
    pub const fn size(self) -> [u32; 2] {
        self.size
    }

    /// Returns the maximum number of visible tile draws the extractor may return.
    #[must_use]
    pub const fn max_draws(self) -> usize {
        self.max_draws
    }
}
impl Default for TileChunkConfig2d {
    fn default() -> Self {
        // These constants satisfy the constructor invariants.
        Self {
            size: [32, 32],
            max_draws: 65_536,
        }
    }
}

/// Invalid [`TileChunkConfig2d`] authoring input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileChunkConfigError {
    /// At least one chunk dimension was zero.
    ZeroChunkSize,
    /// The extractor draw limit was zero.
    ZeroDrawLimit,
}
impl std::fmt::Display for TileChunkConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid tile chunk configuration: {self:?}")
    }
}
impl std::error::Error for TileChunkConfigError {}

/// Failure while extracting a chunked tile-map snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileChunkExtractError {
    /// The optional spatial index rejected the map or request.
    Cache(TileCacheError2d),
    /// A visible map would emit more draws than configured.
    DrawLimitExceeded {
        /// Configured maximum number of draws.
        maximum: usize,
    },
}
impl std::fmt::Display for TileChunkExtractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "chunked tile extraction failed: {self:?}")
    }
}
impl std::error::Error for TileChunkExtractError {}

impl From<TileCacheError2d> for TileChunkExtractError {
    fn from(error: TileCacheError2d) -> Self {
        Self::Cache(error)
    }
}

impl TileMap2d {
    #[allow(clippy::cast_precision_loss)]
    fn edge(&self, axis: usize, origin: f32, index: u32) -> f32 {
        origin + index as f32 * self.tile_size[axis]
    }

    // Вычитание начала карты из координаты камеры может округлить точку
    // до соседней клетки. Кисть и камера сравнивают сами границы в мире.
    fn partition_axis(&self, axis: usize, before: impl Fn(u32) -> bool) -> u32 {
        let (mut lo, mut hi) = (0, self.grid[axis]);
        while lo < hi {
            let mid = hi.midpoint(lo);
            if before(mid) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    fn visible_range(
        &self,
        viewport: TileViewport2d,
        origin: [f32; 2],
    ) -> Option<([u32; 2], [u32; 2])> {
        let mut first = [0; 2];
        let mut last = [0; 2];
        for i in 0..2 {
            let start = viewport.origin[i];
            let end = start + viewport.size[i];
            let edge = |n| self.edge(i, origin[i], n);
            first[i] = self.partition_axis(i, |n| edge(n + 1) <= start);
            let exclusive = self.partition_axis(i, |n| edge(n) < end);
            if end <= start || first[i] >= exclusive {
                return None;
            }
            last[i] = exclusive - 1;
        }
        Some((first, last))
    }
}

// Выбор карты общий для отрисовки и физики. При снятии выбора не возвращаем
// старую пару компонентов, даже если она осталась на той же сущности.
type TileSource<'a> = (
    Entity,
    Option<&'a TileMap2d>,
    Option<&'a TileCollision2d>,
    Option<&'a TileLevels2d>,
);
type TileSourceFilter = Or<(With<TileMap2d>, With<TileLevels2d>)>;

struct SelectedTiles<'a> {
    entity: Entity,
    map: &'a TileMap2d,
    collision: Option<&'a TileCollision2d>,
    changes: Option<&'a TileChanges2d>,
    registration: Option<&'a Arc<str>>,
}

fn tile_source((entity, map, collision, levels): TileSource<'_>) -> Option<SelectedTiles<'_>> {
    if let Some(levels) = levels {
        let level = levels.active()?;
        Some(SelectedTiles {
            entity,
            map: &level.map,
            collision: Some(&level.collision),
            changes: levels.last_changes(),
            registration: levels.active_registration(),
        })
    } else {
        Some(SelectedTiles {
            entity,
            map: map?,
            collision,
            changes: None,
            registration: None,
        })
    }
}

/// Extracts visible tiles by traversing only map chunks that intersect `viewport`.
///
/// The returned draws preserve the same global order as [`extract_tiles_2d`]:
/// layer, entity, row, then column. Use [`extract_tiles_2d`] for small maps or
/// when a hard extraction limit is unnecessary. Maps with [`TileQueryCache2d`]
/// use its fixed 32 × 32 occupancy masks instead of the traversal chunk size.
/// The same draw limit applies across all maps.
///
/// # Errors
///
/// Returns [`TileChunkExtractError::DrawLimitExceeded`] before returning an
/// unbounded snapshot when the configured draw maximum would be exceeded.
/// Errors from an attached index are reported as [`TileChunkExtractError::Cache`].
pub fn extract_tiles_chunked_2d(
    world: &mut World,
    viewport: TileViewport2d,
    config: TileChunkConfig2d,
) -> Result<ExtractedTiles2d, TileChunkExtractError> {
    extract_view_tiles(world, viewport, config, ViewMask::ALL)
}

fn extract_view_tiles(
    world: &mut World,
    viewport: TileViewport2d,
    config: TileChunkConfig2d,
    mask: ViewMask,
) -> Result<ExtractedTiles2d, TileChunkExtractError> {
    let mut draws = Vec::new();
    let mut spans = Vec::new();
    let mut query = world.query_filtered::<
        (TileSource, Option<&ViewMask>, Option<&mut TileQueryCache2d>),
        TileSourceFilter,
    >();
    for (source, member, cache) in query.iter_mut(world) {
        if !mask.sees(member) {
            continue;
        }
        let Some(source) = tile_source(source) else {
            continue;
        };
        let SelectedTiles { entity, map, .. } = source;
        if !map.visible {
            continue;
        }
        let draw_origin = map.draw_origin_for_camera(viewport.origin);
        if cache.is_some() {
            cache::validate_region(viewport)?;
            cache::validate_map(map, draw_origin)?;
        }
        let Some((first, last)) = map.visible_range(viewport, draw_origin) else {
            continue;
        };
        let start = draws.len();
        let mut emit = |column, row| {
            if let Some(draw) = map.draw_at(column, row, draw_origin) {
                if draws.len() == config.max_draws {
                    return Err(TileChunkExtractError::DrawLimitExceeded {
                        maximum: config.max_draws,
                    });
                }
                draws.push(draw);
            }
            Ok(())
        };
        if let Some(mut cache) = cache {
            cache.visit(&source, cache::Cells::Visual, (first, last), emit)?;
        } else {
            let first_chunk = [first[0] / config.size[0], first[1] / config.size[1]];
            let last_chunk = [last[0] / config.size[0], last[1] / config.size[1]];
            for chunk_row in first_chunk[1]..=last_chunk[1] {
                let row_start = first[1].max(chunk_row * config.size[1]);
                let row_end = last[1].min((chunk_row + 1).saturating_mul(config.size[1]) - 1);
                for row in row_start..=row_end {
                    for chunk_column in first_chunk[0]..=last_chunk[0] {
                        let column_start = first[0].max(chunk_column * config.size[0]);
                        let column_end =
                            last[0].min((chunk_column + 1).saturating_mul(config.size[0]) - 1);
                        for column in column_start..=column_end {
                            emit(column, row)?;
                        }
                    }
                }
            }
        }
        if start != draws.len() {
            spans.push(((map.layer, entity.to_bits()), start..draws.len()));
        }
    }
    // У карты один слой, а клетки поступают в порядке строк. Ключ нужен
    // только для непустой карты. В обычном случае готов и порядок самих карт.
    if !spans.is_sorted_by_key(|(key, _)| *key) {
        spans.sort_unstable_by_key(|(key, _)| *key);
        let mut sorted = Vec::with_capacity(draws.len());
        for (_, range) in spans {
            sorted.extend_from_slice(&draws[range]);
        }
        draws = sorted;
    }
    Ok(ExtractedTiles2d { draws })
}

/// Extracts visible atlas tiles intersecting `viewport`.
///
/// This performs CPU rectangle culling only. It does not batch GPU calls,
/// load images, cull sprites, or merge maps across transparent painter order.
#[must_use]
pub fn extract_tiles_2d(world: &mut World, viewport: TileViewport2d) -> ExtractedTiles2d {
    let mut ordered = Vec::new();
    let mut query = world.query_filtered::<(TileSource, Option<&ViewMask>), TileSourceFilter>();
    for SelectedTiles { entity, map, .. } in query
        .iter(world)
        .filter(|(_, member)| ViewMask::ALL.sees(*member))
        .filter_map(|(source, _)| tile_source(source))
    {
        if !map.visible {
            continue;
        }
        let draw_origin = map.draw_origin_for_camera(viewport.origin);
        let Some((first, last)) = map.visible_range(viewport, draw_origin) else {
            continue;
        };
        for row in first[1]..=last[1] {
            for column in first[0]..=last[0] {
                if let Some(draw) = map.draw_at(column, row, draw_origin) {
                    ordered.push((draw.layer, entity.to_bits(), row, column, draw));
                }
            }
        }
    }
    ordered.sort_by_key(|(layer, entity, row, column, _)| (*layer, *entity, *row, *column));
    ExtractedTiles2d {
        draws: ordered.into_iter().map(|(_, _, _, _, draw)| draw).collect(),
    }
}

/// Advances shared animated tile-map timelines by caller-supplied delta.
///
/// Steps both legacy whole-map [`AnimatedSprite2d`] timelines and Tiled
/// [`TileRegionAnimation2d`] entries. Call before extract so culling sees
/// current regions.
pub fn step_tile_map_animations_2d(world: &mut World, delta: Duration) {
    let mut query = world.query_filtered::<&mut TileMap2d, Without<TileLevels2d>>();
    for mut map in query.iter_mut(world) {
        map.advance_animations(delta);
    }
    let mut levels = world.query::<&mut TileLevels2d>();
    for mut set in levels.iter_mut(world) {
        if let Some(map) = set.active_map_mut() {
            map.advance_animations(delta);
        }
    }
}

impl TileMap2d {
    fn advance_animations(&mut self, delta: Duration) {
        if let Some(animation) = &mut self.animation {
            let source = animation.animation.clone();
            if animation.playing {
                let _ = animation.state.advance(&source, delta);
            }
        }
        for animation in &mut self.region_animations {
            animation.advance(delta);
        }
    }
}

/// Per-cell collision metadata for a [`TileMap2d`] grid in row-major order.
#[derive(Component, Clone, Debug, Eq, PartialEq)]
pub struct TileCollision2d {
    solid: Vec<bool>,
    cell_version: Arc<()>,
}
impl TileCollision2d {
    /// Creates validated collision flags for `grid`.
    ///
    /// # Errors
    ///
    /// Returns [`TileCollisionError::CellCount`] when flags do not match the map grid area.
    pub fn new(grid: [u32; 2], solid: Vec<bool>) -> Result<Self, TileCollisionError> {
        Self::validate_len(grid, solid.len())?;
        Ok(Self {
            solid,
            cell_version: Arc::default(),
        })
    }

    fn validate_len(grid: [u32; 2], actual: usize) -> Result<(), TileCollisionError> {
        let expected = usize::try_from(u64::from(grid[0]) * u64::from(grid[1]))
            .map_err(|_| TileCollisionError::GridTooLarge)?;
        if actual != expected {
            return Err(TileCollisionError::CellCount { expected, actual });
        }
        Ok(())
    }

    /// Row-major solid flags.
    #[must_use]
    pub fn solid(&self) -> &[bool] {
        &self.solid
    }

    fn is_solid(&self, index: usize) -> bool {
        self.solid.get(index).copied().unwrap_or(false)
    }
}
/// Tile collision metadata failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileCollisionError {
    /// Grid product cannot fit indexing.
    GridTooLarge,
    /// Flag count differs from grid area.
    CellCount {
        /// Number of cells required by the map dimensions.
        expected: usize,
        /// Number of cells supplied by the author.
        actual: usize,
    },
}
impl std::fmt::Display for TileCollisionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid tile collision metadata: {self:?}")
    }
}
impl std::error::Error for TileCollisionError {}

/// One axis-aligned world-space rectangle emitted for a solid tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileCollisionRect2d {
    /// Tilemap entity that produced this rectangle.
    pub entity: Entity,
    /// Zero-based tile column in source map order.
    pub column: u32,
    /// Zero-based tile row in source map order.
    pub row: u32,
    /// World-space top-left rectangle origin.
    pub origin: [f32; 2],
    /// World-space rectangle width and height.
    pub size: [f32; 2],
}
/// Bounded tile collision extraction policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileCollisionLimits {
    /// Maximum collision rectangles returned from one extraction call.
    pub max_rectangles: usize,
}
impl Default for TileCollisionLimits {
    fn default() -> Self {
        Self {
            max_rectangles: 65_536,
        }
    }
}
/// Collision extraction failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileCollisionExtractError {
    /// Invalid region, grid or cache budget.
    Cache(TileCacheError2d),
    /// Extraction would exceed its configured rectangle budget.
    LimitExceeded {
        /// Configured maximum rectangle count.
        maximum: usize,
    },
}
impl std::fmt::Display for TileCollisionExtractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tile collision extraction failed: {self:?}")
    }
}
impl std::error::Error for TileCollisionExtractError {}

impl From<TileCacheError2d> for TileCollisionExtractError {
    fn from(error: TileCacheError2d) -> Self {
        Self::Cache(error)
    }
}

/// Extracts all marked solid cells into deterministic world-space AABBs.
///
/// Ordering is entity ID, row, column and is deliberately independent of
/// visibility/viewport. This is a query hook for a caller-owned physics solver;
/// it performs no collision response, merging, navmesh or GPU work.
///
/// # Errors
///
/// Returns [`TileCollisionExtractError::LimitExceeded`] when the configured
/// rectangle budget would be exceeded. A [`TileQueryCache2d`] on the entity
/// also enforces its whole-map build and traversal budgets.
pub fn extract_tile_collisions_2d(
    world: &mut World,
    limits: TileCollisionLimits,
) -> Result<Vec<TileCollisionRect2d>, TileCollisionExtractError> {
    cache::all_collisions(world, limits)
}

/// Bounded policy shared by tile-collision conversion and kinematic movement.
///
/// The same non-zero maximum is enforced while extracting tile rectangles,
/// converting a caller-provided snapshot, and by the physics resolver. This
/// prevents the adapter from silently making either an unbounded temporary
/// collider list or an oversized physics call.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TileKinematicAabbLimits2d {
    physics: KinematicAabbMoveLimits2d,
}

impl TileKinematicAabbLimits2d {
    /// Creates a positive maximum static-tile collider count.
    ///
    /// # Errors
    ///
    /// Returns [`PhysicsConfigError::InvalidKinematicColliderLimit`] when
    /// `max_static_colliders` is zero.
    pub fn new(max_static_colliders: usize) -> Result<Self, PhysicsConfigError> {
        Ok(Self {
            physics: KinematicAabbMoveLimits2d::new(max_static_colliders)?,
        })
    }

    /// Returns the maximum number of candidates for one movement query.
    /// Without [`TileQueryCache2d`] every solid tile is a candidate.
    #[must_use]
    pub const fn max_static_colliders(self) -> usize {
        self.physics.max_static_colliders()
    }
}

/// One source tile paired with its validated static physics collider.
///
/// Collider keys are deterministic snapshot positions, starting at zero. They
/// are internal to this adapter; use [`TileStaticCollider2d::source`] or
/// [`TileKinematicAabbContact2d`] instead of persisting those keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileStaticCollider2d {
    source: TileCollisionRect2d,
    collider: StaticAabb2d,
}

impl TileStaticCollider2d {
    /// Returns the tile rectangle that authored this static collider.
    #[must_use]
    pub const fn source(self) -> TileCollisionRect2d {
        self.source
    }

    /// Returns the validated generic physics collider.
    ///
    /// This allows a caller to compose its own [`StaticAabb2d`] query without
    /// exposing tile-map knowledge to `yuyib-physics`.
    #[must_use]
    pub const fn collider(self) -> StaticAabb2d {
        self.collider
    }
}

/// Completed kinematic movement against a tile-collision snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct TileKinematicAabbMove2d {
    /// Final finite world-space centre after deterministic X then Y sweeps.
    pub final_center: Vec2,
    /// Actual finite displacement after tile blocking.
    pub applied_delta: Vec2,
    contacts: Vec<TileKinematicAabbContact2d>,
}

impl TileKinematicAabbMove2d {
    /// Returns contacts in physics X-sweep then Y-sweep order.
    #[must_use]
    pub fn contacts(&self) -> &[TileKinematicAabbContact2d] {
        &self.contacts
    }
}

/// One tile that blocked a kinematic AABB axis sweep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileKinematicAabbContact2d {
    /// Source solid tile, including its owner entity and row/column.
    pub tile: TileCollisionRect2d,
    /// Outward obstacle-face normal from the physics resolver.
    pub normal: Vec2,
}

/// Failure while adapting tile collision to a kinematic AABB movement query.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TileKinematicAabbError2d {
    /// Tile extraction exceeded the configured collider maximum.
    Extraction(TileCollisionExtractError),
    /// A caller-provided collision snapshot exceeds the configured maximum.
    SnapshotLimitExceeded {
        /// Maximum accepted static colliders.
        maximum: usize,
        /// Number of supplied collision rectangles.
        actual: usize,
    },
    /// Tile dimensions, position, or world bounds cannot produce a physics AABB.
    InvalidTileCollider {
        /// Tile-map entity which produced the invalid rectangle.
        entity: Entity,
        /// Source tile column.
        column: u32,
        /// Source tile row.
        row: u32,
        /// Underlying finite-AABB validation failure.
        source: PhysicsConfigError,
    },
    /// This platform cannot represent a bounded snapshot index as a physics key.
    ColliderKeyOverflow {
        /// Snapshot index that could not become a `u64` key.
        index: usize,
    },
    /// The generic kinematic resolver rejected otherwise valid adapter input.
    Physics(KinematicAabbMoveError),
    /// The resolver returned a key absent from the adapter's collider snapshot.
    ///
    /// This is a defensive invariant error; current `yuyib-physics` only
    /// returns keys supplied in the input slice.
    UnknownColliderKey(u64),
}

impl std::fmt::Display for TileKinematicAabbError2d {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Extraction(error) => {
                write!(formatter, "tile collision extraction failed: {error}")
            }
            Self::SnapshotLimitExceeded { maximum, actual } => write!(
                formatter,
                "tile collision snapshot limit {maximum} exceeded by {actual} rectangles"
            ),
            Self::InvalidTileCollider {
                entity,
                column,
                row,
                source,
            } => write!(
                formatter,
                "tile collider for entity {entity:?}, row {row}, column {column} is invalid: {source}"
            ),
            Self::ColliderKeyOverflow { index } => {
                write!(
                    formatter,
                    "tile collider index {index} cannot become a physics key"
                )
            }
            Self::Physics(error) => write!(formatter, "tile kinematic movement failed: {error}"),
            Self::UnknownColliderKey(key) => {
                write!(
                    formatter,
                    "physics returned unknown tile collider key {key}"
                )
            }
        }
    }
}

impl std::error::Error for TileKinematicAabbError2d {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Extraction(error) => Some(error),
            Self::InvalidTileCollider { source, .. } => Some(source),
            Self::Physics(error) => Some(error),
            Self::SnapshotLimitExceeded { .. }
            | Self::ColliderKeyOverflow { .. }
            | Self::UnknownColliderKey(_) => None,
        }
    }
}

/// Converts an already-extracted tile collision snapshot into static AABBs.
///
/// Snapshot order is retained exactly, so generic [`StaticAabb2d::key`] values
/// are deterministic contiguous snapshot indices. This is the low-level
/// boundary for callers which cache, spatially filter, or otherwise own the
/// tile snapshot themselves.
///
/// # Errors
///
/// Returns an explicit limit or tile-geometry error before passing invalid data
/// to physics.
pub fn build_tile_static_colliders_2d(
    rectangles: &[TileCollisionRect2d],
    limits: TileKinematicAabbLimits2d,
) -> Result<Vec<TileStaticCollider2d>, TileKinematicAabbError2d> {
    if rectangles.len() > limits.max_static_colliders() {
        return Err(TileKinematicAabbError2d::SnapshotLimitExceeded {
            maximum: limits.max_static_colliders(),
            actual: rectangles.len(),
        });
    }

    rectangles
        .iter()
        .copied()
        .enumerate()
        .map(|(index, source)| {
            let key = u64::try_from(index)
                .map_err(|_| TileKinematicAabbError2d::ColliderKeyOverflow { index })?;
            let half_extents = Vec2::new(source.size[0] * 0.5, source.size[1] * 0.5);
            let center = Vec2::new(
                source.origin[0] + half_extents.x,
                source.origin[1] + half_extents.y,
            );
            let aabb = Aabb2d::new(half_extents).map_err(|source_error| {
                TileKinematicAabbError2d::InvalidTileCollider {
                    entity: source.entity,
                    column: source.column,
                    row: source.row,
                    source: source_error,
                }
            })?;
            let collider = StaticAabb2d::new(key, center, aabb).map_err(|source_error| {
                TileKinematicAabbError2d::InvalidTileCollider {
                    entity: source.entity,
                    column: source.column,
                    row: source.row,
                    source: source_error,
                }
            })?;
            Ok(TileStaticCollider2d { source, collider })
        })
        .collect()
}

/// Extracts a bounded tile snapshot and resolves one kinematic AABB against it.
///
/// Maps with [`TileQueryCache2d`] contribute only candidates in the swept
/// region, including the contact gap. Other maps contribute all solid cells.
/// The collider budget applies to their combined snapshot. Equal-distance
/// contacts keep entity, row and column order. Physics keys are local to
/// this snapshot, including the key in an initial overlap error.
///
/// # Errors
///
/// Returns extraction, tile-conversion, or generic kinematic errors explicitly.
/// There is no depenetration policy for a mover starting inside a solid tile.
pub fn resolve_kinematic_tilemap_aabb_2d(
    world: &mut World,
    center: Vec2,
    aabb: Aabb2d,
    desired_delta: Vec2,
    limits: TileKinematicAabbLimits2d,
) -> Result<TileKinematicAabbMove2d, TileKinematicAabbError2d> {
    let rectangles = cache::movement_candidates(
        world,
        center,
        aabb,
        desired_delta,
        TileCollisionLimits {
            max_rectangles: limits.max_static_colliders(),
        },
    )
    .map_err(TileKinematicAabbError2d::Extraction)?;
    let colliders = build_tile_static_colliders_2d(&rectangles, limits)?;
    let physics_colliders: Vec<_> = colliders
        .iter()
        .map(|collider| collider.collider())
        .collect();
    let movement = resolve_kinematic_aabb_2d(
        center,
        aabb,
        desired_delta,
        &physics_colliders,
        limits.physics,
    )
    .map_err(TileKinematicAabbError2d::Physics)?;
    map_tile_kinematic_move(&movement, &colliders)
}

/// High-level kinematic controller for a visible [`Sprite2d`].
///
/// Add this component next to a sprite and call
/// [`step_kinematic_sprite_controller_2d`] once per simulation tick. It keeps
/// the rendered sprite centre and its collision centre identical, normalises a
/// diagonal input axis, and delegates the actual collision query to the
/// bounded tile-map adapter.
///
/// This is intentionally a controller for top-down games. It does not add
/// gravity, slopes, moving platforms or a hidden physics world. Games needing
/// those policies should use [`resolve_kinematic_tilemap_aabb_2d`] or the raw
/// `yuyib-physics` solver directly.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct KinematicSpriteController2d {
    collider: Aabb2d,
    speed: f32,
}

impl KinematicSpriteController2d {
    /// Creates a controller from the visible sprite's full world-space size.
    ///
    /// `speed` is measured in world units per second. The controller does not
    /// automatically resize a sprite: keeping its visual size and collision
    /// size separate is useful for characters with transparent padding.
    ///
    /// # Errors
    ///
    /// Returns [`KinematicSpriteControllerError2d::InvalidSpeed`] for a
    /// non-finite or negative speed, and wraps the physics validation error
    /// when `size` cannot form a finite, positive AABB.
    pub fn new(size: [f32; 2], speed: f32) -> Result<Self, KinematicSpriteControllerError2d> {
        if !speed.is_finite() || speed < 0.0 {
            return Err(KinematicSpriteControllerError2d::InvalidSpeed(speed));
        }
        let collider = Aabb2d::new(Vec2::new(size[0] * 0.5, size[1] * 0.5))
            .map_err(KinematicSpriteControllerError2d::InvalidCollider)?;
        Ok(Self { collider, speed })
    }

    /// Creates a controller from a previously validated low-level collider.
    ///
    /// This is the escape hatch for games that author the collision box
    /// independently of the sprite's visible rectangle.
    ///
    /// # Errors
    ///
    /// Returns [`KinematicSpriteControllerError2d::InvalidSpeed`] for a
    /// non-finite or negative speed.
    pub fn from_collider(
        collider: Aabb2d,
        speed: f32,
    ) -> Result<Self, KinematicSpriteControllerError2d> {
        if !speed.is_finite() || speed < 0.0 {
            return Err(KinematicSpriteControllerError2d::InvalidSpeed(speed));
        }
        Ok(Self { collider, speed })
    }

    /// Returns the low-level collision AABB.
    #[must_use]
    pub const fn collider(self) -> Aabb2d {
        self.collider
    }

    /// Returns movement speed in world units per second.
    #[must_use]
    pub const fn speed(self) -> f32 {
        self.speed
    }
}

/// Validated semantic movement input for [`KinematicSpriteController2d`].
///
/// `axis` convention is right/down: `[1, 0]` moves right and `[0, 1]` moves
/// down, matching [`Sprite2d`] and tile-map coordinates. The controller
/// normalises diagonals, so holding two keys cannot make a character faster.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteMoveInput2d {
    axis: Vec2,
}

impl SpriteMoveInput2d {
    /// Creates finite semantic movement input.
    ///
    /// # Errors
    ///
    /// Returns [`KinematicSpriteControllerError2d::InvalidInput`] for `NaN`
    /// or infinite axes.
    pub fn new(axis: [f32; 2]) -> Result<Self, KinematicSpriteControllerError2d> {
        if !axis.iter().all(|value| value.is_finite()) {
            return Err(KinematicSpriteControllerError2d::InvalidInput(axis));
        }
        Ok(Self {
            axis: Vec2::new(axis[0], axis[1]),
        })
    }

    /// Creates a zero movement input.
    #[must_use]
    pub const fn idle() -> Self {
        Self { axis: Vec2::ZERO }
    }

    /// Returns the authored, pre-normalisation input axis.
    #[must_use]
    pub const fn axis(self) -> Vec2 {
        self.axis
    }
}

/// Completed high-level sprite-controller step.
#[derive(Clone, Debug, PartialEq)]
pub struct KinematicSpriteMove2d {
    /// Entity that owns the moved [`Sprite2d`] and controller.
    pub actor: Entity,
    /// Completed bounded tile collision query.
    pub movement: TileKinematicAabbMove2d,
}

/// Failure while stepping [`KinematicSpriteController2d`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KinematicSpriteControllerError2d {
    /// Full visual/collision size could not form a valid low-level AABB.
    InvalidCollider(PhysicsConfigError),
    /// Speed must be finite and non-negative.
    InvalidSpeed(f32),
    /// A semantic input axis contained `NaN` or infinity.
    InvalidInput([f32; 2]),
    /// The supplied frame duration cannot be represented as finite `f32` seconds.
    InvalidDelta,
    /// The actor has no [`Sprite2d`] component.
    MissingSprite(Entity),
    /// The actor has no [`KinematicSpriteController2d`] component.
    MissingController(Entity),
    /// Tile extraction, collider conversion, or kinematic physics failed.
    TileCollision(TileKinematicAabbError2d),
}

impl std::fmt::Display for KinematicSpriteControllerError2d {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidCollider(error) => write!(formatter, "invalid sprite collider: {error}"),
            Self::InvalidSpeed(speed) => write!(
                formatter,
                "sprite speed must be finite and non-negative, got {speed}"
            ),
            Self::InvalidInput(axis) => write!(
                formatter,
                "sprite movement input must be finite, got ({}, {})",
                axis[0], axis[1]
            ),
            Self::InvalidDelta => formatter
                .write_str("sprite movement delta cannot be represented as finite f32 seconds"),
            Self::MissingSprite(entity) => write!(
                formatter,
                "sprite controller actor {entity:?} has no Sprite2d"
            ),
            Self::MissingController(entity) => write!(
                formatter,
                "sprite controller actor {entity:?} has no KinematicSpriteController2d"
            ),
            Self::TileCollision(error) => {
                write!(formatter, "sprite tile collision failed: {error}")
            }
        }
    }
}

impl std::error::Error for KinematicSpriteControllerError2d {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidCollider(error) => Some(error),
            Self::TileCollision(error) => Some(error),
            Self::InvalidSpeed(_)
            | Self::InvalidInput(_)
            | Self::InvalidDelta
            | Self::MissingSprite(_)
            | Self::MissingController(_) => None,
        }
    }
}

/// Moves a sprite-controller entity through all static tile collision layers.
///
/// This is the high-level playable-2D entry point. It reads the actor's
/// [`Sprite2d`] and [`KinematicSpriteController2d`] components, applies
/// `input × speed × delta`, resolves collision, and writes the final position
/// back to the sprite. It has no wall clock, keyboard binding or camera policy:
/// applications own those choices and submit semantic [`SpriteMoveInput2d`].
///
/// Attach [`TileQueryCache2d`] to large maps to limit collision candidates
/// to the movement area. For a custom snapshot or a non-sprite actor,
/// call [`resolve_kinematic_tilemap_aabb_2d`] (medium level) or
/// `yuyib_physics::resolve_kinematic_aabb_2d` (low level) directly.
///
/// # Errors
///
/// Returns [`KinematicSpriteControllerError2d`] when the actor lacks either
/// required component, input/delta are invalid, or the bounded tile collision
/// adapter rejects the current map or movement query.
pub fn step_kinematic_sprite_controller_2d(
    world: &mut World,
    actor: Entity,
    input: SpriteMoveInput2d,
    delta: Duration,
    limits: TileKinematicAabbLimits2d,
) -> Result<KinematicSpriteMove2d, KinematicSpriteControllerError2d> {
    let sprite = world
        .get::<Sprite2d>(actor)
        .copied()
        .ok_or(KinematicSpriteControllerError2d::MissingSprite(actor))?;
    let controller = world
        .get::<KinematicSpriteController2d>(actor)
        .copied()
        .ok_or(KinematicSpriteControllerError2d::MissingController(actor))?;
    let seconds = delta.as_secs_f32();
    if !seconds.is_finite() {
        return Err(KinematicSpriteControllerError2d::InvalidDelta);
    }
    let direction = input.axis.normalized_or_zero();
    let desired_delta = Vec2::new(
        direction.x * controller.speed * seconds,
        direction.y * controller.speed * seconds,
    );
    let movement = resolve_kinematic_tilemap_aabb_2d(
        world,
        Vec2::new(sprite.position[0], sprite.position[1]),
        controller.collider,
        desired_delta,
        limits,
    )
    .map_err(KinematicSpriteControllerError2d::TileCollision)?;
    let mut sprite = world
        .get_mut::<Sprite2d>(actor)
        .ok_or(KinematicSpriteControllerError2d::MissingSprite(actor))?;
    sprite.position = [movement.final_center.x, movement.final_center.y];
    Ok(KinematicSpriteMove2d { actor, movement })
}

fn map_tile_kinematic_move(
    movement: &KinematicAabbMove2d,
    colliders: &[TileStaticCollider2d],
) -> Result<TileKinematicAabbMove2d, TileKinematicAabbError2d> {
    let contacts = movement
        .contacts()
        .iter()
        .map(|contact| {
            let index = usize::try_from(contact.collider_key)
                .map_err(|_| TileKinematicAabbError2d::UnknownColliderKey(contact.collider_key))?;
            let tile = colliders
                .get(index)
                .ok_or(TileKinematicAabbError2d::UnknownColliderKey(
                    contact.collider_key,
                ))?
                .source();
            Ok(TileKinematicAabbContact2d {
                tile,
                normal: contact.normal,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(TileKinematicAabbMove2d {
        final_center: movement.final_center,
        applied_delta: movement.applied_delta,
        contacts,
    })
}

#[cfg(test)]
#[allow(clippy::float_cmp)] // Inputs are exactly representable; assertions cover ordering only.
mod tests {
    use std::time::Duration;

    use yuyib_2d::{
        PixelPoint, PlaybackMode, SpriteAnimation, Texture, TextureRegion, TextureSize,
    };
    use yuyib_assets::Assets;

    use super::*;

    fn region(textures: &mut Assets<Texture>) -> TextureRegion {
        let size = TextureSize::new(16, 16).expect("valid test texture size");
        let texture = textures.insert(Texture::new(size));
        TextureRegion::new(texture, size, PixelPoint::default(), size)
            .expect("full-texture region is valid")
    }

    #[test]
    fn view_mask_filters_tiles_and_sprites_before_extraction_budgets() {
        let mut world = World::new();
        let mut textures = Assets::new();
        let pixel = region(&mut textures);
        let second = ViewMask::from_bits(1 << 63);
        let map = || TileMap2d::new([1, 1], [1.0; 2], vec![pixel], vec![Some(0)]).unwrap();
        world.spawn(map().with_layer(5));
        world.spawn((map().with_layer(10), second));
        world.spawn(Sprite2d::new(pixel).with_layer(6));
        world.spawn((Sprite2d::new(pixel).with_layer(11), second));
        world.spawn((
            Sprite2d::new(pixel).with_position([f32::NAN, 1.0]),
            ViewMask::NONE,
        ));
        world.spawn((map().with_layer(99), ViewMask::NONE));
        assert_eq!(extract_sprites(&mut world).sprite_count(), 2);
        let viewport = TileViewport2d::new([0.0; 2], [2.0; 2]).unwrap();
        assert_eq!(extract_tiles_2d(&mut world, viewport).len(), 2);
        let mut view = Game2dScene::new(Game2dSceneConfig {
            draw_budget: DrawBudget2d::new(1, 1, 2).unwrap(),
            ..Default::default()
        })
        .with_view_mask(ViewMask::BASE);
        let capture = view.extract_snapshot(&mut world, [100, 100]).unwrap();
        view.set_view_mask(second);
        let other = view.extract_snapshot(&mut world, [101, 100]).unwrap();
        view.set_view_mask(ViewMask::ALL);
        assert!(view.extract_snapshot(&mut world, [100, 100]).is_err());
        world.clear_entities();
        let layers = |s: &SceneSnapshot2d| s.draws().iter().map(|d| d.layer).collect::<Vec<_>>();
        assert_eq!(layers(&capture), [5, 6]);
        assert_eq!(layers(&other), [10, 11]);
        assert_eq!(other.size(), [101, 100]);
    }

    #[test]
    fn animation_step_updates_atlas_or_standalone_region_and_orders_events() {
        let mut textures = Assets::new();
        let first = region(&mut textures);
        let second = region(&mut textures);
        let animation = SpriteAnimation::from_regions(
            &[first, second],
            Duration::from_millis(10),
            PlaybackMode::Loop,
        )
        .expect("valid animation");
        let mut world = World::new();
        let entity = world
            .spawn((Sprite2d::new(first), AnimatedSprite2d::new(animation)))
            .id();
        let events = step_sprite_animations_2d(&mut world, Duration::from_millis(10));
        assert!(
            matches!(events.as_slice(), [SpriteAnimationEvent2d::FrameChanged { entity: observed }] if *observed == entity)
        );
        assert_eq!(
            world.get::<Sprite2d>(entity).expect("sprite").region,
            second
        );
    }

    #[test]
    fn extraction_sorts_by_layer_and_keeps_same_layer_entity_order() {
        let mut textures = Assets::new();
        let region = region(&mut textures);
        let mut world = World::new();
        let first = world
            .spawn(
                Sprite2d::new(region)
                    .with_position([20.0, 0.0])
                    .with_layer(1),
            )
            .id();
        world.spawn(
            Sprite2d::new(region)
                .with_position([10.0, 0.0])
                .with_layer(0),
        );
        let last = world
            .spawn(
                Sprite2d::new(region)
                    .with_position([30.0, 0.0])
                    .with_layer(1),
            )
            .id();

        let extracted = extract_sprites(&mut world);
        assert_eq!(extracted.sprite_count(), 3);
        assert_eq!(extracted.batches().len(), 1);
        let draws = extracted.batches()[0].draws();
        let mut expected = [
            (first.to_bits(), [20.0, 0.0]),
            (last.to_bits(), [30.0, 0.0]),
        ];
        expected.sort_by_key(|(entity_bits, _)| *entity_bits);

        assert_eq!(draws[0].position, [10.0, 0.0]);
        assert_eq!(draws[1].position, expected[0].1);
        assert_eq!(draws[2].position, expected[1].1);
    }

    #[test]
    fn extraction_splits_non_adjacent_textures_to_preserve_painter_order() {
        let mut textures = Assets::new();
        let first = region(&mut textures);
        let second = region(&mut textures);
        let mut world = World::new();
        world.spawn(Sprite2d::new(first).with_layer(0));
        world.spawn(Sprite2d::new(second).with_layer(1));
        world.spawn(Sprite2d::new(first).with_layer(2));

        let extracted = extract_sprites(&mut world);
        let batches = extracted.batches();
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].texture(), first.texture());
        assert_eq!(batches[1].texture(), second.texture());
        assert_eq!(batches[2].texture(), first.texture());
    }

    #[test]
    fn empty_world_produces_no_batches() {
        let mut world = World::new();
        let extracted = extract_sprites(&mut world);

        assert!(extracted.is_empty());
        assert!(extracted.batches().is_empty());
    }

    #[test]
    fn visible_sprite_culling_excludes_edge_touching_and_keeps_overlap() {
        let mut textures = Assets::new();
        let texture = region(&mut textures);
        let viewport = SpriteViewport2d::new([0.0, 0.0], [10.0, 10.0]).expect("viewport");
        let mut world = World::new();
        world.spawn(Sprite2d::new(texture).with_position([-0.5, 5.0]));
        world.spawn(Sprite2d::new(texture).with_position([10.5, 5.0]));
        world.spawn(Sprite2d::new(texture).with_position([5.0, -0.5]));
        world.spawn(Sprite2d::new(texture).with_position([5.0, 10.5]));
        world.spawn(Sprite2d::new(texture).with_position([0.0, 5.0]));

        let extracted = extract_visible_sprites_2d(
            &mut world,
            viewport,
            SpriteExtractionLimits2d::new(8).expect("positive limit"),
        )
        .expect("finite sprite geometry");

        assert_eq!(extracted.sprite_count(), 1);
        assert_eq!(extracted.batches()[0].draws()[0].position, [0.0, 5.0]);
    }

    #[test]
    fn visible_sprite_culling_uses_conservative_rotated_aabb_and_mirrored_size() {
        let mut textures = Assets::new();
        let texture = region(&mut textures);
        let viewport = SpriteViewport2d::new([0.0, 0.0], [10.0, 10.0]).expect("viewport");
        let mut world = World::new();
        world.spawn(
            Sprite2d::new(texture)
                .with_position([12.0, 5.0])
                .with_size([2.0, 8.0])
                .with_rotation(std::f32::consts::FRAC_PI_2),
        );
        world.spawn(
            Sprite2d::new(texture)
                .with_position([10.5, 5.0])
                .with_size([-2.0, -2.0]),
        );

        let extracted =
            extract_visible_sprites_2d(&mut world, viewport, SpriteExtractionLimits2d::default())
                .expect("rotated and mirrored finite sprites");

        assert_eq!(extracted.sprite_count(), 2);
    }

    #[test]
    fn visible_sprite_culling_preserves_global_order_and_adjacent_texture_batches() {
        let mut textures = Assets::new();
        let first_texture = region(&mut textures);
        let second_texture = region(&mut textures);
        let mut world = World::new();
        world.spawn(
            Sprite2d::new(first_texture)
                .with_position([1.0, 1.0])
                .with_layer(2),
        );
        world.spawn(
            Sprite2d::new(second_texture)
                .with_position([2.0, 1.0])
                .with_layer(1),
        );
        world.spawn(
            Sprite2d::new(first_texture)
                .with_position([3.0, 1.0])
                .with_layer(0),
        );
        world.spawn(
            Sprite2d::new(first_texture)
                .with_position([4.0, 1.0])
                .with_layer(0),
        );

        let extracted = extract_visible_sprites_2d(
            &mut world,
            SpriteViewport2d::new([0.0, 0.0], [10.0, 10.0]).expect("viewport"),
            SpriteExtractionLimits2d::default(),
        )
        .expect("finite sprites");

        let batches = extracted.batches();
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].texture(), first_texture.texture());
        assert_eq!(batches[1].texture(), second_texture.texture());
        assert_eq!(batches[2].texture(), first_texture.texture());
        assert_eq!(batches[0].len(), 2);
        assert_eq!(batches[0].draws()[0].layer, 0);
        assert_eq!(batches[0].draws()[1].layer, 0);
        assert_eq!(batches[1].draws()[0].layer, 1);
        assert_eq!(batches[2].draws()[0].layer, 2);
    }

    #[test]
    fn visible_sprite_culling_validates_limits_and_stops_before_limit_overflow() {
        assert_eq!(
            SpriteExtractionLimits2d::new(0),
            Err(SpriteExtractionLimitsError::ZeroVisibleSpriteLimit)
        );

        let mut textures = Assets::new();
        let texture = region(&mut textures);
        let mut world = World::new();
        world.spawn(Sprite2d::new(texture).with_position([1.0, 1.0]));
        world.spawn(Sprite2d::new(texture).with_position([2.0, 1.0]));
        let result = extract_visible_sprites_2d(
            &mut world,
            SpriteViewport2d::new([0.0, 0.0], [10.0, 10.0]).expect("viewport"),
            SpriteExtractionLimits2d::new(1).expect("positive limit"),
        );

        assert_eq!(
            result,
            Err(VisibleSpriteExtractError::VisibleSpriteLimitExceeded { maximum: 1 })
        );
    }

    #[test]
    fn visible_sprite_culling_reports_invalid_viewport_and_sprite_geometry() {
        assert_eq!(
            SpriteViewport2d::new([f32::NAN, 0.0], [1.0, 1.0]),
            Err(SpriteViewportError::NonFiniteOrigin)
        );
        assert_eq!(
            SpriteViewport2d::new([0.0, 0.0], [0.0, 1.0]),
            Err(SpriteViewportError::InvalidSize)
        );
        assert_eq!(
            SpriteViewport2d::new([f32::MAX, 0.0], [f32::MAX, 1.0]),
            Err(SpriteViewportError::EndOverflow)
        );

        let mut textures = Assets::new();
        let texture = region(&mut textures);
        let viewport = SpriteViewport2d::new([0.0, 0.0], [10.0, 10.0]).expect("viewport");
        for sprite in [
            Sprite2d::new(texture).with_position([f32::NAN, 0.0]),
            Sprite2d::new(texture).with_size([f32::INFINITY, 1.0]),
            Sprite2d::new(texture).with_rotation(f32::NAN),
            Sprite2d::new(texture)
                .with_position([f32::MAX, 0.0])
                .with_size([f32::MAX, 1.0]),
        ] {
            let mut world = World::new();
            let entity = world.spawn(sprite).id();
            assert_eq!(
                extract_visible_sprites_2d(
                    &mut world,
                    viewport,
                    SpriteExtractionLimits2d::default(),
                ),
                Err(VisibleSpriteExtractError::InvalidSpriteGeometry { entity })
            );
        }
    }

    #[test]
    fn tile_flip_maps_to_draw_size_and_rotation() {
        let none = TileFlip2d::NONE.to_draw_size_rotation([10.0, 20.0]);
        assert_eq!(none, ([10.0, 20.0], 0.0));

        let horizontal = TileFlip2d {
            horizontal: true,
            ..TileFlip2d::NONE
        }
        .to_draw_size_rotation([10.0, 20.0]);
        assert_eq!(horizontal, ([-10.0, 20.0], 0.0));

        let vertical = TileFlip2d {
            vertical: true,
            ..TileFlip2d::NONE
        }
        .to_draw_size_rotation([10.0, 20.0]);
        assert_eq!(vertical, ([10.0, -20.0], 0.0));

        let diagonal = TileFlip2d {
            diagonal: true,
            ..TileFlip2d::NONE
        }
        .to_draw_size_rotation([10.0, 20.0]);
        assert_eq!(diagonal.0, [10.0, -20.0]);
        assert!((diagonal.1 - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    }

    #[test]
    fn diagonal_flip_preserves_bounds_of_rectangular_cells() {
        let mut textures = Assets::new();
        let flips: Vec<_> = (0..8)
            .map(|bits| TileFlip2d::from_tiled_gid_flags(bits << 29))
            .collect();
        let map = TileMap2d::new(
            [8, 1],
            [16.0, 8.0],
            vec![region(&mut textures)],
            vec![Some(0); 8],
        )
        .unwrap()
        .with_flips(flips)
        .unwrap();
        for column in 0..8 {
            let draw = map.draw_at(column, 0, [-32.0, -4.0]).unwrap();
            let [w, h] = draw.size.map(f32::abs);
            let bounds = if draw.rotation_radians == 0.0 {
                [w, h]
            } else {
                [h, w]
            };
            assert_eq!(bounds, map.tile_size, "column {column}");
            assert_eq!(draw.position[1], 0.0);
        }
    }

    #[test]
    fn parallax_factor_shifts_draw_without_mutating_authored_position() {
        let mut textures = Assets::new();
        let atlas = region(&mut textures);
        let map = TileMap2d::new([1, 1], [10.0, 10.0], vec![atlas], vec![Some(0)])
            .expect("map")
            .with_position([0.0, 0.0])
            .with_parallax_factor([0.5, 1.0])
            .expect("parallax");
        assert_eq!(map.position, [0.0, 0.0]);
        assert_eq!(
            map.draw_origin_for_camera([40.0, 20.0]),
            [20.0, 0.0],
            "x: 0 + 40*(1-0.5)=20; y: factor 1 keeps authored"
        );
        let mut world = World::new();
        world.spawn(map);
        // Viewport origin drives parallax; place it so the shifted tile stays visible.
        let extracted = extract_tiles_2d(
            &mut world,
            TileViewport2d::new([15.0, 0.0], [30.0, 20.0]).expect("viewport"),
        );
        assert_eq!(extracted.len(), 1);
        // draw_origin.x = 15*(1-0.5)=7.5 → tile centre x = 12.5
        assert!((extracted.draws()[0].position[0] - 12.5).abs() < 1e-4);
        assert!((extracted.draws()[0].position[1] - 5.0).abs() < 1e-4);
    }

    #[test]
    fn region_tile_animation_large_deltas_keep_exact_phase() {
        let frame = |region_index, duration| TileAnimFrame2d { region_index, duration };
        let mut anim = TileRegionAnimation2d::new(
            0,
            vec![
                frame(3, Duration::from_nanos(2)),
                frame(5, Duration::from_nanos(3)),
                frame(7, Duration::from_nanos(6)),
            ],
        )
        .unwrap();
        let mut phase = 0_u128;
        for delta in [Duration::MAX, Duration::from_nanos(1), Duration::from_secs(8)] {
            anim.advance(delta);
            phase = (phase + delta.as_nanos()) % 11;
            for _ in 0..11 {
                let expected = [3, 3, 5, 5, 5, 7, 7, 7, 7, 7, 7];
                assert_eq!(anim.current_region_index(), expected[phase as usize]);
                anim.advance(Duration::from_nanos(1));
                phase = (phase + 1) % 11;
            }
        }
        let mut long = TileRegionAnimation2d::new(
            0,
            vec![frame(1, Duration::MAX), frame(2, Duration::MAX)],
        )
        .unwrap();
        long.advance(Duration::MAX);
        assert_eq!(long.current_region_index(), 2);
        long.advance(Duration::MAX);
        assert_eq!(long.current_region_index(), 1);
    }

    #[test]
    fn region_tile_animation_advances_draw_region() {
        let mut textures = Assets::new();
        let size = TextureSize::new(16, 8).expect("size");
        let handle = textures.insert(Texture::new(size));
        let r0 = TextureRegion::new(handle, size, PixelPoint { x: 0, y: 0 }, TextureSize::new(8, 8).unwrap())
            .unwrap();
        let r1 = TextureRegion::new(handle, size, PixelPoint { x: 8, y: 0 }, TextureSize::new(8, 8).unwrap())
            .unwrap();
        let anim = TileRegionAnimation2d::new(
            0,
            vec![
                TileAnimFrame2d {
                    region_index: 0,
                    duration: Duration::from_millis(100),
                },
                TileAnimFrame2d {
                    region_index: 1,
                    duration: Duration::from_millis(100),
                },
            ],
        )
        .expect("anim");
        let map = TileMap2d::new([1, 1], [8.0, 8.0], vec![r0, r1], vec![Some(0)])
            .expect("map")
            .with_region_animations(vec![anim])
            .expect("attach");
        let mut world = World::new();
        world.spawn(map);
        let before = extract_tiles_2d(
            &mut world,
            TileViewport2d::new([0.0, 0.0], [16.0, 16.0]).expect("vp"),
        );
        assert_eq!(before.draws()[0].region.origin().x, 0);
        step_tile_map_animations_2d(&mut world, Duration::from_millis(100));
        let after = extract_tiles_2d(
            &mut world,
            TileViewport2d::new([0.0, 0.0], [16.0, 16.0]).expect("vp"),
        );
        assert_eq!(after.draws()[0].region.origin().x, 8);
    }

    #[test]
    fn parallax_factor_one_matches_legacy_draw() {
        assert_eq!(
            parallax_draw_origin([8.0, 16.0], [100.0, 50.0], [1.0, 1.0]),
            [8.0, 16.0]
        );
    }

    #[test]
    fn tile_map_culls_and_validates_bounds() {
        let mut textures = Assets::new();
        let atlas = region(&mut textures);
        assert!(matches!(
            TileMap2d::new([0, 1], [1.0, 1.0], vec![atlas], vec![]),
            Err(TileMapError::ZeroGrid)
        ));
        assert!(matches!(
            TileMap2d::new([1, 1], [1.0, 1.0], vec![atlas], vec![Some(1)]),
            Err(TileMapError::InvalidTileIndex)
        ));
        let map = TileMap2d::new([2, 1], [10.0, 10.0], vec![atlas], vec![Some(0), Some(0)])
            .expect("valid");
        let mut world = World::new();
        world.spawn(map);
        let extracted = extract_tiles_2d(
            &mut world,
            TileViewport2d::new([0.0, 0.0], [10.0, 10.0]).expect("viewport"),
        );
        assert_eq!(extracted.len(), 1);
        assert_eq!(extracted.draws()[0].position, [5.0, 5.0]);
    }

    #[test]
    fn chunked_tiles_cross_chunk_boundaries_without_extracting_outside_viewport() {
        let mut textures = Assets::new();
        let atlas = region(&mut textures);
        let map =
            TileMap2d::new([6, 1], [10.0, 10.0], vec![atlas], vec![Some(0); 6]).expect("valid map");
        let mut world = World::new();
        world.spawn(map);

        let extracted = extract_tiles_chunked_2d(
            &mut world,
            TileViewport2d::new([15.0, 0.0], [10.0, 10.0]).expect("viewport"),
            TileChunkConfig2d::new([2, 1], 8).expect("valid chunks"),
        )
        .expect("visible draws stay under bound");

        let positions: Vec<_> = extracted.draws().iter().map(|draw| draw.position).collect();
        assert_eq!(positions, vec![[15.0, 5.0], [25.0, 5.0]]);
    }

    #[test]
    fn chunked_tiles_keep_global_painter_order() {
        let mut textures = Assets::new();
        let atlas = region(&mut textures);
        let mut world = World::new();
        world.spawn(
            TileMap2d::new([1, 1], [10.0, 10.0], vec![atlas], vec![Some(0)])
                .expect("valid map")
                .with_position([30.0, 0.0])
                .with_layer(4),
        );
        world.spawn(
            TileMap2d::new([2, 1], [10.0, 10.0], vec![atlas], vec![Some(0), Some(0)])
                .expect("valid map")
                .with_position([0.0, 0.0])
                .with_layer(-1),
        );

        let extracted = extract_tiles_chunked_2d(
            &mut world,
            TileViewport2d::new([0.0, 0.0], [40.0, 10.0]).expect("viewport"),
            TileChunkConfig2d::new([1, 1], 8).expect("valid chunks"),
        )
        .expect("visible draws stay under bound");

        let positions: Vec<_> = extracted.draws().iter().map(|draw| draw.position).collect();
        assert_eq!(positions, vec![[5.0, 5.0], [15.0, 5.0], [35.0, 5.0]]);
        assert_eq!(extracted.draws()[0].layer, -1);
        assert_eq!(extracted.draws()[2].layer, 4);
    }

    #[test]
    fn chunk_config_and_draw_limit_are_validated() {
        assert!(matches!(
            TileChunkConfig2d::new([0, 1], 1),
            Err(TileChunkConfigError::ZeroChunkSize)
        ));
        assert!(matches!(
            TileChunkConfig2d::new([1, 1], 0),
            Err(TileChunkConfigError::ZeroDrawLimit)
        ));

        let mut textures = Assets::new();
        let atlas = region(&mut textures);
        let mut world = World::new();
        world.spawn(
            TileMap2d::new([2, 1], [10.0, 10.0], vec![atlas], vec![Some(0), Some(0)])
                .expect("valid map"),
        );
        let result = extract_tiles_chunked_2d(
            &mut world,
            TileViewport2d::new([0.0, 0.0], [20.0, 10.0]).expect("viewport"),
            TileChunkConfig2d::new([1, 1], 1).expect("valid chunks"),
        );
        assert_eq!(
            result,
            Err(TileChunkExtractError::DrawLimitExceeded { maximum: 1 })
        );
    }

    #[test]
    fn tile_kinematic_adapter_resolves_and_maps_contact_to_source_tile() {
        let mut textures = Assets::new();
        let atlas = region(&mut textures);
        let mut world = World::new();
        let map_entity = world
            .spawn((
                TileMap2d::new([2, 1], [10.0, 10.0], vec![atlas], vec![Some(0), Some(0)])
                    .expect("valid map"),
                TileCollision2d::new([2, 1], vec![false, true]).expect("matching collision cells"),
            ))
            .id();
        let mover = Aabb2d::new(Vec2::new(1.0, 1.0)).expect("valid mover");

        let movement = resolve_kinematic_tilemap_aabb_2d(
            &mut world,
            Vec2::new(2.0, 5.0),
            mover,
            Vec2::new(20.0, 0.0),
            TileKinematicAabbLimits2d::new(4).expect("positive bound"),
        )
        .expect("wall movement must resolve");

        assert_eq!(movement.final_center, Vec2::new(8.5, 5.0));
        assert_eq!(movement.applied_delta, Vec2::new(6.5, 0.0));
        assert_eq!(
            movement.contacts(),
            &[TileKinematicAabbContact2d {
                tile: TileCollisionRect2d {
                    entity: map_entity,
                    column: 1,
                    row: 0,
                    origin: [10.0, 0.0],
                    size: [10.0, 10.0],
                },
                normal: Vec2::new(-1.0, 0.0),
            }]
        );
    }

    #[test]
    fn tile_static_adapter_keeps_snapshot_order_and_bounds_work() {
        let mut world = World::new();
        let first_entity = world.spawn_empty().id();
        let second_entity = world.spawn_empty().id();
        let rectangles = vec![
            TileCollisionRect2d {
                entity: first_entity,
                column: 2,
                row: 4,
                origin: [20.0, 40.0],
                size: [10.0, 20.0],
            },
            TileCollisionRect2d {
                entity: second_entity,
                column: 0,
                row: 0,
                origin: [-10.0, -10.0],
                size: [2.0, 4.0],
            },
        ];
        let limits = TileKinematicAabbLimits2d::new(2).expect("positive bound");

        let colliders =
            build_tile_static_colliders_2d(&rectangles, limits).expect("valid snapshot");
        assert_eq!(colliders[0].source(), rectangles[0]);
        assert_eq!(colliders[0].collider().key(), 0);
        assert_eq!(colliders[0].collider().center(), Vec2::new(25.0, 50.0));
        assert_eq!(colliders[1].source(), rectangles[1]);
        assert_eq!(colliders[1].collider().key(), 1);
        assert_eq!(colliders[1].collider().center(), Vec2::new(-9.0, -8.0));

        assert_eq!(
            build_tile_static_colliders_2d(
                &rectangles,
                TileKinematicAabbLimits2d::new(1).expect("positive")
            ),
            Err(TileKinematicAabbError2d::SnapshotLimitExceeded {
                maximum: 1,
                actual: 2,
            })
        );
    }

    #[test]
    fn tile_kinematic_adapter_has_explicit_extraction_and_geometry_errors() {
        assert!(matches!(
            TileKinematicAabbLimits2d::new(0),
            Err(PhysicsConfigError::InvalidKinematicColliderLimit(0))
        ));

        let mut textures = Assets::new();
        let atlas = region(&mut textures);
        let mut world = World::new();
        world.spawn((
            TileMap2d::new([2, 1], [10.0, 10.0], vec![atlas], vec![Some(0), Some(0)])
                .expect("valid map"),
            TileCollision2d::new([2, 1], vec![true, true]).expect("matching collision cells"),
        ));
        let mover = Aabb2d::new(Vec2::new(1.0, 1.0)).expect("valid mover");
        assert_eq!(
            resolve_kinematic_tilemap_aabb_2d(
                &mut world,
                Vec2::ZERO,
                mover,
                Vec2::ZERO,
                TileKinematicAabbLimits2d::new(1).expect("positive"),
            ),
            Err(TileKinematicAabbError2d::Extraction(
                TileCollisionExtractError::LimitExceeded { maximum: 1 }
            ))
        );

        let entity = world.spawn_empty().id();
        let invalid = [TileCollisionRect2d {
            entity,
            column: 0,
            row: 0,
            origin: [0.0, 0.0],
            size: [0.0, 10.0],
        }];
        assert!(matches!(
            build_tile_static_colliders_2d(
                &invalid,
                TileKinematicAabbLimits2d::new(1).expect("positive"),
            ),
            Err(TileKinematicAabbError2d::InvalidTileCollider {
                source: PhysicsConfigError::InvalidAabb2dHalfExtents(_),
                ..
            })
        ));
    }

    #[test]
    fn sprite_controller_moves_visible_sprite_and_normalizes_diagonal_input() {
        let mut textures = Assets::new();
        let atlas = region(&mut textures);
        let mut world = World::new();
        let mut solid = vec![false; 25];
        for row in 0..5 {
            for column in 0..5 {
                if row == 0 || row == 4 || column == 0 || column == 4 {
                    solid[row * 5 + column] = true;
                }
            }
        }
        world.spawn((
            TileMap2d::new([5, 5], [10.0, 10.0], vec![atlas], vec![Some(0); 25])
                .expect("valid map"),
            TileCollision2d::new([5, 5], solid).expect("matching cells"),
        ));
        let actor = world
            .spawn((
                Sprite2d::new(atlas).with_position([25.0, 25.0]),
                KinematicSpriteController2d::new([4.0, 4.0], 10.0).expect("valid controller"),
            ))
            .id();

        let move_result = step_kinematic_sprite_controller_2d(
            &mut world,
            actor,
            SpriteMoveInput2d::new([1.0, 1.0]).expect("finite input"),
            Duration::from_secs(1),
            TileKinematicAabbLimits2d::new(32).expect("positive bound"),
        )
        .expect("diagonal move stays in room");

        let diagonal = 10.0 * 0.5_f32.sqrt();
        assert_eq!(
            move_result.movement.applied_delta,
            Vec2::new(diagonal, diagonal)
        );
        assert_eq!(
            world.get::<Sprite2d>(actor).expect("sprite").position,
            [25.0 + diagonal, 25.0 + diagonal]
        );
    }

    #[test]
    fn sprite_controller_reports_missing_components_and_blocks_at_wall() {
        let mut textures = Assets::new();
        let atlas = region(&mut textures);
        let mut world = World::new();
        let map =
            TileMap2d::new([2, 1], [10.0, 10.0], vec![atlas], vec![Some(0); 2]).expect("valid map");
        world.spawn((
            map,
            TileCollision2d::new([2, 1], vec![false, true]).expect("matching collision"),
        ));
        let actor = world
            .spawn((
                Sprite2d::new(atlas).with_position([5.0, 5.0]),
                KinematicSpriteController2d::new([2.0, 2.0], 20.0).expect("valid controller"),
            ))
            .id();
        let result = step_kinematic_sprite_controller_2d(
            &mut world,
            actor,
            SpriteMoveInput2d::new([1.0, 0.0]).expect("finite input"),
            Duration::from_secs(1),
            TileKinematicAabbLimits2d::new(4).expect("positive bound"),
        )
        .expect("wall movement resolves");
        assert_eq!(result.movement.final_center, Vec2::new(8.5, 5.0));
        assert_eq!(result.movement.contacts().len(), 1);

        let missing = world.spawn_empty().id();
        assert_eq!(
            step_kinematic_sprite_controller_2d(
                &mut world,
                missing,
                SpriteMoveInput2d::idle(),
                Duration::ZERO,
                TileKinematicAabbLimits2d::new(4).expect("positive bound"),
            ),
            Err(KinematicSpriteControllerError2d::MissingSprite(missing))
        );
    }
}
