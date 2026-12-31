//! M5 high-level 2D composition profile.
//!
//! [`Game2dProfile`] owns the repeated playground wiring: one ECS [`World`] and
//! one [`Game2dScene`]. [`PlayableLoop2d`] adds top-down input → kinematic step
//! → animation → camera follow → render. With feature `character-2d`,
//! `PlatformerPlayable2d` adds Rapier gravity/jump with sprite↔body sync.
//! Opt-in [`yuyib_game_2d::SpriteAnimator2d`] state machines are stepped from
//! [`Game2dProfile::step_animations`].
//! Use `packed-maps` for prebuilt maps or `cooked-world` for a ZIP of linked
//! floors. Enable `world-maps` for source TMX or `world-bundle` for both paths.

#![forbid(unsafe_code)]

#[cfg(feature = "cooked-world")]
pub mod world_bundle;
#[cfg(feature = "world-file")]
pub mod world_file;
#[cfg(feature = "packed-maps")]
pub mod world_maps;
#[cfg(feature = "cooked-world")]
mod world_scene;

#[cfg(feature = "cooked-world")]
pub use world_scene::{WorldFloor2d, WorldScene2d};

mod camera_director;
mod camera_follow;
mod daylight;
mod fog_fade;
mod level_nav;
mod location_stack;
mod map_camera;
mod playable_loop;
mod tile_route;

#[cfg(feature = "character-2d")]
mod platformer_playable;
#[cfg(feature = "character-2d")]
mod top_down_playable;

pub use camera_director::{CameraCut2d, CameraDirector2d};
pub use camera_follow::{
    CameraFollow2d, CameraFollowRuntime2d, CameraShake2d, WorldBounds2d, WorldBoundsError2d,
};
pub use daylight::{
    DaylightClock2d, DaylightCycle2d, DaylightError2d, DaylightKey2d, DaylightSample2d,
};
pub use fog_fade::FogFade2d;
pub use level_nav::{LevelCell2d, LevelFlow2d, LevelFlowUpdate2d, LevelNav2d, LevelNavError2d};
pub use location_stack::{
    LocationFrame2d, LocationPortal2d, LocationPortalAction2d, LocationStack2d,
    LocationStackError2d,
};
pub use map_camera::{MapCamera2d, MapEdgeIndicator2d};
pub use playable_loop::{PlayableLoop2d, PlayableLoopDesc2d, PlayableLoopError2d};
pub use tile_route::{
    TileRoute2d, TileRouteConfig2d, TileRouteError2d, TileRouteOutcome2d, TileRoutePlan2d,
    TileRoutePreview2d, TileRouteResumeError2d, TileRouteUpdate2d,
};

#[cfg(feature = "character-2d")]
pub use platformer_playable::{
    PlatformerPlayable2d, PlatformerPlayableDesc2d, PlatformerPlayableError2d, physics_to_sprite,
};
#[cfg(feature = "character-2d")]
pub use top_down_playable::{
    TopDownFrame2d, TopDownPlayable2d, TopDownPlayableDesc2d, TopDownPlayableError2d, TopDownPose2d,
};

use std::{error::Error, fmt, time::Duration};

use yuyib_2d::TextureHandle;
use yuyib_ecs::prelude::World;
use yuyib_game_2d::{
    Game2dScene, Game2dSceneConfig, Game2dSceneError, Game2dSceneStats, TextureQueueError2d,
    step_sprite_animators_2d, step_tile_map_animations_2d,
};
use yuyib_image::DecodedImage;
use yuyib_render::RenderFrame;

/// Owns a 2D ECS world and high-level scene renderer.
pub struct Game2dProfile {
    world: World,
    scene: Game2dScene,
}

impl Game2dProfile {
    /// Creates a profile with an empty world and the supplied scene policy.
    #[must_use]
    pub fn new(config: Game2dSceneConfig) -> Self {
        Self {
            world: World::new(),
            scene: Game2dScene::new(config),
        }
    }

    /// Returns the ECS world.
    #[must_use]
    pub const fn world(&self) -> &World {
        &self.world
    }

    /// Returns a mutable ECS world escape hatch.
    pub const fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Returns the 2D scene.
    #[must_use]
    pub const fn scene(&self) -> &Game2dScene {
        &self.scene
    }

    /// Returns a mutable 2D scene escape hatch.
    pub const fn scene_mut(&mut self) -> &mut Game2dScene {
        &mut self.scene
    }

    /// Queues a decoded texture for GPU publication on later renders.
    ///
    /// # Errors
    ///
    /// Forwards [`Game2dScene::queue_texture`] failures.
    pub fn queue_texture(
        &mut self,
        handle: TextureHandle,
        image: DecodedImage,
    ) -> Result<(), Game2dProfileError> {
        self.scene
            .queue_texture(handle, image)
            .map_err(Game2dProfileError::TextureQueue)
    }

    /// Advances sprites and tile animations in the owned world by `delta`.
    ///
    /// Drives opt-in [`yuyib_game_2d::SpriteAnimator2d`] state machines when
    /// present, then steps every [`yuyib_game_2d::AnimatedSprite2d`].
    /// Includes standalone maps and only the active map of each level
    /// collection. Do not separately call [`step_tile_map_animations_2d`]
    /// in the same simulation step.
    pub fn step_animations(&mut self, delta: Duration) {
        step_sprite_animators_2d(&mut self.world, delta);
        step_tile_map_animations_2d(&mut self.world, delta);
    }

    /// Renders the owned world through [`Game2dScene`].
    ///
    /// # Errors
    ///
    /// Forwards [`Game2dScene::render`] failures.
    pub fn render(
        &mut self,
        frame: &mut RenderFrame<'_>,
    ) -> Result<Game2dSceneStats, Game2dProfileError> {
        self.scene
            .render(frame, &mut self.world)
            .map_err(Game2dProfileError::Render)
    }
}

/// Failure while driving a 2D profile.
#[derive(Debug)]
pub enum Game2dProfileError {
    /// Texture queue rejected the upload.
    TextureQueue(TextureQueueError2d),
    /// Scene render failed.
    Render(Game2dSceneError),
}

impl fmt::Display for Game2dProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TextureQueue(error) => write!(f, "2d profile texture queue: {error}"),
            Self::Render(error) => write!(f, "2d profile render: {error}"),
        }
    }
}

impl Error for Game2dProfileError {}

#[cfg(test)]
mod tests {
    use super::Game2dProfile;
    use yuyib_game_2d::Game2dSceneConfig;

    #[cfg(feature = "packed-maps")]
    #[test]
    fn profile_advances_tile_timelines_once_per_step() {
        use std::time::Duration;
        use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
        use yuyib_assets::Assets;
        use yuyib_game_2d::{TileAnimFrame2d, TileMap2d, TileRegionAnimation2d};

        let mut profile = Game2dProfile::new(Game2dSceneConfig::default());
        let size = TextureSize::new(1, 1).unwrap();
        let mut textures = Assets::new();
        let handle = textures.insert(Texture::new(size));
        let region = TextureRegion::new(handle, size, PixelPoint::default(), size).unwrap();
        let duration = Duration::from_millis(100);
        let frames = [0, 1]
            .map(|region_index| TileAnimFrame2d { region_index, duration })
            .to_vec();
        let map = TileMap2d::new([1, 1], [1.0; 2], vec![region; 2], vec![Some(0)])
            .unwrap()
            .with_region_animations(vec![TileRegionAnimation2d::new(0, frames).unwrap()])
            .unwrap();
        let entity = profile.world_mut().spawn(map).id();
        for expected in [1, 0] {
            profile.step_animations(duration);
            let map = profile.world().get::<TileMap2d>(entity).unwrap();
            assert_eq!(map.region_animations()[0].current_region_index(), expected);
        }
    }

    #[test]
    fn profile_constructs() {
        let mut profile = Game2dProfile::new(Game2dSceneConfig::default());
        profile.scene_mut().camera_mut().position = [1.0, 2.0];
        assert_eq!(profile.scene_mut().camera_mut().position, [1.0, 2.0]);
        let _ = profile.world_mut();
    }
}
