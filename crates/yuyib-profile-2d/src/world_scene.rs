//! A cooked world as one 2D ECS scene. Each floor has its own render mask.

use crate::{
    Game2dProfile, LevelNav2d, world_bundle,
    world_file::{Cell, Location, Manifest, Plan, WorldError},
    world_maps::Terrain,
};
use std::collections::BTreeMap;
use yuyib_2d::{Texture, TextureHandle};
use yuyib_assets::{Assets, content_hash_blake3};
use yuyib_ecs::prelude::{Entity, ViewMask};
use yuyib_game_2d::{Game2dSceneConfig, TileNavGrid2d};
use yuyib_tiled::ImportedTiledObjectLayer2d;

type Result<T> = std::result::Result<T, WorldError>;

/// Metadata for an installed floor. Its visual layers are ECS entities.
/// The read-only navigation data describes the authored map, not later ECS edits.
pub struct WorldFloor2d {
    /// Membership for new floor-specific sprites. Do not include the base bit.
    pub mask: ViewMask,
    /// Atlas handle in the world's texture store.
    pub texture: TextureHandle,
    /// One entity per visual layer in original order.
    pub layers: Vec<Entity>,
    /// Imported object layers, retained for application-specific spawning.
    pub objects: Vec<ImportedTiledObjectLayer2d>,
    /// Distinct walls and missing floor cells for drawing or physics.
    pub terrain: Terrain,
    /// Navigation restricted to walkable cells on this floor.
    pub nav: TileNavGrid2d,
}

/// One ECS world, camera and texture cache for all floors.
/// Changing floors updates only camera visibility. Simulation remains with the host.
pub struct WorldScene2d {
    profile: Game2dProfile,
    textures: Assets<Texture>,
    manifest: Manifest,
    plan: Plan,
    floors: Vec<WorldFloor2d>,
    active: usize,
}

impl WorldScene2d {
    /// Validate a ZIP produced by `mapcheck bundle`, bind visual layers to the ECS
    /// and queue each distinct atlas once, starting with the active floor. Maps
    /// with identical RGBA pixels and dimensions share a handle. The start of
    /// the trip selects the floor, or the first floor if there is no trip. No disk or GPU
    /// access is required. Texture uploads obey the profile's per-frame budget.
    ///
    /// # Errors
    /// Rejects invalid bundles, non-positive or non-finite world tile dimensions,
    /// binding errors and texture budgets too small to hold the map set.
    pub fn from_bundle(
        bytes: &[u8],
        tile_size: [f32; 2],
        config: Game2dSceneConfig,
    ) -> Result<Self> {
        if tile_size.iter().any(|v| !v.is_finite() || *v <= 0.) {
            return Err(WorldError::Invalid(
                "expected positive finite world tile dimensions",
            ));
        }
        let world = world_bundle::load(bytes)?;
        let first = world
            .plan
            .route
            .as_ref()
            .and_then(|path| path.first())
            .map_or(0, |p| p.0);
        let capacity = config.texture_cache.max_resident_textures();
        let mut profile = Game2dProfile::new(config);
        let mut textures = Assets::<Texture>::new();
        let mut handles = BTreeMap::new();
        let mut floors = Vec::with_capacity(world.levels.len());
        let mut levels = world.levels.into_iter().enumerate().collect::<Vec<_>>();
        // The upload queue is FIFO. Put the initial view first even when only
        // one texture fits in a frame. Keep the original indices for masks.
        levels.swap(0, first);
        for (i, data) in levels {
            let key = (
                data.map.image_pixel_size(),
                content_hash_blake3(data.atlas.pixels()),
            );
            let texture = if let Some(&known) = handles.get(&key) {
                known
            } else {
                if handles.len() >= capacity {
                    return Err(WorldError::Invalid(
                        "texture cache cannot hold every world map",
                    ));
                }
                let handle = textures.insert(data.atlas.texture().clone());
                profile
                    .queue_texture(handle, data.atlas)
                    .map_err(|e| WorldError::Asset(Box::new(e)))?;
                handles.insert(key, handle);
                handle
            };
            let (maps, _, objects) = data
                .map
                .bind_texture_with_world_tile_size(texture, tile_size)
                .map_err(|e| WorldError::Asset(Box::new(e)))?
                .into_parts();
            // The manifest allows up to eight floors. Bit zero stays available
            // to ordinary shared sprites without a ViewMask.
            let mask = ViewMask::from_bits(1_u64 << (i + 1));
            let layers = maps
                .into_iter()
                .map(|map| profile.world_mut().spawn((map, mask)).id())
                .collect();
            floors.push(WorldFloor2d {
                mask,
                texture,
                layers,
                objects,
                nav: data.nav,
                terrain: data.terrain,
            });
        }
        floors.swap(0, first);
        let mut scene = Self {
            profile,
            textures,
            manifest: world.manifest,
            plan: world.plan,
            floors,
            active: first,
        };
        scene.select(first);
        Ok(scene)
    }

    fn select(&mut self, index: usize) {
        self.active = index;
        let mask = ViewMask::from_bits(self.floors[index].mask.bits() | ViewMask::BASE.bits());
        self.profile.scene_mut().set_view_mask(mask);
    }

    /// Show one named floor plus shared sprites. Keeps the camera transform.
    ///
    /// # Errors
    /// An unknown ID leaves the current view unchanged.
    pub fn activate(&mut self, id: &str) -> Result<()> {
        self.select(self.manifest.index(id)?);
        Ok(())
    }

    /// Follow an authored exit on the active floor. Returns the arrival cell
    /// on the new floor. A missing exit leaves the view untouched.
    /// Use [`Self::try_follow_exit`] if moving the actor can fail.
    pub fn follow_exit(&mut self, cell: Cell) -> Option<Cell> {
        self.try_follow_exit(cell, |_, _, (_, arrival)| {
            Ok::<_, std::convert::Infallible>(arrival)
        })
        .unwrap_or_else(|never| match never {})
    }

    /// Move an actor before showing the destination floor.
    ///
    /// The callback receives the shared profile, the destination floor and the
    /// target (manifest index, arrival cell). A missing or one-way return exit
    /// yields `Ok(None)` without invoking the callback. On success the destination
    /// mask is installed and the callback's result is returned.
    ///
    /// # Errors
    /// Propagates a rejected move without selecting a new floor. The callback
    /// owns its own mutations. Validate before writing to the profile or use a
    /// relocation operation that leaves the actor unchanged on failure.
    pub fn try_follow_exit<T, E>(
        &mut self,
        cell: Cell,
        transfer: impl FnOnce(&mut Game2dProfile, &WorldFloor2d, Location) -> std::result::Result<T, E>,
    ) -> std::result::Result<Option<T>, E> {
        let Some(&target) = self.plan.floors[self.active].exits.get(&cell) else {
            return Ok(None);
        };
        let moved = transfer(&mut self.profile, &self.floors[target.0], target)?;
        self.select(target.0);
        Ok(Some(moved))
    }

    /// ID of the floor selected for rendering and navigation.
    #[must_use]
    pub fn active_id(&self) -> &str {
        &self.manifest.levels[self.active].id
    }

    /// Data for the selected floor.
    #[must_use]
    pub fn active(&self) -> &WorldFloor2d {
        &self.floors[self.active]
    }

    /// All floors in manifest order.
    #[must_use]
    pub fn floors(&self) -> &[WorldFloor2d] {
        &self.floors
    }

    /// Names, connections and optional trip from the bundle.
    #[must_use]
    pub const fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Checked transfer destinations and optional shortest route.
    #[must_use]
    pub const fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Query paths across the original floor grids without reading the bundle again.
    ///
    /// # Errors
    /// Propagates grid and portal validation errors from [`Manifest::navigation`].
    pub fn navigation(&self) -> Result<LevelNav2d<'_>> {
        let grids = self
            .manifest
            .levels
            .iter()
            .zip(&self.floors)
            .map(|(level, floor)| (level.id.as_str(), &floor.nav))
            .collect::<Vec<_>>();
        self.manifest.navigation(&grids)
    }

    /// Access the shared world and renderer.
    #[must_use]
    pub const fn profile(&self) -> &Game2dProfile {
        &self.profile
    }

    /// Render or extend the world. Calling [`Self::activate`] reinstates the
    /// floor filter if the host has changed the profile's view mask.
    pub const fn profile_mut(&mut self) -> &mut Game2dProfile {
        &mut self.profile
    }

    /// Allocate additional sprite handles in the same store as the floor atlases.
    /// The caller must keep installed atlas handles valid.
    pub fn textures_mut(&mut self) -> &mut Assets<Texture> {
        &mut self.textures
    }
}
