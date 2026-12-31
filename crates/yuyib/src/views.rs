//! Standard camera views for Application and Game. Own resources in each
//! layer and pass only an owned snapshot into its drawing phase.

use crate::{
    app::ViewLayer,
    ecs::prelude::World,
    render::{RenderFrame, RenderViewport},
};
#[cfg(feature = "three-d")]
use crate::{
    assets::Assets,
    model::Model,
    render_3d::{Camera3d, Game3dScene, Game3dSceneError, SceneSnapshot3d},
};
#[cfg(feature = "two-d-runtime")]
use crate::{
    game_2d::{Game2dScene, Game2dSceneError, Game2dSceneStats, SceneSnapshot2d},
    render_2d::Camera2d,
    two_d::TextureHandle,
};
#[cfg(feature = "three-d")]
use std::rc::Rc;

type CameraSource<C> = Box<dyn FnMut(&World, RenderViewport) -> C>;

#[cfg(feature = "two-d-runtime")]
type DrawObserver2d = Box<dyn FnMut(SceneDraw2d<'_>)>;

#[cfg(all(test, feature = "two-d-runtime"))]
mod residency;

/// One successful layer draw, observed before any cache changes by the callback.
#[cfg(feature = "two-d-runtime")]
pub struct SceneDraw2d<'a> {
    /// Work reported by [`Game2dScene::draw_snapshot`].
    pub stats: Game2dSceneStats,
    /// Queued images are waiting for a resident slot. A per-frame byte limit
    /// alone leaves this false because another draw can make progress.
    pub uploads_blocked: bool,
    scene: &'a mut Game2dScene,
}

#[cfg(feature = "two-d-runtime")]
impl SceneDraw2d<'_> {
    /// Release a texture for future draws. Returns false for an unknown handle.
    ///
    /// As in [`Game2dScene::remove_texture`], removing a pending image cancels
    /// its upload and removing any array layer releases the entire array.
    pub fn remove_texture(&mut self, handle: TextureHandle) -> bool {
        self.scene.remove_texture(handle)
    }
}

/// A sprite and tile layer. Queue decoded textures on the scene before registration.
#[cfg(feature = "two-d-runtime")]
pub struct SceneView2d {
    scene: Game2dScene,
    camera: Option<CameraSource<Camera2d>>,
    on_draw: Option<DrawObserver2d>,
}

#[cfg(feature = "two-d-runtime")]
impl SceneView2d {
    /// Retain the renderer and its texture cache across frames.
    #[must_use]
    pub fn new(scene: Game2dScene) -> Self {
        Self {
            scene,
            camera: None,
            on_draw: None,
        }
    }

    /// Resolve a camera from current ECS data and the exact viewport before culling.
    #[must_use]
    pub fn with_camera(
        mut self,
        camera: impl FnMut(&World, RenderViewport) -> Camera2d + 'static,
    ) -> Self {
        self.camera = Some(Box::new(camera));
        self
    }

    /// Observe each successful draw of this layer on the render thread.
    ///
    /// Recorded sprite commands retain their bindings even while GPU completion
    /// and presentation are pending. The callback can release textures that
    /// future frames no longer need. The reported counts and `uploads_blocked`
    /// describe the draw before any removals.
    ///
    /// This layer requests another frame only if uploads can progress after the
    /// callback. If it stays blocked, trigger a redraw when a slot can be freed.
    ///
    /// ```
    /// use yuyib::{game_2d::Game2dScene, two_d::TextureHandle, views::SceneView2d};
    ///
    /// fn map_view(scene: Game2dScene, mut retired: Vec<TextureHandle>) -> SceneView2d {
    ///     SceneView2d::new(scene).on_draw(move |mut draw| {
    ///         if draw.uploads_blocked && let Some(old) = retired.pop() {
    ///             // The application tracks which residents are safe to retire.
    ///             let removed = draw.remove_texture(old);
    ///             eprintln!("{} waiting, removed {old:?}: {removed}", draw.stats.pending_textures);
    ///         }
    ///     })
    /// }
    /// ```
    #[must_use]
    pub fn on_draw(mut self, callback: impl FnMut(SceneDraw2d<'_>) + 'static) -> Self {
        self.on_draw = Some(Box::new(callback));
        self
    }
}

#[cfg(feature = "two-d-runtime")]
impl ViewLayer<World> for SceneView2d {
    type Snapshot = SceneSnapshot2d;
    type Error = Game2dSceneError;

    fn extract(
        &mut self,
        world: &mut World,
        view: RenderViewport,
    ) -> Result<Self::Snapshot, Self::Error> {
        if let Some(camera) = &mut self.camera {
            *self.scene.camera_mut() = camera(world, view);
        }
        self.scene
            .extract_snapshot(world, [view.width(), view.height()])
    }

    fn draw(
        &mut self,
        frame: &mut RenderFrame<'_>,
        snapshot: Self::Snapshot,
    ) -> Result<(), Self::Error> {
        let stats = self.scene.draw_snapshot(frame, &snapshot)?;
        if let Some(callback) = &mut self.on_draw {
            drop(snapshot);
            callback(SceneDraw2d {
                stats,
                uploads_blocked: stats.pending_textures > 0 && !self.scene.can_upload_pending(),
                scene: &mut self.scene,
            });
        }
        Ok(())
    }

    fn needs_redraw(&self) -> bool {
        self.scene.can_upload_pending()
    }
}

/// A model layer with a shared immutable asset store and its own render caches.
#[cfg(feature = "three-d")]
pub struct SceneView3d {
    scene: Game3dScene,
    models: Rc<Assets<Model>>,
    camera: Option<CameraSource<Camera3d>>,
}

#[cfg(feature = "three-d")]
impl SceneView3d {
    /// The model store must own the handles used by the source world.
    #[must_use]
    pub fn new(scene: Game3dScene, models: impl Into<Rc<Assets<Model>>>) -> Self {
        Self {
            scene,
            models: models.into(),
            camera: None,
        }
    }

    /// Sample a camera before selecting LODs, lights and visible meshes.
    #[must_use]
    pub fn with_camera(
        mut self,
        camera: impl FnMut(&World, RenderViewport) -> Camera3d + 'static,
    ) -> Self {
        self.camera = Some(Box::new(camera));
        self
    }
}

#[cfg(feature = "three-d")]
impl ViewLayer<World> for SceneView3d {
    type Snapshot = SceneSnapshot3d;
    type Error = Game3dSceneError;

    fn extract(
        &mut self,
        world: &mut World,
        view: RenderViewport,
    ) -> Result<Self::Snapshot, Self::Error> {
        if let Some(camera) = &mut self.camera {
            *self.scene.camera_mut() = camera(world, view);
        }
        self.scene
            .extract_snapshot(world, &self.models, [view.width(), view.height()])
    }

    fn draw(
        &mut self,
        frame: &mut RenderFrame<'_>,
        snapshot: Self::Snapshot,
    ) -> Result<(), Self::Error> {
        self.scene
            .draw_snapshot(frame, &self.models, &snapshot)
            .map(|_| ())
    }
}
