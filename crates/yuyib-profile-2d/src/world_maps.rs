//! Grid and image rules shared by world authoring and rendering.
//! Source maps and cooked windows must describe the same terrain.

use crate::world_file::{MAX_CELLS, WorldError};
#[cfg(feature = "world-maps")]
use yuyib_assets::ImportSource;
use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};
use yuyib_image::{DecodePolicy, DecodedImage, decode_bytes};
use yuyib_tiled::{
    ImportedTiledMap,
    cook::atlas::{AtlasMap, MAX_PNG_BYTES, decode_atlas_pack},
};
#[cfg(feature = "world-maps")]
use yuyib_tiled::{TiledImportLimits, TiledMapImporter};

type Result<T> = std::result::Result<T, WorldError>;

fn asset(err: impl std::error::Error + Send + Sync + 'static) -> WorldError {
    WorldError::Asset(Box::new(err))
}

/// Maximum decoded byte count of a single RGBA8 atlas.
pub const MAX_RGBA: usize = 4096 * 4096 * 4;
/// Maximum objects in one layer.
pub const MAX_MARKERS: usize = 512;

const MAX_AXIS: u32 = 256;
const MAX_OBJECT_LAYERS: usize = 8;
const MAX_VISUAL_LAYERS: usize = 8;

/// Import limits for a single-atlas Tiled level.
#[cfg(feature = "world-maps")]
#[must_use]
pub fn limits() -> TiledImportLimits {
    TiledImportLimits {
        max_width: MAX_AXIS,
        max_height: MAX_AXIS,
        max_tilesets: 1,
        max_objects_per_layer: MAX_MARKERS,
        max_object_layers: MAX_OBJECT_LAYERS,
        max_visual_tile_layers: MAX_VISUAL_LAYERS,
        ..Default::default()
    }
}

/// Read one source TMX from memory. The atlas must be a sibling PNG.
///
/// # Errors
/// Rejects invalid source data, non-local atlas names and incompatible grids.
#[cfg(feature = "world-maps")]
pub fn source_map(tmx: &[u8]) -> Result<ImportedTiledMap> {
    let map = TiledMapImporter::new(limits())
        .map_err(asset)?
        .import_map(ImportSource::new("preview.tmx", tmx))
        .map_err(asset)?
        .asset;
    check_grid(&map)?;
    crate::world_file::sibling_name(map.image_uri(), &["png"])?;
    Ok(map)
}

/// Read an embedded map and compressed PNG without opening a sidecar.
/// Call [`decode_atlas`] before using the image.
///
/// # Errors
/// Rejects invalid package contents or incompatible grids.
pub fn packed_map(bytes: &[u8]) -> Result<(ImportedTiledMap, Vec<u8>)> {
    let AtlasMap { map, png } = decode_atlas_pack(bytes).map_err(asset)?;
    check_grid(&map)?;
    Ok((map, png))
}

/// Apply the same limits to the cooked path as the source path.
///
/// # Errors
/// A level must be a zero-origin grid within the layer and object limits.
pub fn check_grid(map: &ImportedTiledMap) -> Result<()> {
    let [width, height] = map.grid();
    if width > MAX_AXIS
        || height > MAX_AXIS
        || map.tile_origin() != [0, 0]
        || map.visual_layers().len() > MAX_VISUAL_LAYERS
        || map.object_layers().len() > MAX_OBJECT_LAYERS
        || map
            .object_layers()
            .iter()
            .any(|layer| layer.objects().len() > MAX_MARKERS)
    {
        return Err(WorldError::Invalid("map exceeds the world level limits"));
    }
    Ok(())
}

/// Decode a complete atlas with bounded memory.
///
/// # Errors
/// Returns an error for corrupt data, excessive dimensions or a size mismatch.
pub fn decode_atlas(map: &ImportedTiledMap, png: &[u8]) -> Result<DecodedImage> {
    let image = decode_bytes(
        png,
        DecodePolicy::default()
            .with_max_width(4096)
            .with_max_height(4096)
            .with_max_encoded_bytes(MAX_PNG_BYTES)
            .with_max_pixels(4096 * 4096)
            .with_max_rgba_bytes(MAX_RGBA),
    )
    .map_err(asset)?;
    let actual = image.texture().size();
    if [actual.width(), actual.height()] != map.image_pixel_size() {
        return Err(WorldError::Invalid("atlas dimensions differ from TMX"));
    }
    Ok(image)
}

/// Walls and floor coverage at tile resolution. Missing floors and walls
/// both block movement, but only walls are rendered as vertical geometry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Terrain {
    grid: [u32; 2],
    walls: Vec<bool>,
    coverage: Option<Vec<bool>>,
}

impl Terrain {
    /// Combine collision cells and occupied `walls` layers. A missing `floor`
    /// layer means continuous ground. Decorative views may request a full slab
    /// for ambiguous floors by disabling routing.
    ///
    /// # Errors
    /// Rejects misaligned walls, invalid grids and ambiguous routable floors.
    pub fn new(map: &ImportedTiledMap, routing: bool) -> Result<Self> {
        check_grid(map)?;
        let mut walls = map.solid().to_vec();
        let mut coverage = None;
        let mut seen_floor = false;
        for layer in map.visual_layers() {
            // Exact source transform. A small parallax error grows with camera travel.
            let aligned = layer.offset_px().into_iter().all(|d| d == 0.0)
                && layer.parallax().map(f32::to_bits) == [1.0_f32.to_bits(); 2];
            if layer.name().eq_ignore_ascii_case("walls") {
                if !aligned {
                    return Err(WorldError::Invalid(
                        "walls must be aligned with the map grid",
                    ));
                }
                for (wall, tile) in walls.iter_mut().zip(layer.cells()) {
                    *wall |= tile.is_some();
                }
            } else if layer.name().eq_ignore_ascii_case("floor") {
                if seen_floor || !aligned {
                    if routing {
                        return Err(WorldError::Invalid(
                            "route needs a single grid-aligned floor layer",
                        ));
                    }
                    coverage = None;
                } else if layer.cells().iter().any(Option::is_none) {
                    coverage = Some(layer.cells().iter().map(Option::is_some).collect());
                }
                seen_floor = true;
            }
        }
        Ok(Self {
            grid: map.grid(),
            walls,
            coverage,
        })
    }

    /// Build navigation data for this map, with gaps treated as obstacles.
    ///
    /// # Errors
    /// Propagates collision grid and navigation limits.
    pub fn nav(&self) -> Result<TileNavGrid2d> {
        let mut solid = self.walls.clone();
        if let Some(floor) = &self.coverage {
            for (blocked, occupied) in solid.iter_mut().zip(floor) {
                *blocked |= !occupied;
            }
        }
        let collision = TileCollision2d::new(self.grid, solid).map_err(asset)?;
        TileNavGrid2d::from_collision(self.grid, &collision).map_err(asset)
    }

    /// Move the row-major wall and optional floor masks into a renderer.
    #[must_use]
    pub fn into_parts(self) -> (Vec<bool>, Option<Vec<bool>>) {
        (self.walls, self.coverage)
    }
}

/// Aggregate geometry and image limits, counting repeated maps separately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budget {
    cells: usize,
    layer_cells: usize,
    pixels: u64,
    encoded: usize,
}

impl Budget {
    /// Reserve one level before decoding the image or constructing scene data.
    ///
    /// # Errors
    /// Fails without changing totals if the grid, atlas or aggregate is too large.
    pub fn include(&mut self, map: &ImportedTiledMap, encoded: usize) -> Result<()> {
        check_grid(map)?;
        let [w, h] = map.grid().map(|n| n as usize);
        let [x, y] = map.image_pixel_size();
        if x > 4096 || y > 4096 || encoded > MAX_PNG_BYTES {
            return Err(WorldError::Invalid("world atlas exceeds level limits"));
        }
        let next = Self {
            cells: self.cells + w * h,
            layer_cells: self.layer_cells + w * h * map.visual_layers().len(),
            pixels: self.pixels + u64::from(x) * u64::from(y),
            encoded: self.encoded + encoded,
        };
        if next.cells > MAX_CELLS
            || next.layer_cells > 512 * 1024
            || next.pixels > 32 * 1024 * 1024
            || next.encoded > 32 * 1024 * 1024
        {
            return Err(WorldError::Invalid("world grid or atlas budget exceeded"));
        }
        *self = next;
        Ok(())
    }
}

/// One floor in manifest order, ready for texture publication and navigation.
pub struct LoadedLevel {
    /// Geometry and object layers, with the original atlas coordinates.
    pub map: ImportedTiledMap,
    /// Decoded pixels. Register the texture before binding the map to a scene.
    pub atlas: DecodedImage,
    /// Independent wall and floor masks for a blockout or minimap.
    pub terrain: Terrain,
    /// Navigation at tile resolution.
    pub nav: TileNavGrid2d,
}

/// A complete set of validated levels for an application or preview.
pub struct LoadedWorld {
    /// IDs, links and requested route.
    pub manifest: crate::world_file::Manifest,
    /// Entries have the same indices as the manifest, even with repeated maps.
    pub levels: Vec<LoadedLevel>,
    /// Checked exits and the optional cross-floor route.
    pub plan: crate::world_file::Plan,
}

impl LoadedWorld {
    /// Borrow the loaded grids for path queries beyond the optional trip.
    ///
    /// # Errors
    /// Rejects inconsistent level counts, invalid links and blocked portals.
    pub fn navigation(&self) -> Result<crate::LevelNav2d<'_>> {
        if self.manifest.levels.len() != self.levels.len() {
            return Err(WorldError::Invalid("expected one grid per level"));
        }
        let grids = self
            .manifest
            .levels
            .iter()
            .zip(&self.levels)
            .map(|(level, data)| (level.id.as_str(), &data.nav))
            .collect::<Vec<_>>();
        self.manifest.navigation(&grids)
    }

    /// Resolve file names through the host, then decode images and plan once.
    /// No filesystem calls or graphics device are required.
    ///
    /// # Errors
    /// Stops on any invalid declaration, map, atlas, budget, portal or route.
    /// The caller receives a world only after the last check succeeds.
    pub fn load_with<E: From<WorldError>>(
        manifest: crate::world_file::Manifest,
        mut resolve: impl FnMut(&str) -> std::result::Result<(ImportedTiledMap, Vec<u8>), E>,
    ) -> std::result::Result<Self, E> {
        manifest.validate()?;
        let mut budget = Budget::default();
        let mut levels = Vec::with_capacity(manifest.levels.len());
        for level in &manifest.levels {
            let (map, png) = resolve(&level.map)?;
            budget.include(&map, png.len())?;
            let terrain = Terrain::new(&map, true)?;
            let nav = terrain.nav()?;
            let atlas = decode_atlas(&map, &png)?;
            levels.push(LoadedLevel {
                map,
                atlas,
                terrain,
                nav,
            });
        }
        let grids = manifest
            .levels
            .iter()
            .zip(&levels)
            .map(|(level, data)| (level.id.as_str(), &data.nav))
            .collect::<Vec<_>>();
        let plan = manifest.plan(&grids)?;
        Ok(Self {
            manifest,
            levels,
            plan,
        })
    }
}

#[cfg(all(test, feature = "world-maps"))]
mod tests {
    use super::*;
    const TMX: &[u8] = br#"<map version="1.10" orientation="orthogonal" width="3" height="2" tilewidth="32" tileheight="32" infinite="0">
      <tileset firstgid="1" name="tiles" tilewidth="32" tileheight="32" tilecount="2" columns="2">
          <image source="tile.png" width="64" height="32"/>
      </tileset>
      <layer id="1" name="floor" width="3" height="2"><data encoding="csv">1,1,1,1,0,1</data></layer>
      <layer id="2" name="walls" width="3" height="2"><data encoding="csv">0,2,0,0,0,0</data></layer>
    </map>"#;

    #[test]
    fn holes_and_walls_have_distinct_masks_but_both_block_travel() -> Result<()> {
        let map = source_map(TMX)?;
        let terrain = Terrain::new(&map, true)?;
        let nav = terrain.nav()?;
        assert!(nav.is_walkable([0, 1]));
        assert!(!nav.is_walkable([1, 1]));
        assert!(!nav.is_walkable([1, 0]));
        let (walls, floor) = terrain.into_parts();
        assert_eq!(walls, [false, true, false, false, false, false]);
        assert_eq!(floor.unwrap(), [true, true, true, true, false, true]);
        assert!(decode_atlas(&map, b"bad").is_err());
        let mismatch = yuyib_image::encode_png_rgba8(1, 1, &[255; 4]).unwrap();
        assert!(decode_atlas(&map, &mismatch).is_err());
        let data = yuyib_image::encode_png_rgba8(64, 32, &vec![255; 64 * 32 * 4]).unwrap();
        decode_atlas(&map, &data)?;
        let xml = std::str::from_utf8(TMX)
            .unwrap()
            .replace("tile.png", "../tile.png");
        assert!(source_map(xml.as_bytes()).is_err());
        Ok(())
    }

    #[test]
    fn limits_count_all_loaded_levels_including_repeated_maps() -> Result<()> {
        let (sample, png) = (source_map(TMX)?, [0_u8; 23]);
        let cells = 3 * 2;
        let mut budget = Budget {
            cells: MAX_CELLS - cells,
            layer_cells: 512 * 1024 - cells * sample.visual_layers().len(),
            pixels: 32 * 1024 * 1024 - 64 * 32,
            encoded: 32 * 1024 * 1024 - png.len(),
        };
        budget.include(&sample, png.len())?;
        for mut full in [
            Budget {
                cells: budget.cells,
                ..Budget::default()
            },
            Budget {
                layer_cells: budget.layer_cells,
                ..Budget::default()
            },
            Budget {
                pixels: budget.pixels,
                ..Budget::default()
            },
            Budget {
                encoded: budget.encoded,
                ..Budget::default()
            },
        ] {
            let before = full;
            assert!(full.include(&sample, png.len()).is_err());
            assert_eq!(full, before);
        }
        Ok(())
    }
}
