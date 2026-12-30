//! Bounded LDtk JSON → [`ImportedTiledMap`] importer (M7).
//!
//! Orthogonal square-grid levels with `Tiles` / `AutoLayer`, optional `IntGrid`
//! solid, and `Entities` as point/rect objects. Embedded levels work out of the
//! box; separate `.ldtkl` files are resolved when the host supplies
//! [`ExternalLdtkLevelBytes`]. Multiple tilesets are concatenated into global
//! region indices (same bind contract as Tiled multi-tileset).
//!
//! World placement (`worldLayout`, `worldX`/`worldY`, `__neighbours`) is a
//! separate readout via [`LdtkProjectImporter::import_world_layout`] — it is
//! not folded into [`ImportedTiledMap`].

use std::{borrow::Cow, collections::BTreeSet};

use serde::Deserialize;
use yuyib_2d::{PixelPoint, TextureSize};
use yuyib_assets::{
    AssetImporter, ImportContext, ImportDependency, ImportDependencyKind, ImportMatch, ImportProbe,
    ImportSource, ImporterDescriptor, ImporterOutput, ImporterRegistrationError, ImporterRegistry,
};
use yuyib_game_2d::TileFlip2d;

use super::{
    ImportedTiledMap, ImportedTiledObject2d, ImportedTiledObjectLayer2d, ImportedTiledTileset2d,
    ImportedTiledVisualLayer2d, TiledAssembleError, TiledImportError, TiledImportLimits,
    TiledImportLimitsError, TiledPropertyValue, strip_utf8_bom,
};

/// Media type for LDtk project JSON.
pub const LDTK_PROJECT_MEDIA_TYPE: &str = "application/vnd.yuyib.ldtk-project+json";

const FORMAT_NAME: &str = "ldtk.project";
const FORMAT_VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "+grid.1");

/// Host-supplied external LDtk level document (`uri` = level `externalRelPath`).
#[derive(Clone, Copy, Debug)]
pub struct ExternalLdtkLevelBytes<'a> {
    /// Logical URI matching the project level `externalRelPath`.
    pub uri: &'a str,
    /// Complete `.ldtkl` / level JSON bytes.
    pub bytes: &'a [u8],
}

impl<'a> ExternalLdtkLevelBytes<'a> {
    /// Borrows one host-resolved level document.
    #[must_use]
    pub const fn new(uri: &'a str, bytes: &'a [u8]) -> Self {
        Self { uri, bytes }
    }
}

/// LDtk project `worldLayout` value.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum LdtkWorldLayoutKind2d {
    /// Free placement (`Free`).
    Free,
    /// GridVania / metroidvania grid (`GridVania`).
    GridVania,
    /// Horizontal linear strip (`LinearHorizontal`).
    LinearHorizontal,
    /// Vertical linear strip (`LinearVertical`).
    LinearVertical,
    /// Unknown / future LDtk value — still imported for diagnostics.
    Unknown,
}

impl LdtkWorldLayoutKind2d {
    fn parse(raw: Option<&str>) -> Self {
        match raw {
            None | Some("") | Some("Free") => Self::Free,
            Some("GridVania") => Self::GridVania,
            Some("LinearHorizontal") => Self::LinearHorizontal,
            Some("LinearVertical") => Self::LinearVertical,
            Some(_) => Self::Unknown,
        }
    }
}

/// One `__neighbours` entry on an LDtk level.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LdtkLevelNeighbour2d {
    /// Target level instance id (`levelIid`).
    pub level_iid: String,
    /// Cardinal / corner direction string from LDtk (`n`, `s`, `e`, `w`, …).
    pub dir: String,
}

/// World-space placement of one LDtk level (no tile payload).
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LdtkLevelPlacement2d {
    /// Level `identifier`.
    pub identifier: String,
    /// Level instance id (`iid`).
    pub iid: String,
    /// World origin in pixels (`worldX`, `worldY`).
    pub world_px: [i32; 2],
    /// Level size in pixels (`pxWid`, `pxHei`).
    pub size_px: [u32; 2],
    /// Neighbour links (`__neighbours`).
    pub neighbours: Vec<LdtkLevelNeighbour2d>,
}

/// Project-wide world layout readout (separate from map tile import).
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LdtkWorld2d {
    /// Project `worldLayout`.
    pub layout: LdtkWorldLayoutKind2d,
    /// Every level's placement metadata (order matches the project file).
    pub levels: Vec<LdtkLevelPlacement2d>,
}

/// Built-in importer for LDtk project JSON.
#[derive(Clone, Copy, Debug)]
pub struct LdtkProjectImporter {
    limits: TiledImportLimits,
}

impl LdtkProjectImporter {
    /// Creates an importer with explicit limits (shared Tiled trust budget).
    ///
    /// # Errors
    ///
    /// Returns [`TiledImportLimitsError`] when any limit is zero.
    pub fn new(limits: TiledImportLimits) -> Result<Self, TiledImportLimitsError> {
        Ok(Self {
            limits: limits.validate()?,
        })
    }

    /// Imports the first level, or the level matching `level_identifier`.
    ///
    /// Embedded `layerInstances` work with no extra documents. Levels that
    /// store data in a separate `.ldtkl` must use
    /// [`Self::import_project_with_external_levels`].
    ///
    /// # Errors
    ///
    /// Returns [`TiledImportError`] for unsupported / unresolved content.
    pub fn import_project(
        &self,
        source: ImportSource<'_>,
        level_identifier: Option<&str>,
    ) -> Result<ImporterOutput<ImportedTiledMap>, TiledImportError> {
        self.import_project_with_external_levels(source, level_identifier, &[])
    }

    /// Parses a project and resolves external `.ldtkl` documents supplied by the host.
    ///
    /// Each selected level with `layerInstances: null` must have an
    /// `externalRelPath` that matches exactly one entry in `external_levels`.
    ///
    /// # Errors
    ///
    /// Returns [`TiledImportError`] for missing external levels, limit
    /// violations, or malformed documents.
    pub fn import_project_with_external_levels(
        &self,
        source: ImportSource<'_>,
        level_identifier: Option<&str>,
        external_levels: &[ExternalLdtkLevelBytes<'_>],
    ) -> Result<ImporterOutput<ImportedTiledMap>, TiledImportError> {
        if source.bytes().len() > self.limits.max_manifest_bytes {
            return Err(TiledImportError::ManifestTooLarge {
                bytes: source.bytes().len(),
                limit: self.limits.max_manifest_bytes,
            });
        }
        let project: RawProject = serde_json::from_slice(strip_utf8_bom(source.bytes()))?;
        let level = match level_identifier {
            _ if project.levels.is_empty() => {
                return Err(TiledImportError::Unsupported("ldtk project has no levels"));
            }
            Some(id) => project
                .levels
                .iter()
                .find(|level| level.identifier == id)
                .ok_or(TiledImportError::Unsupported(
                    "ldtk level identifier not found",
                ))?,
            None => &project.levels[0],
        };
        convert_level(&project, &self.limits, level, external_levels, false)
    }

    /// Reads world layout / level placements without assembling tile maps.
    ///
    /// Only project-level placement fields are used, so external `.ldtkl` documents are optional.
    ///
    /// # Errors
    ///
    /// Returns [`TiledImportError`] for oversized or malformed project JSON.
    pub fn import_world_layout(
        &self,
        source: ImportSource<'_>,
    ) -> Result<LdtkWorld2d, TiledImportError> {
        if source.bytes().len() > self.limits.max_manifest_bytes {
            return Err(TiledImportError::ManifestTooLarge {
                bytes: source.bytes().len(),
                limit: self.limits.max_manifest_bytes,
            });
        }
        let project: RawProject = serde_json::from_slice(strip_utf8_bom(source.bytes()))?;
        Ok(convert_world_layout(&project))
    }
}

fn output(
    imported: ImportedTiledMap,
    mut dependencies: Vec<ImportDependency>,
) -> ImporterOutput<ImportedTiledMap> {
    let cpu_bytes = super::estimate_cpu_bytes(&imported);
    for tileset in imported.tilesets() {
        dependencies.push(ImportDependency {
            uri: tileset.image_uri().to_owned(),
            kind: ImportDependencyKind::Required,
        });
    }
    let mut output = ImporterOutput::new(imported);
    output.cpu_bytes = Some(cpu_bytes as u64);
    output.dependencies = dependencies;
    output
}

impl Default for LdtkProjectImporter {
    fn default() -> Self {
        Self::new(TiledImportLimits::default()).expect("default tiled import limits are valid")
    }
}

impl AssetImporter<ImportedTiledMap> for LdtkProjectImporter {
    type Error = TiledImportError;

    fn descriptor(&self) -> ImporterDescriptor {
        ImporterDescriptor::new(FORMAT_NAME, FORMAT_VERSION)
            .with_extension("ldtk")
            .with_media_type(LDTK_PROJECT_MEDIA_TYPE)
    }

    fn probe(&self, probe: ImportProbe<'_>) -> ImportMatch {
        if probe.media_type == Some(LDTK_PROJECT_MEDIA_TYPE) {
            return ImportMatch::Exact;
        }
        let looks = contains_ldtk_marker(probe.prefix);
        if probe.extension == Some("ldtk") && looks {
            ImportMatch::Preferred
        } else if looks {
            ImportMatch::Possible
        } else {
            ImportMatch::Unsupported
        }
    }

    fn import(
        &self,
        source: ImportSource<'_>,
    ) -> Result<ImporterOutput<ImportedTiledMap>, Self::Error> {
        self.import_project(source, None)
    }

    fn import_with_context(
        &self,
        source: ImportSource<'_>,
        _context: ImportContext<'_>,
    ) -> Result<ImporterOutput<ImportedTiledMap>, Self::Error> {
        self.import_project(source, None)
    }
}

/// Registers [`LdtkProjectImporter`] with default limits.
///
/// # Errors
///
/// Forwards registry registration failures.
pub fn register_ldtk_project_importer(
    registry: &mut ImporterRegistry<ImportedTiledMap>,
) -> Result<(), ImporterRegistrationError> {
    registry.register(LdtkProjectImporter::default())
}

fn contains_ldtk_marker(prefix: &[u8]) -> bool {
    let prefix = strip_utf8_bom(prefix);
    const NEEDLES: [&[u8]; 3] = [br#""ldtk""#, br#""jsonVersion""#, br#""layerInstances""#];
    NEEDLES
        .iter()
        .any(|needle| prefix.windows(needle.len()).any(|window| window == *needle))
}

#[derive(Debug, Deserialize)]
struct RawProject<L = Vec<RawLevel>> {
    #[serde(default, rename = "worldLayout")]
    world_layout: Option<String>,
    defs: RawDefs,
    levels: L,
    #[serde(default)]
    worlds: Option<Vec<serde::de::IgnoredAny>>,
}

#[derive(Debug, Deserialize)]
struct RawDefs {
    tilesets: Vec<RawTilesetDef>,
}

#[derive(Debug, Deserialize, Clone)]
struct RawTilesetDef {
    uid: i64,
    #[serde(rename = "relPath")]
    rel_path: Option<String>,
    #[serde(rename = "pxWid")]
    px_wid: u32,
    #[serde(rename = "pxHei")]
    px_hei: u32,
    #[serde(rename = "tileGridSize")]
    tile_grid_size: u32,
    #[serde(default)]
    spacing: u32,
    #[serde(default)]
    padding: u32,
}

impl RawTilesetDef {
    fn rel_path(&self) -> Option<&str> {
        self.rel_path.as_deref().filter(|path| !path.is_empty())
    }
}

#[derive(Debug, Deserialize)]
struct RawLevel {
    identifier: String,
    #[serde(default)]
    iid: String,
    #[serde(rename = "worldX")]
    world_x: Option<i32>,
    #[serde(rename = "worldY")]
    world_y: Option<i32>,
    #[serde(rename = "worldDepth")]
    world_depth: Option<i32>,
    #[serde(default, rename = "pxWid")]
    px_wid: u32,
    #[serde(default, rename = "pxHei")]
    px_hei: u32,
    #[serde(default, rename = "__neighbours")]
    neighbours: Vec<RawNeighbour>,
    #[serde(rename = "externalRelPath")]
    external_rel_path: Option<String>,
    #[serde(rename = "layerInstances")]
    layer_instances: Option<Vec<RawLayerInstance>>,
}

#[derive(Debug, Deserialize, Clone)]
struct RawNeighbour {
    #[serde(rename = "levelIid")]
    level_iid: String,
    dir: String,
}

#[derive(Debug, Deserialize, Clone)]
struct RawLayerInstance {
    #[serde(rename = "__type")]
    layer_type: String,
    #[serde(rename = "__identifier")]
    identifier: String,
    #[serde(rename = "__cWid")]
    c_wid: u32,
    #[serde(rename = "__cHei")]
    c_hei: u32,
    #[serde(rename = "__gridSize")]
    grid_size: u32,
    #[serde(rename = "__tilesetDefUid")]
    tileset_def_uid: Option<i64>,
    #[serde(rename = "__tilesetRelPath")]
    tileset_rel_path: Option<String>,
    #[serde(default, rename = "gridTiles")]
    grid_tiles: Vec<RawTileInstance>,
    #[serde(default, rename = "autoLayerTiles")]
    auto_layer_tiles: Vec<RawTileInstance>,
    #[serde(default, rename = "intGridCsv")]
    int_grid_csv: Vec<i32>,
    #[serde(default, rename = "entityInstances")]
    entity_instances: Vec<RawEntityInstance>,
    #[serde(default, rename = "visible")]
    visible: Option<bool>,
    #[serde(default, rename = "__pxTotalOffsetX")]
    px_total_offset_x: f64,
    #[serde(default, rename = "__pxTotalOffsetY")]
    px_total_offset_y: f64,
}

#[derive(Debug, Deserialize, Clone)]
struct RawTileInstance {
    px: [i32; 2],
    src: [i32; 2],
    #[serde(default)]
    f: u32,
}

#[derive(Debug, Deserialize, Clone)]
struct RawEntityInstance {
    #[serde(rename = "__identifier")]
    identifier: String,
    #[serde(default)]
    iid: String,
    #[serde(rename = "px")]
    px: [i32; 2],
    width: i32,
    height: i32,
    #[serde(default, rename = "fieldInstances")]
    field_instances: Vec<RawFieldInstance>,
}

#[derive(Debug, Deserialize, Clone)]
struct RawFieldInstance {
    #[serde(rename = "__identifier")]
    identifier: String,
    #[serde(rename = "__value")]
    value: serde_json::Value,
}

struct ResolvedTileset {
    uid: i64,
    def: RawTilesetDef,
    stride: u32,
    columns: u32,
    rows: u32,
    image_uri: String,
    region_base: u32,
}

fn convert_world_layout(project: &RawProject) -> LdtkWorld2d {
    LdtkWorld2d {
        layout: LdtkWorldLayoutKind2d::parse(project.world_layout.as_deref()),
        levels: project
            .levels
            .iter()
            .map(|level| LdtkLevelPlacement2d {
                identifier: level.identifier.clone(),
                iid: level.iid.clone(),
                world_px: [
                    level.world_x.unwrap_or_default(),
                    level.world_y.unwrap_or_default(),
                ],
                size_px: [level.px_wid, level.px_hei],
                neighbours: level
                    .neighbours
                    .iter()
                    .map(|n| LdtkLevelNeighbour2d {
                        level_iid: n.level_iid.clone(),
                        dir: n.dir.clone(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

// Keep the one-level importer compatible with projects larger than a world pack.
pub(super) const WORLD_LEVELS: usize = 64;
pub(super) const WORLD_LEVEL_CELLS: usize = 1_048_576;
pub(super) struct WorldProject(RawProject);

impl WorldProject {
    pub fn parse(bytes: &[u8]) -> Result<Self, TiledImportError> {
        #[derive(Deserialize)]
        #[serde(transparent)]
        struct Levels(#[serde(deserialize_with = "bounded_levels")] Vec<RawLevel>);

        fn bounded_levels<'de, D: serde::Deserializer<'de>>(
            d: D,
        ) -> Result<Vec<RawLevel>, D::Error> {
            super::encoding::bounded_list(d, WORLD_LEVELS, "too many LDtk world levels")
                .map(Option::unwrap_or_default)
        }

        let raw: RawProject<Levels> = serde_json::from_slice(strip_utf8_bom(bytes))?;
        if raw.worlds.as_ref().is_some_and(|worlds| !worlds.is_empty()) {
            return Err(TiledImportError::Unsupported(
                "expected a single LDtk world",
            ));
        }
        let mut tilesets = BTreeSet::new();
        if raw
            .defs
            .tilesets
            .iter()
            .any(|atlas| !tilesets.insert(atlas.uid))
        {
            return Err(TiledImportError::Unsupported("duplicate LDtk tileset uid"));
        }
        let layout = LdtkWorldLayoutKind2d::parse(raw.world_layout.as_deref());
        if matches!(
            layout,
            LdtkWorldLayoutKind2d::Free | LdtkWorldLayoutKind2d::GridVania
        ) && raw
            .levels
            .0
            .iter()
            .any(|l| l.world_x.is_none() || l.world_y.is_none())
        {
            return Err(TiledImportError::Unsupported(
                "LDtk level missing world coordinates",
            ));
        }
        Ok(Self(RawProject {
            defs: raw.defs,
            levels: raw.levels.0,
            world_layout: raw.world_layout,
            worlds: raw.worlds,
        }))
    }

    pub fn layout(&self) -> (LdtkWorld2d, Vec<i32>) {
        (
            convert_world_layout(&self.0),
            self.0
                .levels
                .iter()
                .map(|l| l.world_depth.unwrap_or_default())
                .collect(),
        )
    }

    pub fn import_level(
        &self,
        index: usize,
        limits: &TiledImportLimits,
        external: &[ExternalLdtkLevelBytes<'_>],
    ) -> Result<ImporterOutput<ImportedTiledMap>, TiledImportError> {
        // Use the exact record. Display names can repeat.
        let level = self
            .0
            .levels
            .get(index)
            .ok_or(TiledImportError::Unsupported(
                "LDtk level index out of bounds",
            ))?;
        convert_level(&self.0, limits, level, external, true)
    }
}

fn convert_level(
    project: &RawProject,
    limits: &TiledImportLimits,
    level: &RawLevel,
    external_levels: &[ExternalLdtkLevelBytes<'_>],
    world: bool,
) -> Result<ImporterOutput<ImportedTiledMap>, TiledImportError> {
    let (layers, external_dep) = resolve_level_layers(level, limits, external_levels, world)?;
    if layers.is_empty() {
        return Err(TiledImportError::Unsupported("ldtk level has no layers"));
    }

    let grid = [layers[0].c_wid, layers[0].c_hei];
    if grid.contains(&0) || grid[0] > limits.max_width || grid[1] > limits.max_height {
        return Err(TiledImportError::GridOutOfLimits {
            grid,
            limit: [limits.max_width, limits.max_height],
        });
    }
    let tile_size = layers[0].grid_size;
    if tile_size == 0 {
        return Err(TiledImportError::Unsupported(
            "ldtk grid size must be positive",
        ));
    }
    for layer in layers.iter() {
        if layer.c_wid != grid[0] || layer.c_hei != grid[1] {
            return Err(TiledImportError::Unsupported(
                "ldtk layers must share the same grid size in this slice",
            ));
        }
        if layer.grid_size != tile_size {
            return Err(TiledImportError::Unsupported(
                "ldtk layers must share tileGridSize in this slice",
            ));
        }
    }

    let cell_count = u64::from(grid[0]) * u64::from(grid[1]);

    // A sparse LDtk layer can declare a huge grid with just one tile.
    let visual_count = layers
        .iter()
        .filter(|layer| {
            layer.visible != Some(false)
                && (matches!(layer.layer_type.as_str(), "Tiles" | "AutoLayer")
                    || (world
                        && layer.layer_type == "IntGrid"
                        && !layer.auto_layer_tiles.is_empty()))
        })
        .count();
    let max_cells = if world {
        WORLD_LEVEL_CELLS
    } else {
        super::layers::MAX_CELLS
    };
    if cell_count > (max_cells / visual_count.max(1)) as u64 {
        return Err(TiledImportError::Unsupported(
            "ldtk map exceeds cell budget",
        ));
    }
    let cell_count = cell_count as usize;
    let mut visual_layers = Vec::new();
    let mut solid = vec![false; cell_count];
    let mut object_layers = Vec::new();
    let mut used_tilesets: Vec<ResolvedTileset> = Vec::new();
    let mut region_base = 0_u32;

    // LDtk lists layers top→bottom; Tiled visual order is bottom→top.
    for layer in layers.iter().rev() {
        if layer.visible == Some(false) {
            continue;
        }
        super::validate_layer_name(&layer.identifier, limits)?;
        let offset = [layer.px_total_offset_x, layer.px_total_offset_y];
        if world && !offset.into_iter().all(exact_pixel) {
            return Err(TiledImportError::Unsupported(
                "LDtk layer offset must be an exactly representable integer pixel",
            ));
        }
        let offset_px = offset.map(|v| v as f32);
        if layer.layer_type == "IntGrid" {
            if world && offset_px != [0.; 2] {
                return Err(TiledImportError::Unsupported(
                    "LDtk collision grid must align with the level origin",
                ));
            }
            if layer.int_grid_csv.len() != cell_count {
                return Err(TiledImportError::LayerDataCount {
                    expected: cell_count,
                    actual: layer.int_grid_csv.len(),
                });
            }
            for (dst, value) in solid.iter_mut().zip(&layer.int_grid_csv) {
                *dst |= *value != 0;
            }
            // IntGrid может содержать и маску, и автотайлы.
            if !world || layer.auto_layer_tiles.is_empty() {
                continue;
            }
        }
        match layer.layer_type.as_str() {
            "Tiles" | "AutoLayer" | "IntGrid" => {
                if visual_layers.len() >= limits.max_visual_tile_layers {
                    return Err(TiledImportError::VisualLayerLimit {
                        limit: limits.max_visual_tile_layers,
                        actual: visual_layers.len() + 1,
                    });
                }
                let uid = layer.tileset_def_uid.ok_or(TiledImportError::Unsupported(
                    "ldtk tile layer requires tilesetDefUid",
                ))?;
                let resolved_index = ensure_tileset(
                    &mut used_tilesets,
                    &mut region_base,
                    project,
                    layer,
                    uid,
                    tile_size,
                    limits,
                )?;
                let resolved = &used_tilesets[resolved_index];
                if world
                    && [layer.tileset_rel_path.as_deref(), resolved.def.rel_path()]
                        .into_iter()
                        .flatten()
                        .any(|path| path != resolved.image_uri)
                {
                    return Err(TiledImportError::Unsupported(
                        "inconsistent image URI for LDtk tileset uid",
                    ));
                }
                let tiles = if layer.layer_type == "Tiles" {
                    &layer.grid_tiles
                } else {
                    &layer.auto_layer_tiles
                };
                let (cells, flips) = decode_tile_layer(tiles, grid, tile_size, resolved, world)?;
                if !offset_px.iter().all(|value| value.is_finite()) {
                    return Err(TiledImportError::Unsupported(
                        "ldtk layer offset must be finite",
                    ));
                }
                visual_layers.push(
                    ImportedTiledVisualLayer2d::new(layer.identifier.clone(), cells, flips)
                        .map_err(assemble_err)?
                        .with_offset_px(offset_px),
                );
            }
            "Entities" => {
                if object_layers.len() >= limits.max_object_layers {
                    return Err(TiledImportError::ObjectLayerLimit {
                        limit: limits.max_object_layers,
                    });
                }
                if layer.entity_instances.len() > limits.max_objects_per_layer {
                    return Err(TiledImportError::ObjectLimit {
                        limit: limits.max_objects_per_layer,
                        actual: layer.entity_instances.len(),
                    });
                }
                let mut objects = Vec::with_capacity(layer.entity_instances.len());
                for entity in &layer.entity_instances {
                    objects.push(convert_entity(entity, limits, world.then_some(offset))?);
                }
                let mut objects =
                    ImportedTiledObjectLayer2d::new(layer.identifier.clone(), objects);
                if world {
                    objects.visual_layers_before = visual_layers.len();
                }
                object_layers.push(objects);
            }
            _ => {
                return Err(TiledImportError::Unsupported(
                    "unsupported ldtk layer type in this slice",
                ));
            }
        }
    }

    if visual_layers.is_empty() {
        return Err(TiledImportError::Unsupported(
            "ldtk level has no visible Tiles/AutoLayer",
        ));
    }
    if used_tilesets.is_empty() {
        return Err(TiledImportError::Unsupported(
            "ldtk level has no tileset reference",
        ));
    }
    if world && region_base as usize > crate::cook::MAX_REGIONS {
        return Err(TiledImportError::Unsupported(
            "LDtk world level exceeds the region budget",
        ));
    }

    let region_size =
        TextureSize::new(tile_size, tile_size).map_err(TiledImportError::TextureSize)?;
    let mut imported_tilesets = Vec::with_capacity(used_tilesets.len());
    for resolved in &used_tilesets {
        let region_origins = resolved.region_origins();
        imported_tilesets.push(ImportedTiledTileset2d::new(
            resolved.image_uri.clone(),
            [resolved.def.px_wid, resolved.def.px_hei],
            region_origins,
            region_size,
            resolved.region_base,
        ));
    }

    let map = ImportedTiledMap::assemble(
        grid,
        [tile_size, tile_size],
        imported_tilesets,
        visual_layers,
        solid,
        object_layers,
    )
    .map_err(assemble_err)?;

    let mut dependencies = Vec::new();
    if let Some(uri) = external_dep {
        dependencies.push(ImportDependency {
            uri,
            kind: ImportDependencyKind::Required,
        });
    }
    Ok(output(map, dependencies))
}

fn resolve_level_layers<'a>(
    level: &'a RawLevel,
    limits: &TiledImportLimits,
    external_levels: &[ExternalLdtkLevelBytes<'_>],
    world: bool,
) -> Result<(Cow<'a, [RawLayerInstance]>, Option<String>), TiledImportError> {
    if world && level.layer_instances.is_some() && level.external_rel_path.is_some() {
        return Err(TiledImportError::Unsupported(
            "LDtk level has both embedded and external layers",
        ));
    }
    if let Some(layers) = &level.layer_instances {
        return Ok((Cow::Borrowed(layers), None));
    }
    let path = level
        .external_rel_path
        .as_deref()
        .filter(|uri| !uri.is_empty())
        .ok_or(TiledImportError::Unsupported(
            "ldtk level has null layerInstances without externalRelPath",
        ))?;
    if path.len() > limits.max_image_uri_bytes {
        return Err(TiledImportError::ExternalLdtkLevelUri);
    }
    let bytes = external_levels
        .iter()
        .find(|doc| doc.uri == path)
        .map(|doc| doc.bytes)
        .ok_or_else(|| TiledImportError::ExternalLdtkLevelUnresolved {
            uri: path.to_owned(),
        })?;
    if bytes.len() > limits.max_manifest_bytes {
        return Err(TiledImportError::ManifestTooLarge {
            bytes: bytes.len(),
            limit: limits.max_manifest_bytes,
        });
    }
    let external: RawLevel = serde_json::from_slice(strip_utf8_bom(bytes))?;
    if world
        && (external.iid != level.iid
            || external.identifier != level.identifier
            || external.px_wid != level.px_wid
            || external.px_hei != level.px_hei
            || external
                .world_depth
                .is_some_and(|depth| depth != level.world_depth.unwrap_or_default())
            || external.world_x.is_some_and(|x| Some(x) != level.world_x)
            || external.world_y.is_some_and(|y| Some(y) != level.world_y))
    {
        return Err(TiledImportError::Unsupported(
            "external LDtk level identity or placement mismatch",
        ));
    }
    let layers = external
        .layer_instances
        .ok_or(TiledImportError::Unsupported(
            "ldtk external level file has null layerInstances",
        ))?;
    Ok((Cow::Owned(layers), Some(path.to_owned())))
}

fn ensure_tileset(
    used: &mut Vec<ResolvedTileset>,
    region_base: &mut u32,
    project: &RawProject,
    layer: &RawLayerInstance,
    uid: i64,
    tile_size: u32,
    limits: &TiledImportLimits,
) -> Result<usize, TiledImportError> {
    if let Some(index) = used.iter().position(|tileset| tileset.uid == uid) {
        return Ok(index);
    }
    if used.len() >= limits.max_tilesets {
        return Err(TiledImportError::TilesetLimit {
            limit: limits.max_tilesets,
            actual: used.len() + 1,
        });
    }
    let def = project
        .defs
        .tilesets
        .iter()
        .find(|tileset| tileset.uid == uid)
        .cloned()
        .ok_or(TiledImportError::Unsupported(
            "ldtk tileset def uid not found",
        ))?;
    if def.tile_grid_size != tile_size {
        return Err(TiledImportError::Unsupported(
            "ldtk tileset tileGridSize must match layer grid",
        ));
    }
    let image_uri = layer
        .tileset_rel_path
        .clone()
        .or_else(|| def.rel_path().map(str::to_owned))
        .ok_or(TiledImportError::ImageUri)?;
    if image_uri.is_empty() || image_uri.len() > limits.max_image_uri_bytes {
        return Err(TiledImportError::ImageUri);
    }
    let base = *region_base;
    let stride = tile_size
        .checked_add(def.spacing)
        .ok_or(TiledImportError::Unsupported(
            "ldtk tileset stride overflow",
        ))?;
    let usable_w = def.px_wid.saturating_sub(def.padding);
    let usable_h = def.px_hei.saturating_sub(def.padding);
    if usable_w < tile_size || usable_h < tile_size {
        return Err(TiledImportError::Unsupported(
            "ldtk tileset has no tile regions",
        ));
    }
    let columns = (usable_w - tile_size) / stride + 1;
    let rows = (usable_h - tile_size) / stride + 1;
    let tile_count = columns
        .checked_mul(rows)
        .ok_or(TiledImportError::Unsupported(
            "ldtk tileset tile count overflow",
        ))?;
    if tile_count > limits.max_tileset_tiles {
        return Err(TiledImportError::TilesetTooLarge {
            tiles: tile_count,
            limit: limits.max_tileset_tiles,
        });
    }
    *region_base = region_base
        .checked_add(tile_count)
        .ok_or(TiledImportError::Unsupported("ldtk region base overflow"))?;
    used.push(ResolvedTileset {
        uid,
        def,
        stride,
        columns,
        rows,
        image_uri,
        region_base: base,
    });
    Ok(used.len() - 1)
}

impl ResolvedTileset {
    fn region_origins(&self) -> Vec<PixelPoint> {
        // Count and extent were checked once, before decoding any tile.
        let mut origins = Vec::with_capacity((self.columns * self.rows) as usize);
        for row in 0..self.rows {
            for column in 0..self.columns {
                origins.push(PixelPoint {
                    x: self.def.padding + column * self.stride,
                    y: self.def.padding + row * self.stride,
                });
            }
        }
        origins
    }

    fn region_index(&self, src: [u32; 2]) -> Result<u32, TiledImportError> {
        if src[0] < self.def.padding || src[1] < self.def.padding {
            return Err(TiledImportError::Unsupported(
                "ldtk tile src inside padding",
            ));
        }
        let [x, y] = src.map(|value| value - self.def.padding);
        if !x.is_multiple_of(self.stride) || !y.is_multiple_of(self.stride) {
            return Err(TiledImportError::Unsupported(
                "ldtk tile src does not align to tileset grid",
            ));
        }
        let col = x / self.stride;
        let row = y / self.stride;
        if col >= self.columns || row >= self.rows {
            return Err(TiledImportError::Unsupported(
                "ldtk tile src outside tileset",
            ));
        }
        Ok(self.region_base + row * self.columns + col)
    }
}

fn decode_tile_layer(
    tiles: &[RawTileInstance],
    grid: [u32; 2],
    tile_size: u32,
    atlas: &ResolvedTileset,
    world: bool,
) -> Result<(Vec<Option<u32>>, Vec<TileFlip2d>), TiledImportError> {
    let expected = usize::try_from(u64::from(grid[0]) * u64::from(grid[1]))
        .map_err(|_| TiledImportError::Unsupported("ldtk map area too large"))?;
    let mut cells = vec![None; expected];
    let mut flips = vec![TileFlip2d::NONE; expected];
    for tile in tiles {
        if tile.px[0] < 0 || tile.px[1] < 0 || tile.src[0] < 0 || tile.src[1] < 0 {
            return Err(TiledImportError::Unsupported(
                "ldtk tile coordinates must be non-negative",
            ));
        }
        let px = [tile.px[0] as u32, tile.px[1] as u32];
        let src = [tile.src[0] as u32, tile.src[1] as u32];
        if !px[0].is_multiple_of(tile_size) || !px[1].is_multiple_of(tile_size) {
            return Err(TiledImportError::Unsupported(
                "ldtk tile px must align to grid",
            ));
        }
        let column = px[0] / tile_size;
        let row = px[1] / tile_size;
        if column >= grid[0] || row >= grid[1] {
            return Err(TiledImportError::Unsupported(
                "ldtk tile px outside level grid",
            ));
        }
        let index = usize::try_from(u64::from(row) * u64::from(grid[0]) + u64::from(column))
            .map_err(|_| TiledImportError::Unsupported("ldtk map area too large"))?;
        if world && tile.f > 3 {
            return Err(TiledImportError::Unsupported("invalid LDtk tile flip"));
        }
        if world && cells[index].is_some() {
            return Err(TiledImportError::Unsupported(
                "stacked LDtk tiles in one cell",
            ));
        }
        cells[index] = Some(atlas.region_index(src)?);
        flips[index] = TileFlip2d {
            horizontal: tile.f & 1 != 0,
            vertical: tile.f & 2 != 0,
            diagonal: false,
        };
    }
    Ok((cells, flips))
}

fn exact_pixel(value: f64) -> bool {
    f64::from(value as i32) == value && f64::from(value as f32) == value
}

fn convert_entity(
    entity: &RawEntityInstance,
    limits: &TiledImportLimits,
    offset: Option<[f64; 2]>,
) -> Result<ImportedTiledObject2d, TiledImportError> {
    let name = if entity.iid.is_empty() {
        entity.identifier.clone()
    } else {
        entity.iid.clone()
    };
    if name.len() > limits.max_object_name_bytes
        || entity.identifier.len() > limits.max_object_name_bytes
    {
        return Err(TiledImportError::ObjectName);
    }
    if entity.width < 0 || entity.height < 0 {
        return Err(TiledImportError::Unsupported(
            "ldtk entity size must be non-negative",
        ));
    }
    let size_px = [entity.width as f32, entity.height as f32];
    let mut position = entity.px.map(f64::from);
    if let Some(offset) = offset {
        for axis in 0..2 {
            position[axis] += offset[axis];
            if !exact_pixel(position[axis]) {
                return Err(TiledImportError::Unsupported(
                    "LDtk entity offset overflows pixel coordinates",
                ));
            }
        }
    }
    let position_px = position.map(|v| v as f32);
    if entity.field_instances.len() > limits.max_properties_per_object {
        return Err(TiledImportError::ObjectPropertyLimit {
            limit: limits.max_properties_per_object,
            actual: entity.field_instances.len(),
        });
    }
    let mut properties = Vec::with_capacity(entity.field_instances.len());
    for field in &entity.field_instances {
        if field.identifier.is_empty() || field.identifier.len() > limits.max_object_name_bytes {
            return Err(TiledImportError::ObjectName);
        }
        let value = match &field.value {
            serde_json::Value::Bool(value) => TiledPropertyValue::Bool(*value),
            serde_json::Value::String(value) => {
                if value.len() > limits.max_property_string_bytes {
                    return Err(TiledImportError::ObjectPropertyString);
                }
                TiledPropertyValue::String(value.clone())
            }
            serde_json::Value::Number(value) => {
                let number = value.as_f64().ok_or(TiledImportError::Unsupported(
                    "ldtk field number must be finite f64",
                ))?;
                if !number.is_finite() {
                    return Err(TiledImportError::Unsupported(
                        "ldtk field number must be finite",
                    ));
                }
                TiledPropertyValue::Number(number)
            }
            serde_json::Value::Null => continue,
            _ => {
                return Err(TiledImportError::Unsupported(
                    "ldtk entity fields support bool/string/number only in this slice",
                ));
            }
        };
        properties.push((field.identifier.clone(), value));
    }
    Ok(ImportedTiledObject2d::new(
        name,
        entity.identifier.clone(),
        position_px,
        size_px,
        properties,
    ))
}

fn assemble_err(error: TiledAssembleError) -> TiledImportError {
    TiledImportError::Unsupported(match error {
        TiledAssembleError::ZeroGrid => "ldtk assembled zero grid",
        TiledAssembleError::ZeroTileSize => "ldtk assembled zero tile size",
        TiledAssembleError::GridTooLarge => "ldtk assembled grid too large",
        TiledAssembleError::NoTilesets => "ldtk assembled no tilesets",
        TiledAssembleError::NoVisualLayers => "ldtk assembled no visual layers",
        TiledAssembleError::SolidLen { .. } => "ldtk assembled solid length mismatch",
        TiledAssembleError::LayerCells { .. } => "ldtk assembled layer cell mismatch",
        TiledAssembleError::LayerLen { .. } => "ldtk assembled layer flips mismatch",
    })
}
