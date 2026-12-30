use std::sync::Arc;
use yuyib_2d::{TextureHandle, TextureRegion};
use yuyib_game_2d::{TileAnimFrame2d, TileFlip2d, TileMap2d, TileRegionAnimation2d};

use super::{
    super::{MAX_LOADED_CELLS, Result, bind, pack::level_cells},
    Catalog, ChunkEdits, Floor, LoadedLdtkLevels2d, WorldError, limit,
};
use crate::{ImportedTiledMap, ImportedTiledTileset2d, cook::decode};

pub(super) struct Binding<'a> {
    pub catalog: &'a Catalog,
    pub handles: &'a [TextureHandle],
    pub units: [f32; 2],
    pub selected_cells: usize,
    pub selected_items: usize,
}

impl Binding<'_> {
    pub fn load(
        &self,
        index: usize,
        bytes: &[u8],
        available: usize,
        edits: Option<&Arc<ChunkEdits>>,
    ) -> Result<Floor> {
        let level = &self.catalog.directory.layout.levels[index];
        let record = &self.catalog.levels[index];
        let failure = |e| WorldError::Level(level.iid.clone(), e);
        let (header, mut input) = decode::header(bytes, Some(&record.stamp)).map_err(failure)?;
        let cells = level_cells(level, &header)?;
        limit(
            "loaded visual cells",
            self.selected_cells + cells,
            MAX_LOADED_CELLS,
        )?;

        // The worker has already reserved the encoded record. Check all image
        // links before expanding cells, even for an otherwise valid YMAP.
        input.limit_allocations(available - bytes.len());
        let mut table = decode::tilesets(input).map_err(failure)?;
        table
            .charge_per_set::<(&str, TextureHandle)>()
            .map_err(failure)?;
        let bindings = self.textures(index, &table.sets, header.tile_pixel_size)?;
        let (mut map, decoded) = decode::finish_measured(&header, table).map_err(failure)?;
        if let Some(rows) = edits
            && !rows.overlay_level(&mut map)
        {
            return Err(failure(crate::cook::MapCookError::Invalid(
                "LDtk edit grid mismatch",
            )));
        }
        let binding_items = bind::binding_items(&map);
        bind::check_binding_items(self.selected_items + binding_items)?;
        let charge = bytes.len()
            + decoded
            + binding_bytes(&map, header.area)
            + 2 * level.iid.len()
            + level.identifier.len();
        limit("bound level bytes", charge, available).map_err(failure)?;

        let mut loaded = LoadedLdtkLevels2d::empty(cells);
        loaded.insert(level, record.origin, map, &bindings, self.units)?;
        loaded.activate_at_px(&level.iid, [0.; 2])?;
        Ok(Floor {
            index,
            revision: edits.map(Arc::downgrade),
            loaded,
            binding_items,
            bytes: charge,
        })
    }

    fn textures(
        &self,
        index: usize,
        sets: &[ImportedTiledTileset2d],
        tile: [u32; 2],
    ) -> Result<Vec<(&str, TextureHandle)>> {
        let links = &self.catalog.levels[index].bindings;
        let mut bindings = Vec::with_capacity(sets.len());
        for set in sets {
            let uri = set.image_uri();
            let error = |why| WorldError::Texture(uri.to_owned(), why);
            let (name, slot) = links
                .iter()
                .find(|(name, _)| name == uri)
                .ok_or_else(|| error("tileset missing from level PNG dependencies"))?;
            if self.catalog.images[*slot].image_pixel_size != set.image_pixel_size() {
                return Err(error("PNG dimensions differ from tileset"));
            }
            let region = set.region_size();
            if [region.width(), region.height()] != tile {
                return Err(error("LDtk region size does not match level grid"));
            }
            bindings.push((name.as_str(), self.handles[*slot]));
        }
        if links
            .iter()
            .any(|(uri, _)| !sets.iter().any(|s| s.image_uri() == uri))
        {
            return Err(WorldError::Invalid("unused PNG dependency on LDtk level"));
        }
        Ok(bindings)
    }
}

// Cell, object and string arrays move out of the decoded map. Binding clones
// the regions per layer and initially creates a default flip array for one grid.
fn binding_bytes(map: &ImportedTiledMap, area: usize) -> usize {
    let layers = map.visual_layers().len();
    let animations = map
        .tile_animations()
        .iter()
        .map(|animation| {
            size_of::<TileRegionAnimation2d>()
                + animation.frames.len() * size_of::<TileAnimFrame2d>()
        })
        .sum::<usize>();
    area * size_of::<TileFlip2d>()
        + (layers + 1) * map.region_count() * size_of::<TextureRegion>()
        + layers
            * (size_of::<TileMap2d>() + size_of::<[f32; 2]>() + size_of::<String>() + animations)
        + map.image_uri().len()
}
