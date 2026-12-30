//! Resolve Tiled's authored anchor separately from the rendered tile rectangle.

#[cfg(feature = "source-import")]
use super::RawObject;
use super::{ImportedTiledObject2d, TiledObjectShape2d};
use crate::BoundTiledMap2d;
#[cfg(feature = "source-import")]
use crate::{GID_MASK, ResolvedTileset, TiledImportError, resolve_tile};
#[cfg(feature = "source-import")]
use TiledImportError::Unsupported;
use yuyib_game_2d::Sprite2d;
#[cfg(feature = "source-import")]
use yuyib_game_2d::TileFlip2d;

/// Effective tileset alignment of an orthogonal tile object.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TiledObjectAlignment2d {
    /// Upper left corner.
    TopLeft,
    /// Midpoint of the upper edge.
    Top,
    /// Upper right corner.
    TopRight,
    /// Midpoint of the left edge.
    Left,
    /// Center of the object.
    Center,
    /// Midpoint of the right edge.
    Right,
    /// Lower left corner. Also used for omitted or unspecified alignment.
    #[default]
    BottomLeft,
    /// Midpoint of the lower edge.
    Bottom,
    /// Lower right corner.
    BottomRight,
}

impl TiledObjectAlignment2d {
    #[cfg(feature = "source-import")]
    pub(crate) fn parse(text: Option<&str>) -> Result<Self, TiledImportError> {
        Ok(match text {
            None | Some("unspecified" | "bottomleft") => Self::BottomLeft,
            Some("topleft") => Self::TopLeft,
            Some("top") => Self::Top,
            Some("topright") => Self::TopRight,
            Some("left") => Self::Left,
            Some("center") => Self::Center,
            Some("right") => Self::Right,
            Some("bottom") => Self::Bottom,
            Some("bottomright") => Self::BottomRight,
            _ => return Err(Unsupported("unknown tileset objectalignment")),
        })
    }

    /// Anchor fractions measured from the top left of the authored rectangle.
    #[must_use]
    pub const fn anchor(self) -> [f32; 2] {
        match self {
            Self::TopLeft => [0.0, 0.0],
            Self::Top => [0.5, 0.0],
            Self::TopRight => [1.0, 0.0],
            Self::Left => [0.0, 0.5],
            Self::Center => [0.5, 0.5],
            Self::Right => [1.0, 0.5],
            Self::BottomLeft => [0.0, 1.0],
            Self::Bottom => [0.5, 1.0],
            Self::BottomRight => [1.0, 1.0],
        }
    }
}

#[cfg(feature = "source-import")]
pub(super) fn convert(
    object: &RawObject,
    raw_gid: u32,
    tilesets: &[ResolvedTileset],
) -> Result<(TiledObjectShape2d, [f32; 2]), TiledImportError> {
    let gid = raw_gid & GID_MASK;
    if gid == 0 {
        return Err(Unsupported("tile object requires a nonzero GID"));
    }
    let (region_index, tileset) = resolve_tile(gid, tilesets)?;
    let flip = TileFlip2d::from_tiled_gid_flags(raw_gid);
    let native = [tileset.region_size.width(), tileset.region_size.height()].map(f64::from);
    let mut size = [object.width, object.height];
    for axis in 0..2 {
        if size[axis] == 0.0 {
            size[axis] = native[axis];
        }
    }
    let mut scale = [size[0] / native[0], size[1] / native[1]];
    let mut image = size;
    if tileset.preserve_aspect {
        scale = [scale[0].min(scale[1]); 2];
        image = [native[0] * scale[0], native[1] * scale[1]];
    }

    // Tiled scales the drawing offset with the image. Diagonal flips
    // exchange the rendered axes about the bottom left of the object box.
    let [ax, ay] = tileset.alignment.anchor().map(f64::from);
    let mut origin = [-ax * size[0], -ay * size[1]];
    let mut padding = [(size[0] - image[0]) * 0.5, (size[1] - image[1]) * 0.5];
    if flip.diagonal {
        image.swap(0, 1);
        padding.swap(0, 1);
        origin[1] = (1.0 - ay) * size[1] - size[0];
    }
    let draw_offset_px = std::array::from_fn(|axis| {
        (origin[axis] + padding[axis] + f64::from(tileset.offset[axis]) * scale[axis]) as f32
    });
    let draw_size_px = image.map(|v| v as f32);
    if !draw_offset_px.into_iter().all(f32::is_finite)
        || !draw_size_px.into_iter().all(|v| v.is_finite() && v > 0.0)
    {
        return Err(Unsupported("tile object drawing bounds overflow"));
    }
    Ok((
        TiledObjectShape2d::Tile {
            gid,
            region_index,
            flip,
            alignment: tileset.alignment,
            draw_offset_px,
            draw_size_px,
        },
        size.map(|v| v as f32),
    ))
}

impl BoundTiledMap2d {
    /// Builds a sprite for a visible tile object from this map, in window-local
    /// world coordinates. The host chooses the painter layer and applies parallax.
    /// Returns None for other shapes, hidden objects or a missing atlas region.
    #[must_use]
    pub fn tile_object_sprite(
        &self,
        object: &ImportedTiledObject2d,
        layer: i32,
    ) -> Option<Sprite2d> {
        let TiledObjectShape2d::Tile {
            region_index, flip, ..
        } = object.shape()
        else {
            return None;
        };
        if !object.visible() {
            return None;
        }
        let region = *self.tile_map().regions().get(*region_index as usize)?;
        let (center, mut size) = self.object_world_rect(object);
        // Sprite2d uses pre-rotation dimensions, while the bounds are post-rotation.
        if flip.diagonal {
            size.swap(0, 1);
        }
        let (size, radians) = flip.to_draw_size_rotation(size);
        Some(
            Sprite2d::new(region)
                .with_position(center)
                .with_size(size)
                .with_rotation(radians)
                .with_layer(layer),
        )
    }
}
