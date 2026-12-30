//! Embedded and external (JSON `.tsj` / XML `.tsx`) tileset resolution.

use yuyib_2d::{PixelPoint, TextureSize};
use yuyib_assets::ImportDependencyKind;

use super::{RawTile, TiledImportError, TiledImportLimits, TiledObjectAlignment2d};

/// Host-supplied external tileset document (`uri` as written in map `source`).
#[derive(Clone, Copy, Debug)]
pub struct ExternalTilesetBytes<'a> {
    /// Logical URI matching the map tileset `source` field.
    pub uri: &'a str,
    /// Complete tileset document bytes (JSON `.tsj` or XML `.tsx`).
    pub bytes: &'a [u8],
}

impl<'a> ExternalTilesetBytes<'a> {
    /// Borrows one host-resolved tileset document.
    #[must_use]
    pub const fn new(uri: &'a str, bytes: &'a [u8]) -> Self {
        Self { uri, bytes }
    }
}

/// Fully resolved tileset used for GID decode + atlas planning.
#[derive(Clone, Debug)]
pub(super) struct ResolvedTileset {
    pub firstgid: u32,
    pub alignment: TiledObjectAlignment2d,
    pub offset: [i32; 2],
    pub preserve_aspect: bool,
    pub grid_compatible: bool,
    pub image_uri: String,
    pub image_w: u32,
    pub image_h: u32,
    pub tilecount: u32,
    pub region_origins: Vec<PixelPoint>,
    pub region_size: TextureSize,
    pub solid_by_local: Vec<bool>,
    /// Local-id animations: `(base_local_id, frames: [(local_tileid, duration_ms)])`.
    pub animations: Vec<(u32, Vec<(u32, u32)>)>,
    /// Global region index of local id 0 (concatenated atlas order).
    pub region_base: u32,
    /// When the map referenced `source`, this is the tileset document URI.
    pub external_source_uri: Option<String>,
}

impl ResolvedTileset {
    pub(super) fn import_dependencies(&self) -> Vec<yuyib_assets::ImportDependency> {
        let mut deps = Vec::with_capacity(2);
        if let Some(uri) = &self.external_source_uri {
            deps.push(yuyib_assets::ImportDependency {
                uri: uri.clone(),
                kind: ImportDependencyKind::Required,
            });
        }
        deps.push(yuyib_assets::ImportDependency {
            uri: self.image_uri.clone(),
            kind: ImportDependencyKind::Required,
        });
        deps
    }
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
pub(super) struct RawTileOffset {
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
}

#[derive(Debug, serde::Deserialize)]
pub(crate) struct RawTileset {
    pub objectalignment: Option<String>,
    pub tileoffset: Option<RawTileOffset>,
    pub fillmode: Option<String>,
    pub firstgid: Option<u32>,
    pub name: Option<String>,
    pub image: Option<String>,
    pub imagewidth: Option<u32>,
    pub imageheight: Option<u32>,
    pub tilewidth: Option<u32>,
    pub tileheight: Option<u32>,
    pub tilecount: Option<u32>,
    pub columns: Option<u32>,
    pub margin: Option<u32>,
    pub spacing: Option<u32>,
    pub source: Option<String>,
    pub tiles: Option<Vec<RawTile>>,
    #[serde(rename = "type")]
    pub tileset_type: Option<String>,
}

/// Resolves the single map tileset (embedded or host-provided external JSON).
pub(super) fn resolve_map_tileset(
    entry: &RawTileset,
    map_tile_size: [u32; 2],
    limits: &TiledImportLimits,
    external_tilesets: &[ExternalTilesetBytes<'_>],
) -> Result<ResolvedTileset, TiledImportError> {
    let firstgid = entry
        .firstgid
        .ok_or(TiledImportError::Unsupported("tileset firstgid required"))?;
    if firstgid == 0 {
        return Err(TiledImportError::Unsupported(
            "tileset firstgid must be >= 1",
        ));
    }

    let (body, external_source_uri) = if let Some(source) = entry.source.as_deref() {
        if source.is_empty() || source.len() > limits.max_image_uri_bytes {
            return Err(TiledImportError::ExternalTilesetUri);
        }
        if entry.image.is_some()
            || entry.tilecount.is_some()
            || entry.tilewidth.is_some()
            || entry.tileheight.is_some()
            || entry.objectalignment.is_some()
            || entry.tileoffset.is_some()
            || entry.fillmode.is_some()
        {
            return Err(TiledImportError::Unsupported(
                "external tileset map entry must not embed image/tile fields",
            ));
        }
        let bytes = external_tilesets
            .iter()
            .find(|doc| doc.uri == source)
            .map(|doc| doc.bytes)
            .ok_or_else(|| TiledImportError::ExternalTilesetUnresolved {
                uri: source.to_owned(),
            })?;
        if bytes.len() > limits.max_manifest_bytes {
            return Err(TiledImportError::ManifestTooLarge {
                bytes: bytes.len(),
                limit: limits.max_manifest_bytes,
            });
        }
        let file = super::parse_tileset_document(bytes)?;
        if let Some(kind) = file.tileset_type.as_deref()
            && kind != "tileset"
        {
            return Err(TiledImportError::Unsupported(
                "external tileset type must be \"tileset\"",
            ));
        }
        if file.source.is_some() {
            return Err(TiledImportError::Unsupported(
                "nested external tileset source is not supported",
            ));
        }
        (file, Some(source.to_owned()))
    } else {
        (clone_entry_as_body(entry), None)
    };

    build_resolved(firstgid, &body, map_tile_size, limits, external_source_uri)
}

fn clone_entry_as_body(entry: &RawTileset) -> RawTileset {
    RawTileset {
        firstgid: entry.firstgid,
        objectalignment: entry.objectalignment.clone(),
        tileoffset: entry.tileoffset,
        fillmode: entry.fillmode.clone(),
        name: entry.name.clone(),
        image: entry.image.clone(),
        imagewidth: entry.imagewidth,
        imageheight: entry.imageheight,
        tilewidth: entry.tilewidth,
        tileheight: entry.tileheight,
        tilecount: entry.tilecount,
        columns: entry.columns,
        margin: entry.margin,
        spacing: entry.spacing,
        source: None,
        tiles: entry.tiles.clone(),
        tileset_type: entry.tileset_type.clone(),
    }
}

fn build_resolved(
    firstgid: u32,
    body: &RawTileset,
    map_tile_size: [u32; 2],
    limits: &TiledImportLimits,
    external_source_uri: Option<String>,
) -> Result<ResolvedTileset, TiledImportError> {
    let tilecount = body
        .tilecount
        .ok_or(TiledImportError::Unsupported("tileset tilecount required"))?;
    if tilecount == 0 || tilecount > limits.max_tileset_tiles {
        return Err(TiledImportError::TilesetTooLarge {
            tiles: tilecount,
            limit: limits.max_tileset_tiles,
        });
    }
    let tilewidth = body
        .tilewidth
        .ok_or(TiledImportError::Unsupported("tileset tilewidth required"))?;
    let tileheight = body
        .tileheight
        .ok_or(TiledImportError::Unsupported("tileset tileheight required"))?;
    if tilewidth == 0 || tileheight == 0 {
        return Err(TiledImportError::Unsupported(
            "tileset tile size must be positive",
        ));
    }
    if firstgid
        .checked_add(tilecount - 1)
        .is_none_or(|last| last > super::GID_MASK)
    {
        return Err(TiledImportError::Unsupported(
            "tileset GID range overlaps reserved flags",
        ));
    }
    let alignment = TiledObjectAlignment2d::parse(body.objectalignment.as_deref())?;
    let offset = body.tileoffset.map_or([0; 2], |v| [v.x, v.y]);
    let preserve_aspect = match body.fillmode.as_deref() {
        None | Some("stretch") => false,
        Some("preserve-aspect-fit") => true,
        _ => return Err(TiledImportError::Unsupported("unknown tileset fillmode")),
    };
    // Objects may reference an atlas larger than a grid cell. Grid layers
    // have only a single size and offset for the entire layer.
    let grid_compatible = [tilewidth, tileheight] == map_tile_size && offset == [0; 2];
    let image_uri = body
        .image
        .as_deref()
        .filter(|uri| !uri.is_empty() && uri.len() <= limits.max_image_uri_bytes)
        .ok_or(TiledImportError::ImageUri)?
        .to_owned();
    let image_w = body
        .imagewidth
        .ok_or(TiledImportError::Unsupported("tileset imagewidth required"))?;
    let image_h = body.imageheight.ok_or(TiledImportError::Unsupported(
        "tileset imageheight required",
    ))?;
    if image_w == 0 || image_h == 0 {
        return Err(TiledImportError::Unsupported(
            "tileset image size must be positive",
        ));
    }

    let margin = body.margin.unwrap_or(0);
    let spacing = body.spacing.unwrap_or(0);
    let overflow = || TiledImportError::Unsupported("tileset grid arithmetic overflow");
    let stride_x = tilewidth.checked_add(spacing).ok_or_else(overflow)?;
    let stride_y = tileheight.checked_add(spacing).ok_or_else(overflow)?;
    let columns = body
        .columns
        .unwrap_or_else(|| image_w.saturating_sub(margin) / stride_x);
    if columns == 0 {
        return Err(TiledImportError::Unsupported(
            "tileset columns resolved to zero",
        ));
    }

    let region_size =
        TextureSize::new(tilewidth, tileheight).map_err(TiledImportError::TextureSize)?;
    let mut region_origins = Vec::with_capacity(tilecount as usize);
    for local_id in 0..tilecount {
        let column = local_id % columns;
        let row = local_id / columns;
        let x = column
            .checked_mul(stride_x)
            .and_then(|v| margin.checked_add(v))
            .ok_or_else(overflow)?;
        let y = row
            .checked_mul(stride_y)
            .and_then(|v| margin.checked_add(v))
            .ok_or_else(overflow)?;
        if x.checked_add(tilewidth).ok_or_else(overflow)? > image_w
            || y.checked_add(tileheight).ok_or_else(overflow)? > image_h
        {
            return Err(TiledImportError::Unsupported(
                "tileset tile grid exceeds image bounds",
            ));
        }
        region_origins.push(PixelPoint { x, y });
    }

    let mut solid_by_local = vec![false; tilecount as usize];
    let mut animations = Vec::new();
    if let Some(tiles) = &body.tiles {
        for tile in tiles {
            if tile.id >= tilecount {
                return Err(TiledImportError::Unsupported(
                    "tileset tile id exceeds tilecount",
                ));
            }
            if tile_has_solid(tile) {
                solid_by_local[tile.id as usize] = true;
            }
            if let Some(frames) = &tile.animation {
                if frames.is_empty() {
                    return Err(TiledImportError::Unsupported(
                        "tile animation must have at least one frame",
                    ));
                }
                if frames.len() > MAX_TILE_ANIM_FRAMES {
                    return Err(TiledImportError::Unsupported(
                        "tile animation exceeds frame limit",
                    ));
                }
                if animations.len() >= MAX_ANIMATED_TILES {
                    return Err(TiledImportError::Unsupported(
                        "too many animated tiles in tileset",
                    ));
                }
                let mut converted = Vec::with_capacity(frames.len());
                for frame in frames {
                    if frame.tileid >= tilecount {
                        return Err(TiledImportError::Unsupported(
                            "animation tileid exceeds tilecount",
                        ));
                    }
                    if frame.duration == 0 {
                        return Err(TiledImportError::Unsupported(
                            "animation frame duration must be > 0",
                        ));
                    }
                    converted.push((frame.tileid, frame.duration));
                }
                animations.push((tile.id, converted));
            }
        }
    }

    Ok(ResolvedTileset {
        firstgid,
        alignment,
        offset,
        preserve_aspect,
        grid_compatible,
        image_uri,
        image_w,
        image_h,
        tilecount,
        region_origins,
        region_size,
        solid_by_local,
        animations,
        region_base: 0,
        external_source_uri,
    })
}

/// Max frames per Tiled tile animation.
pub(super) const MAX_TILE_ANIM_FRAMES: usize = 64;
/// Max animated tiles per tileset.
pub(super) const MAX_ANIMATED_TILES: usize = 256;

fn tile_has_solid(tile: &RawTile) -> bool {
    tile.properties
        .as_ref()
        .into_iter()
        .flatten()
        .any(|property| {
            property.name == "solid"
                && match &property.value {
                    serde_json::Value::Bool(value) => *value,
                    serde_json::Value::String(value) => {
                        value.eq_ignore_ascii_case("true") || value == "1"
                    }
                    serde_json::Value::Number(value) => value.as_u64() == Some(1),
                    _ => false,
                }
        })
}
