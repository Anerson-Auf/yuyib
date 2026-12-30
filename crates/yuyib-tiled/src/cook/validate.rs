use std::collections::{BTreeMap, HashSet};

use crate::{
    ImportedTiledMap, ImportedTiledObject2d, MAX_POLYGON_POINTS, MAX_POLYLINE_POINTS,
    MAX_TILED_LAYER_OBJECTS, TiledObjectShape2d as Shape, TiledPropertyValue, layers::MAX_CELLS,
    tileset::MAX_TILE_ANIM_FRAMES,
};

use super::{
    MAX_ANIMATIONS, MAX_BIND_ITEMS, MAX_LAYERS, MAX_OBJECT_PROPERTIES, MAX_OBJECTS, MAX_PROPERTIES,
    MAX_REGIONS, MAX_STRING, MAX_TEXT, MAX_TILESETS, MAX_URI, MapCookError::Invalid, Result, limit,
};

// Charge variable-sized data before allocation on read, and before encoding on write.
#[derive(Default)]
pub(super) struct Budget {
    text: usize,
    objects: usize,
    properties: usize,
    regions: usize,
}

impl Budget {
    pub fn string(&mut self, len: usize) -> Result<()> {
        limit("string bytes", len, MAX_STRING)?;
        self.text += len;
        limit("total string bytes", self.text, MAX_TEXT)
    }

    pub fn objects(&mut self, count: usize) -> Result<()> {
        limit("objects per layer", count, MAX_TILED_LAYER_OBJECTS)?;
        self.objects += count;
        limit("objects", self.objects, MAX_OBJECTS)
    }

    pub fn properties(&mut self, count: usize) -> Result<()> {
        limit("properties per object", count, MAX_OBJECT_PROPERTIES)?;
        self.properties += count;
        limit("properties", self.properties, MAX_PROPERTIES)
    }

    pub fn regions(&mut self, count: usize) -> Result<()> {
        limit("atlas regions", count, MAX_REGIONS)?;
        self.regions += count;
        limit("total regions", self.regions, MAX_REGIONS)
    }
}

pub(super) fn grid_area(origin: [i32; 2], grid: [u32; 2], layers: usize) -> Result<usize> {
    limit("visual layers", layers, MAX_LAYERS)?;
    if layers == 0 || grid.contains(&0) {
        return Err(Invalid("empty grid or no visual layers"));
    }
    if (0..2).any(|axis| origin[axis].checked_add_unsigned(grid[axis] - 1).is_none()) {
        return Err(Invalid("grid extends past signed tile coordinates"));
    }
    let area = (grid[0] as usize).saturating_mul(grid[1] as usize);
    limit("visual cells", area.saturating_mul(layers), MAX_CELLS)?;
    Ok(area)
}

fn finite(pair: [f32; 2]) -> bool {
    pair.into_iter().all(f32::is_finite)
}

pub(super) fn map(map: &ImportedTiledMap) -> Result<()> {
    let area = grid_area(map.tile_origin, map.grid, map.visual_layers.len())?;
    if map.tile_pixel_size.contains(&0) || map.solid.len() != area {
        return Err(Invalid("tile size or collision grid"));
    }
    limit("tilesets", map.tilesets.len(), MAX_TILESETS)?;
    if map.tilesets.is_empty() {
        return Err(Invalid("no tilesets"));
    }
    let mut budget = Budget::default();
    let mut image_sizes = BTreeMap::new();
    for atlas in &map.tilesets {
        limit("image URI bytes", atlas.image_uri.len(), MAX_URI)?;
        budget.string(atlas.image_uri.len())?;
        if atlas.image_uri.is_empty()
            || atlas.region_origins.is_empty()
            || atlas.region_base as usize != budget.regions
        {
            return Err(Invalid("empty atlas or non-contiguous region base"));
        }
        // Binding resolves by URI. All uses of one texture must agree on its size.
        if image_sizes
            .insert(&atlas.image_uri, atlas.image_pixel_size)
            .is_some_and(|size| size != atlas.image_pixel_size)
        {
            return Err(Invalid("conflicting image dimensions for one URI"));
        }
        budget.regions(atlas.region_origins.len())?;
        let [w, h] = atlas.image_pixel_size;
        for origin in &atlas.region_origins {
            if origin
                .x
                .checked_add(atlas.region_size.width())
                .is_none_or(|x| x > w)
                || origin
                    .y
                    .checked_add(atlas.region_size.height())
                    .is_none_or(|y| y > h)
            {
                return Err(Invalid("region outside atlas"));
            }
        }
    }

    for layer in &map.visual_layers {
        budget.string(layer.name.len())?;
        if !finite(layer.offset_px) || !finite(layer.parallax) {
            return Err(Invalid("non-finite visual layer transform"));
        }
        if layer.cells.len() != area || layer.flips.len() != area {
            return Err(Invalid("visual grid length"));
        }
        for (cell, flip) in layer.cells.iter().zip(&layer.flips) {
            if cell.map_or(flip.is_any(), |index| index as usize >= budget.regions) {
                return Err(Invalid("invalid cell region or flip on empty cell"));
            }
        }
    }

    limit("animations", map.tile_animations.len(), MAX_ANIMATIONS)?;
    let mut bases = HashSet::new();
    let mut bind_items = budget.regions + map.tile_animations.len();
    for animation in &map.tile_animations {
        limit(
            "animation frames",
            animation.frames.len(),
            MAX_TILE_ANIM_FRAMES,
        )?;
        if animation.base_region as usize >= budget.regions
            || !bases.insert(animation.base_region)
            || animation.frames.is_empty()
            || animation
                .frames
                .iter()
                .any(|&(index, ms)| index as usize >= budget.regions || ms == 0)
        {
            return Err(Invalid("invalid animation base, region or duration"));
        }
        bind_items += animation.frames.len();
    }
    // Binding copies each atlas and each animation into every visual layer.
    limit(
        "bound regions, animations and frames",
        bind_items * map.visual_layers.len(),
        MAX_BIND_ITEMS,
    )?;

    limit("object layers", map.object_layers.len(), MAX_LAYERS)?;
    let mut previous = 0;
    for layer in &map.object_layers {
        budget.string(layer.name().len())?;
        budget.objects(layer.objects().len())?;
        if !(previous..=map.visual_layers.len()).contains(&layer.visual_layers_before())
            || !finite(layer.parallax())
        {
            return Err(Invalid("object layer order or parallax"));
        }
        previous = layer.visual_layers_before();
        for object in layer.objects() {
            if !layer.visible() && object.visible() {
                return Err(Invalid("visible object in hidden layer"));
            }
            validate_object(object, &mut budget)?;
        }
    }
    Ok(())
}

fn validate_object(object: &ImportedTiledObject2d, budget: &mut Budget) -> Result<()> {
    budget.string(object.name().len())?;
    budget.string(object.class().len())?;
    budget.properties(object.properties().len())?;
    for (name, value) in object.properties() {
        budget.string(name.len())?;
        if name.is_empty() {
            return Err(Invalid("empty property name"));
        }
        match value {
            TiledPropertyValue::String(text) => budget.string(text.len())?,
            TiledPropertyValue::Number(n) if !n.is_finite() => {
                return Err(Invalid("non-finite property"));
            }
            _ => {}
        }
    }

    let size = object.size_px();
    if !finite(object.position_px()) || !finite(size) || size.iter().any(|&v| v < 0.0) {
        return Err(Invalid("object position or size"));
    }
    match object.shape() {
        Shape::Point if size != [0.0; 2] => return Err(Invalid("nonzero point size")),
        Shape::Ellipse if size.contains(&0.0) => return Err(Invalid("empty ellipse")),
        Shape::Polygon { points_px } | Shape::Polyline { points_px } => {
            let (min, max) = if matches!(object.shape(), Shape::Polygon { .. }) {
                (3, MAX_POLYGON_POINTS)
            } else {
                (2, MAX_POLYLINE_POINTS)
            };
            limit("path points", points_px.len(), max)?;
            if points_px.len() < min
                || !points_px.iter().copied().all(finite)
                || object.bounds_px().1 != size
            {
                return Err(Invalid("path vertices or bounds"));
            }
        }
        Shape::Tile {
            gid,
            region_index,
            draw_offset_px,
            draw_size_px,
            ..
        } if !(1..=crate::GID_MASK).contains(gid)
            || *region_index as usize >= budget.regions
            || size.contains(&0.0)
            || !finite(*draw_offset_px)
            || !draw_size_px.iter().all(|v| v.is_finite() && *v > 0.0) =>
        {
            return Err(Invalid("tile object GID, region or draw bounds"));
        }
        _ => {}
    }
    let (min, extent) = object.bounds_px();
    if (0..2).any(|i| !(min[i] + extent[i]).is_finite()) {
        return Err(Invalid("object bounds overflow"));
    }
    Ok(())
}
