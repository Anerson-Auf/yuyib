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
    game_2d::{Game2dScene, Game2dSceneError, SceneSnapshot2d},
    render_2d::Camera2d,
};
#[cfg(feature = "three-d")]
use std::rc::Rc;

type CameraSource<C> = Box<dyn FnMut(&World, RenderViewport) -> C>;

/// A sprite and tile layer. Queue decoded textures on the scene before registration.
#[cfg(feature = "two-d-runtime")]
pub struct SceneView2d {
    scene: Game2dScene,
    camera: Option<CameraSource<Camera2d>>,
}

#[cfg(feature = "two-d-runtime")]
impl SceneView2d {
    /// Retain the renderer and its texture cache across frames.
    #[must_use]
    pub fn new(scene: Game2dScene) -> Self {
        Self {
            scene,
            camera: None,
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
        self.scene.draw_snapshot(frame, &snapshot).map(|_| ())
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
