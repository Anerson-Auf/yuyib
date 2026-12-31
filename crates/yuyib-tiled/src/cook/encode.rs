use yuyib_assets::content_hash_blake3;
use yuyib_game_2d::TileFlip2d;

use crate::{
    FLIPPED_DIAGONALLY, FLIPPED_HORIZONTALLY, FLIPPED_VERTICALLY, ImportedTiledMap,
    ImportedTiledObject2d, TiledObjectShape2d as Shape, TiledPropertyValue as Property,
};

use super::{
    ALIGNMENTS, HEADER_LEN, MAGIC, MAP_COOK_SCHEMA, MAX_COOKED_MAP_BYTES, Result, limit, validate,
};

pub(super) fn map(map: &ImportedTiledMap, manifest_hash: Option<&str>) -> Result<Vec<u8>> {
    validate::map(map)?;
    let mut out = Writer(vec![0; HEADER_LEN]);
    out.0.push(u8::from(manifest_hash.is_some()));
    if let Some(hash) = manifest_hash {
        out.0.extend_from_slice(hash.as_bytes());
    }
    for axis in map.tile_origin {
        out.0.extend_from_slice(&axis.to_le_bytes());
    }
    out.pair(map.grid);
    out.pair(map.tile_pixel_size);
    out.count(map.visual_layers.len());
    out.count(map.tilesets.len());
    for atlas in &map.tilesets {
        out.string(&atlas.image_uri);
        out.pair(atlas.image_pixel_size);
        out.pair([atlas.region_size.width(), atlas.region_size.height()]);
        out.count(atlas.region_origins.len());
        for origin in &atlas.region_origins {
            out.pair([origin.x, origin.y]);
        }
    }
    let width = super::cell_bytes(map.region_count());
    for layer in &map.visual_layers {
        out.string(&layer.name);
        out.point(layer.offset_px);
        out.point(layer.parallax);
        out.0.reserve(layer.cells.len() * width);
        for (cell, flip) in layer.cells.iter().zip(&layer.flips) {
            let code = cell_code(*cell, *flip);
            out.0.extend_from_slice(&code.to_le_bytes()[..width]);
        }
    }
    for chunk in map.solid.chunks(8) {
        let mut bits = 0;
        for (i, &solid) in chunk.iter().enumerate() {
            bits |= u8::from(solid) << i;
        }
        out.0.push(bits);
    }
    out.count(map.tile_animations.len());
    for animation in &map.tile_animations {
        out.word(animation.base_region);
        out.count(animation.frames.len());
        for &(index, ms) in &animation.frames {
            out.pair([index, ms]);
        }
    }
    out.count(map.object_layers.len());
    for layer in &map.object_layers {
        out.string(layer.name());
        out.count(layer.visual_layers_before());
        out.0.push(u8::from(layer.visible()));
        out.point(layer.parallax());
        out.count(layer.objects().len());
        for object in layer.objects() {
            out.object(object)?;
        }
    }
    limit("artifact bytes", out.0.len(), MAX_COOKED_MAP_BYTES)?;
    let (header, payload) = out.0.split_at_mut(HEADER_LEN);
    header[..4].copy_from_slice(MAGIC);
    header[4..8].copy_from_slice(&MAP_COOK_SCHEMA.to_le_bytes());
    header[8..12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    header[12..].copy_from_slice(content_hash_blake3(payload).as_bytes());
    Ok(out.0)
}

pub(super) fn cell_code(cell: Option<u32>, flip: TileFlip2d) -> u32 {
    (cell.map_or(0, |index| index + 1) << 3) | (flags(flip) >> 29)
}

fn flags(flip: TileFlip2d) -> u32 {
    (u32::from(flip.horizontal) * FLIPPED_HORIZONTALLY)
        | (u32::from(flip.vertical) * FLIPPED_VERTICALLY)
        | (u32::from(flip.diagonal) * FLIPPED_DIAGONALLY)
}

// All lengths have already passed the schema budgets, including the u32 wire limit.
struct Writer(Vec<u8>);

impl Writer {
    fn word(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    fn count(&mut self, value: usize) {
        self.word(value as u32);
    }

    fn string(&mut self, value: &str) {
        self.count(value.len());
        self.0.extend_from_slice(value.as_bytes());
    }

    fn pair(&mut self, [x, y]: [u32; 2]) {
        self.word(x);
        self.word(y);
    }

    fn point(&mut self, value: [f32; 2]) {
        self.pair(value.map(f32::to_bits));
    }

    fn object(&mut self, object: &ImportedTiledObject2d) -> Result<()> {
        self.string(object.name());
        self.string(object.class());
        self.0.push(u8::from(object.visible()));
        self.point(object.position_px());
        self.point(object.size_px());
        match object.shape() {
            Shape::Point => self.0.push(0),
            Shape::Rect => self.0.push(1),
            Shape::Ellipse => self.0.push(2),
            Shape::Polygon { points_px } | Shape::Polyline { points_px } => {
                self.0
                    .push(if matches!(object.shape(), Shape::Polygon { .. }) {
                        3
                    } else {
                        4
                    });
                self.count(points_px.len());
                for &point in points_px {
                    self.point(point);
                }
            }
            Shape::Tile {
                gid,
                region_index,
                flip,
                alignment,
                draw_offset_px,
                draw_size_px,
            } => {
                self.0.push(5);
                self.word(*gid | flags(*flip));
                self.word(*region_index);
                let tag = ALIGNMENTS
                    .iter()
                    .position(|v| v == alignment)
                    .ok_or(super::MapCookError::Invalid("tile alignment"))?;
                self.0.push(tag as u8);
                self.point(*draw_offset_px);
                self.point(*draw_size_px);
            }
        }
        self.count(object.properties().len());
        for (key, value) in object.properties() {
            self.string(key);
            match value {
                Property::Bool(b) => self.0.push(u8::from(*b)),
                Property::String(s) => {
                    self.0.push(2);
                    self.string(s);
                }
                Property::Number(n) => {
                    self.0.push(3);
                    self.0.extend_from_slice(&n.to_le_bytes());
                }
            }
        }
        Ok(())
    }
}
