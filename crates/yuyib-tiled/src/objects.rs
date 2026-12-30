//! Tiled objectgroup geometry, tile references and properties.

mod tile;

pub use tile::TiledObjectAlignment2d;

use crate::{BoundTiledMap2d, TiledRegion};
use std::fmt;

#[cfg(feature = "source-import")]
use super::bounds::bounded_list;
#[cfg(feature = "source-import")]
use serde::{Deserialize, Deserializer};
use yuyib_game_2d::TileFlip2d;

#[cfg(feature = "source-import")]
use super::{RawProperty, ResolvedTileset, TiledImportError, TiledImportLimits};
#[cfg(feature = "source-import")]
use TiledImportError::Unsupported;

/// Absolute per-layer allocation limit during Tiled document decoding.
/// The configured soft limit is checked independently.
pub const MAX_TILED_LAYER_OBJECTS: usize = 16_384;

const MAX_PATH_POINTS: usize = 64;

/// Hard cap on polygon vertices per object.
pub const MAX_POLYGON_POINTS: usize = MAX_PATH_POINTS;

/// Maximum number of vertices in an open polyline.
pub const MAX_POLYLINE_POINTS: usize = MAX_PATH_POINTS;

/// Typed Tiled custom property value (bounded import set).
#[derive(Clone, Debug, PartialEq)]
pub enum TiledPropertyValue {
    /// JSON bool.
    Bool(bool),
    /// JSON string.
    String(String),
    /// Finite JSON number stored as `f64`.
    Number(f64),
}

impl TiledPropertyValue {
    /// Returns the string value when this is a string property.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value.as_str()),
            _ => None,
        }
    }
}

/// Geometry kind for one imported Tiled object.
#[derive(Clone, Debug, PartialEq)]
pub enum TiledObjectShape2d {
    /// Zero-size point marker.
    Point,
    /// Axis-aligned rectangle (`position_px` top-left + `size_px`).
    Rect,
    /// Ellipse inscribed in the object's AABB.
    Ellipse,
    /// Closed polygon; vertices are relative to `position_px`.
    Polygon {
        /// Relative vertex list (at least 3).
        points_px: Vec<[f32; 2]>,
    },
    /// Open path. Only consecutive vertices form segments.
    Polyline {
        /// Ordered vertices relative to the object position, at least two.
        points_px: Vec<[f32; 2]>,
    },
    /// Image from a map tileset, anchored at the authored object position.
    Tile {
        /// Map GID without the four reserved high bits.
        gid: u32,
        /// Index into the concatenated atlas, as used by tile layers.
        region_index: u32,
        /// Orthogonal Tiled flip flags.
        flip: TileFlip2d,
        /// Effective tileset alignment.
        alignment: TiledObjectAlignment2d,
        /// Rendered top left relative to the anchor, including the scaled tileset offset.
        draw_offset_px: [f32; 2],
        /// Rendered image bounds after fitting and diagonal flipping.
        draw_size_px: [f32; 2],
    },
}

/// One imported object from an object layer.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedTiledObject2d {
    pub(super) visible: bool,
    name: String,
    class: String,
    position_px: [f32; 2],
    size_px: [f32; 2],
    shape: TiledObjectShape2d,
    properties: Vec<(String, TiledPropertyValue)>,
}

impl ImportedTiledObject2d {
    /// Effective visibility including all ancestor layers.
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    /// Builds one imported object (authoring / LDtk bridge).
    ///
    /// Shape is [`TiledObjectShape2d::Point`] when `size_px` is zero, otherwise
    /// [`TiledObjectShape2d::Rect`].
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        class: impl Into<String>,
        position_px: [f32; 2],
        size_px: [f32; 2],
        properties: Vec<(String, TiledPropertyValue)>,
    ) -> Self {
        let shape = if size_px == [0.0, 0.0] {
            TiledObjectShape2d::Point
        } else {
            TiledObjectShape2d::Rect
        };
        Self {
            visible: true,
            name: name.into(),
            class: class.into(),
            position_px,
            size_px,
            shape,
            properties,
        }
    }

    /// Overrides geometry kind without changing the authored origin and size.
    #[must_use]
    pub fn with_shape(mut self, shape: TiledObjectShape2d) -> Self {
        self.shape = shape;
        self
    }

    /// Object name (may be empty when Tiled omitted it).
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Object class (`class`, falling back to legacy `type`).
    #[must_use]
    pub fn class(&self) -> &str {
        &self.class
    }

    /// Authored origin after group offsets and window rebasing. This is the anchor
    /// for tiles, the vertex origin for paths and the top left for rectangles.
    #[must_use]
    pub const fn position_px(&self) -> [f32; 2] {
        self.position_px
    }

    /// Authored tile size with omitted dimensions filled from the atlas, bounding
    /// size for paths, or the dimensions of the geometric object, in pixels.
    #[must_use]
    pub const fn size_px(&self) -> [f32; 2] {
        self.size_px
    }

    /// Top left and size of the visible bounds in map or window pixels.
    /// The bounds of a path or anchored tile may start away from its origin.
    #[must_use]
    pub fn bounds_px(&self) -> ([f32; 2], [f32; 2]) {
        let (offset, size) = self.relative_bounds();
        (
            [
                self.position_px[0] + offset[0],
                self.position_px[1] + offset[1],
            ],
            size,
        )
    }

    fn relative_bounds(&self) -> ([f32; 2], [f32; 2]) {
        match &self.shape {
            TiledObjectShape2d::Polygon { points_px }
            | TiledObjectShape2d::Polyline { points_px } => {
                let (min, max) = path_bounds(points_px);
                (min, [max[0] - min[0], max[1] - min[1]])
            }
            TiledObjectShape2d::Tile {
                draw_offset_px,
                draw_size_px,
                ..
            } => (*draw_offset_px, *draw_size_px),
            _ => ([0.0; 2], self.size_px),
        }
    }

    /// Geometry kind.
    #[must_use]
    pub const fn shape(&self) -> &TiledObjectShape2d {
        &self.shape
    }

    /// Custom properties in document order.
    #[must_use]
    pub fn properties(&self) -> &[(String, TiledPropertyValue)] {
        &self.properties
    }

    /// Looks up a property by name.
    #[must_use]
    pub fn property(&self, name: &str) -> Option<&TiledPropertyValue> {
        self.properties
            .iter()
            .find_map(|(key, value)| (key == name).then_some(value))
    }

    /// Returns whether `point_px` lies inside this object's shape (pixel space).
    #[must_use]
    pub fn contains_point_px(&self, point_px: [f32; 2]) -> bool {
        match &self.shape {
            TiledObjectShape2d::Point => {
                (point_px[0] - self.position_px[0]).abs() < f32::EPSILON
                    && (point_px[1] - self.position_px[1]).abs() < f32::EPSILON
            }
            TiledObjectShape2d::Rect | TiledObjectShape2d::Tile { .. } => {
                let (origin, size) = self.bounds_px();
                point_in_aabb(point_px, origin, size)
            }
            TiledObjectShape2d::Polyline { points_px } => {
                let absolute =
                    |p: [f32; 2]| [p[0] + self.position_px[0], p[1] + self.position_px[1]];
                points_px
                    .windows(2)
                    .any(|pair| on_segment(point_px, absolute(pair[0]), absolute(pair[1])))
            }
            TiledObjectShape2d::Ellipse => {
                point_in_ellipse(point_px, self.position_px, self.size_px)
            }
            TiledObjectShape2d::Polygon { points_px } => {
                let absolute: Vec<[f32; 2]> = points_px
                    .iter()
                    .map(|p| [self.position_px[0] + p[0], self.position_px[1] + p[1]])
                    .collect();
                point_in_polygon(point_px, &absolute)
            }
        }
    }
}

// Work in f64 so distance products of finite f32 coordinates cannot overflow.
fn on_segment(point: [f32; 2], a: [f32; 2], b: [f32; 2]) -> bool {
    let relative = |p: [f32; 2]| {
        [
            f64::from(p[0]) - f64::from(a[0]),
            f64::from(p[1]) - f64::from(a[1]),
        ]
    };
    let [x, y] = relative(point);
    let [dx, dy] = relative(b);
    let length2 = dx * dx + dy * dy;
    let t = if length2 == 0.0 {
        0.0
    } else {
        ((x * dx + y * dy) / length2).clamp(0.0, 1.0)
    };
    (x - dx * t).hypot(y - dy * t) <= f64::from(f32::EPSILON)
}

impl BoundTiledMap2d {
    /// Iterates an open path in window-local world coordinates without allocating.
    /// Returns None for other shapes. Hidden paths remain accessible to game logic.
    pub fn object_world_polyline<'a>(
        &self,
        object: &'a ImportedTiledObject2d,
    ) -> Option<impl ExactSizeIterator<Item = [f32; 2]> + 'a> {
        let TiledObjectShape2d::Polyline { points_px } = object.shape() else {
            return None;
        };
        let origin = object.position_px();
        let tile = self.tile_pixel_size();
        let world = self.world_tile_size();
        let scale = [world[0] / tile[0] as f32, world[1] / tile[1] as f32];
        Some(
            points_px
                .iter()
                .map(move |p| [(origin[0] + p[0]) * scale[0], (origin[1] + p[1]) * scale[1]]),
        )
    }
}

fn point_in_aabb(point: [f32; 2], origin: [f32; 2], size: [f32; 2]) -> bool {
    point[0] >= origin[0]
        && point[1] >= origin[1]
        && point[0] <= origin[0] + size[0]
        && point[1] <= origin[1] + size[1]
}

fn point_in_ellipse(point: [f32; 2], origin: [f32; 2], size: [f32; 2]) -> bool {
    if size[0] <= 0.0 || size[1] <= 0.0 {
        return false;
    }
    let cx = origin[0] + size[0] * 0.5;
    let cy = origin[1] + size[1] * 0.5;
    let rx = size[0] * 0.5;
    let ry = size[1] * 0.5;
    let nx = (point[0] - cx) / rx;
    let ny = (point[1] - cy) / ry;
    nx * nx + ny * ny <= 1.0
}

fn point_in_polygon(point: [f32; 2], vertices: &[[f32; 2]]) -> bool {
    if vertices.len() < 3 {
        return false;
    }
    // Ray cast +X; count crossings (even-odd).
    let mut inside = false;
    let mut j = vertices.len() - 1;
    for i in 0..vertices.len() {
        let pi = vertices[i];
        let pj = vertices[j];
        let intersect = ((pi[1] > point[1]) != (pj[1] > point[1]))
            && (point[0]
                < (pj[0] - pi[0]) * (point[1] - pi[1]) / (pj[1] - pi[1] + f32::EPSILON) + pi[0]);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// One imported object layer.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedTiledObjectLayer2d {
    pub(super) visual_layers_before: usize,
    pub(super) visible: bool,
    pub(super) parallax: [f32; 2],
    name: String,
    objects: Vec<ImportedTiledObject2d>,
}

impl ImportedTiledObjectLayer2d {
    /// Number of visible tile layers preceding this object layer in Tiled.
    #[must_use]
    pub const fn visual_layers_before(&self) -> usize {
        self.visual_layers_before
    }

    /// Effective visibility including all ancestor layers.
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    /// Effective parallax including parent groups.
    #[must_use]
    pub const fn parallax(&self) -> [f32; 2] {
        self.parallax
    }

    /// Builds one object layer.
    #[must_use]
    pub fn new(name: impl Into<String>, objects: Vec<ImportedTiledObject2d>) -> Self {
        Self {
            visible: true,
            visual_layers_before: 0,
            parallax: [1.0; 2],
            name: name.into(),
            objects,
        }
    }

    /// Layer name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Objects in document order.
    #[must_use]
    pub fn objects(&self) -> &[ImportedTiledObject2d] {
        &self.objects
    }
}

/// Converts Tiled pixel geometry into world centre + size using the bind scale.
///
/// World Y grows downward, matching [`super::TileMap2d`] / Tiled right-down.
#[must_use]
pub fn world_from_tiled_px(
    position_px: [f32; 2],
    size_px: [f32; 2],
    tile_pixel_size: [u32; 2],
    world_tile_size: [f32; 2],
) -> ([f32; 2], [f32; 2]) {
    let scale = [
        world_tile_size[0] / tile_pixel_size[0] as f32,
        world_tile_size[1] / tile_pixel_size[1] as f32,
    ];
    let size = [size_px[0] * scale[0], size_px[1] * scale[1]];
    let center = [
        position_px[0] * scale[0] + size[0] * 0.5,
        position_px[1] * scale[1] + size[1] * 0.5,
    ];
    (center, size)
}

#[cfg(feature = "source-import")]
#[derive(Debug, Deserialize)]
pub(super) struct RawObject {
    pub(super) visible: Option<bool>,
    #[serde(default)]
    pub(super) rotation: f64,
    #[serde(default)]
    pub(super) name: String,
    #[serde(default, rename = "type")]
    pub(super) type_name: String,
    #[serde(default)]
    pub(super) class: String,
    #[serde(default)]
    pub(super) x: f64,
    #[serde(default)]
    pub(super) y: f64,
    #[serde(default)]
    pub(super) width: f64,
    #[serde(default)]
    pub(super) height: f64,
    #[serde(default)]
    pub(super) point: bool,
    #[serde(default)]
    pub(super) ellipse: bool,
    #[serde(default, deserialize_with = "deserialize_points")]
    pub(super) polygon: Option<Vec<RawPoint>>,
    #[serde(default, deserialize_with = "deserialize_points")]
    pub(super) polyline: Option<Vec<RawPoint>>,
    #[serde(default, deserialize_with = "deserialize_gid")]
    pub(super) gid: Option<u32>,
    #[serde(default)]
    pub(super) capsule: bool,
    #[serde(default)]
    pub(super) template: Option<String>,
    #[serde(default)]
    pub(super) text: Option<serde_json::Value>,
    #[serde(default)]
    pub(super) properties: Option<Vec<RawProperty>>,
}

#[cfg(feature = "source-import")]
#[derive(Debug, Deserialize, Clone)]
pub(super) struct RawPoint {
    pub(super) x: f32,
    pub(super) y: f32,
}

#[cfg(feature = "source-import")]
fn deserialize_gid<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    u32::deserialize(d).map(Some)
}

#[cfg(feature = "source-import")]
fn deserialize_points<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<RawPoint>>, D::Error> {
    bounded_list(d, MAX_PATH_POINTS, "Tiled path exceeds vertex limit")
}

#[cfg(feature = "source-import")]
pub(super) fn deserialize_objects<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<RawObject>>, D::Error> {
    bounded_list(
        d,
        MAX_TILED_LAYER_OBJECTS,
        "Tiled layer exceeds 16384 objects",
    )
}

pub(super) struct ObjectIndex(Vec<IndexedLayer>);

struct IndexedLayer {
    metadata: ImportedTiledObjectLayer2d,
    offset: [f64; 2],
    entries: Vec<([f64; 2], ImportedTiledObject2d)>,
}

impl ObjectIndex {
    #[cfg(feature = "source-import")]
    pub(super) fn new(
        layers: &[super::RawLayer],
        limits: &TiledImportLimits,
        tilesets: &[ResolvedTileset],
    ) -> Result<Self, TiledImportError> {
        let mut out = Vec::new();
        let mut visual_layers_before = 0;
        for layer in layers {
            if layer.layer_type != "objectgroup" {
                if layer.visible != Some(false) && !layer.name.eq_ignore_ascii_case("collision") {
                    visual_layers_before += 1;
                }
                continue;
            }
            super::validate_layer_name(&layer.name, limits)?;
            if out.len() >= limits.max_object_layers {
                return Err(TiledImportError::ObjectLayerLimit {
                    limit: limits.max_object_layers,
                });
            }
            let objects_raw = layer.objects.as_deref().unwrap_or(&[]);
            if objects_raw.len() > limits.max_objects_per_layer {
                return Err(TiledImportError::ObjectLimit {
                    limit: limits.max_objects_per_layer,
                    actual: objects_raw.len(),
                });
            }
            let mut entries = Vec::with_capacity(objects_raw.len());
            for raw in objects_raw {
                let mut object = convert_object(raw, limits, tilesets)?;
                object.visible &= layer.visible != Some(false);
                entries.push(([raw.x, raw.y], object));
            }
            out.push(IndexedLayer {
                metadata: ImportedTiledObjectLayer2d {
                    visual_layers_before,
                    visible: layer.visible != Some(false),
                    parallax: [layer.parallaxx, layer.parallaxy],
                    name: layer.name.clone(),
                    objects: Vec::new(),
                },
                offset: [layer.offsetx, layer.offsety],
                entries,
            });
        }
        Ok(Self(out))
    }

    // A regular YMAP uses local f32 pixel positions. Store the original f64
    // positions separately until the host chooses a window, once per object.
    #[cfg(feature = "source-import")]
    pub(super) fn into_templates(self) -> (Vec<ImportedTiledObjectLayer2d>, Vec<[f64; 2]>) {
        let mut layers = Vec::with_capacity(self.0.len());
        let mut positions = Vec::new();
        for mut layer in self.0 {
            positions.push(layer.offset);
            for (position, mut object) in layer.entries {
                positions.push(position);
                object.position_px = [0.; 2];
                layer.metadata.objects.push(object);
            }
            layers.push(layer.metadata);
        }
        (layers, positions)
    }

    pub(super) fn from_templates(
        layers: Vec<ImportedTiledObjectLayer2d>,
        mut positions: impl Iterator<Item = [f64; 2]>,
    ) -> Result<Self, &'static str> {
        let mut next = || {
            positions
                .next()
                .filter(|p| p.iter().all(|v| v.is_finite()))
                .ok_or("missing or non-finite world object coordinates")
        };
        let mut out = Vec::with_capacity(layers.len());
        for mut metadata in layers {
            let offset = next()?;
            // Apply the same transform bound as the source layer flattener.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "check the target precision"
            )]
            if !offset.into_iter().all(|value| (value as f32).is_finite()) {
                return Err("unrepresentable object layer offset");
            }
            let objects = std::mem::take(&mut metadata.objects);
            let mut entries = Vec::with_capacity(objects.len());
            for object in objects {
                if object.position_px.map(f32::to_bits) != [0; 2] {
                    return Err("nonzero object template position");
                }
                entries.push((next()?, object));
            }
            out.push(IndexedLayer {
                metadata,
                offset,
                entries,
            });
        }
        if positions.next().is_some() {
            return Err("extra object coordinates");
        }
        Ok(Self(out))
    }

    pub(super) fn project(
        &self,
        window: TiledRegion,
        tile_size: [u32; 2],
    ) -> Result<Vec<ImportedTiledObjectLayer2d>, &'static str> {
        let start = [
            f64::from(window.origin[0]) * f64::from(tile_size[0]),
            f64::from(window.origin[1]) * f64::from(tile_size[1]),
        ];
        let mut out = Vec::with_capacity(self.0.len());
        for layer in &self.0 {
            let mut selected = layer.metadata.clone();
            for (position, object) in &layer.entries {
                // Rebase before narrowing to f32 so distant adjacent pixels remain distinct.
                let local = [
                    position[0] - start[0] + layer.offset[0],
                    position[1] - start[1] + layer.offset[1],
                ];
                if intersects_window(object, local, window, tile_size)? {
                    let mut visible = object.clone();
                    visible.position_px = local.map(|v| v as f32);
                    check_position(&visible)?;
                    selected.objects.push(visible);
                }
            }
            out.push(selected);
        }
        Ok(out)
    }

    #[cfg(feature = "source-import")]
    pub(super) fn into_finite(self) -> Result<Vec<ImportedTiledObjectLayer2d>, TiledImportError> {
        let mut out = Vec::with_capacity(self.0.len());
        for mut layer in self.0 {
            for (position, mut object) in layer.entries {
                object.position_px =
                    std::array::from_fn(|axis| (position[axis] + layer.offset[axis]) as f32);
                check_position(&object).map_err(Unsupported)?;
                layer.metadata.objects.push(object);
            }
            out.push(layer.metadata);
        }
        Ok(out)
    }
}

fn check_position(object: &ImportedTiledObject2d) -> Result<(), &'static str> {
    let (min, size) = object.bounds_px();
    if (0..2)
        .any(|axis| !object.position_px[axis].is_finite() || !(min[axis] + size[axis]).is_finite())
    {
        return Err("object bounds overflow after layer offset");
    }
    Ok(())
}

fn intersects_window(
    object: &ImportedTiledObject2d,
    local: [f64; 2],
    window: TiledRegion,
    tile_size: [u32; 2],
) -> Result<bool, &'static str> {
    if !local.into_iter().all(f64::is_finite) || !object.size_px.into_iter().all(f32::is_finite) {
        return Err("object bounds overflow");
    }
    let limit = [
        f64::from(window.size[0]) * f64::from(tile_size[0]),
        f64::from(window.size[1]) * f64::from(tile_size[1]),
    ];
    if let TiledObjectShape2d::Polyline { points_px } = &object.shape {
        let project = |p: [f32; 2]| [local[0] + f64::from(p[0]), local[1] + f64::from(p[1])];
        return Ok(points_px
            .windows(2)
            .any(|pair| segment_intersects(project(pair[0]), project(pair[1]), limit)));
    }
    let (min, max) = match &object.shape {
        TiledObjectShape2d::Polygon { points_px } => {
            let (min, max) = path_bounds(points_px);
            (min.map(f64::from), max.map(f64::from))
        }
        _ => {
            let (min, size) = object.relative_bounds();
            let min = min.map(f64::from);
            (min, std::array::from_fn(|i| min[i] + f64::from(size[i])))
        }
    };
    Ok((0..2).all(|axis| {
        let start = local[axis] + min[axis];
        start < limit[axis]
            && if min[axis] == max[axis] {
                start >= 0.0
            } else {
                local[axis] + max[axis] > 0.0
            }
    }))
}

// Intersect the segment's parameter interval with each half-open axis.
// A single point of contact counts only on the left and top edges.
fn segment_intersects(a: [f64; 2], b: [f64; 2], limit: [f64; 2]) -> bool {
    let (mut enter, mut exit) = (0.0_f64, 1.0_f64);
    for axis in 0..2 {
        let d = b[axis] - a[axis];
        if d == 0.0 {
            if a[axis] < 0.0 || a[axis] >= limit[axis] {
                return false;
            }
        } else {
            let lo = -a[axis] / d;
            let hi = (limit[axis] - a[axis]) / d;
            enter = enter.max(lo.min(hi));
            exit = exit.min(lo.max(hi));
        }
    }
    enter < exit
        || (enter == exit
            && (0..2).all(|i| {
                let point = a[i] + enter * (b[i] - a[i]);
                point >= 0.0 && point < limit[i]
            }))
}

#[cfg(feature = "source-import")]
fn convert_object(
    raw: &RawObject,
    limits: &TiledImportLimits,
    tilesets: &[ResolvedTileset],
) -> Result<ImportedTiledObject2d, TiledImportError> {
    if raw.name.len() > limits.max_object_name_bytes {
        return Err(TiledImportError::ObjectName);
    }
    if raw.rotation != 0.0 {
        return Err(Unsupported("rotated objects are not supported"));
    }
    if raw.template.is_some() || raw.text.is_some() || raw.capsule {
        return Err(Unsupported(
            "object templates, text and capsules are not supported",
        ));
    }
    if !raw.x.is_finite() || !raw.y.is_finite() || !raw.width.is_finite() || !raw.height.is_finite()
    {
        return Err(Unsupported("object geometry must be finite"));
    }
    if raw.width < 0.0 || raw.height < 0.0 {
        return Err(Unsupported("object size must be non-negative"));
    }
    let dimensions = [raw.width, raw.height].map(|v| v as f32);
    if !dimensions.into_iter().all(f32::is_finite)
        || (raw.width > 0.0 && dimensions[0] == 0.0)
        || (raw.height > 0.0 && dimensions[1] == 0.0)
    {
        return Err(Unsupported("object dimensions exceed pixel range"));
    }
    let shapes = [
        raw.point,
        raw.ellipse,
        raw.polygon.is_some(),
        raw.polyline.is_some(),
        raw.gid.is_some(),
    ];
    if shapes.into_iter().filter(|present| *present).count() > 1 {
        return Err(Unsupported(
            "object cannot combine multiple shapes or a shape and GID",
        ));
    }

    let (shape, size_px) = if let Some(raw_gid) = raw.gid {
        tile::convert(raw, raw_gid, tilesets)?
    } else if let Some(points) = raw.polyline.as_ref().or(raw.polygon.as_ref()) {
        let open = raw.polyline.is_some();
        if open && points.len() < 2 {
            return Err(Unsupported("polyline requires at least 2 points"));
        }
        if !open && points.len() < 3 {
            return Err(Unsupported("polygon requires at least 3 points"));
        }
        let mut points_px = Vec::with_capacity(points.len());
        for point in points {
            if !point.x.is_finite() || !point.y.is_finite() {
                return Err(Unsupported("Tiled path vertices must be finite"));
            }
            points_px.push([point.x, point.y]);
        }
        let (min, max) = path_bounds(&points_px);
        let size = [max[0] - min[0], max[1] - min[1]];
        if !size.into_iter().all(f32::is_finite) {
            return Err(Unsupported("Tiled path bounds overflow"));
        }
        let shape = if open {
            TiledObjectShape2d::Polyline { points_px }
        } else {
            TiledObjectShape2d::Polygon { points_px }
        };
        (shape, size)
    } else if raw.ellipse {
        if raw.width == 0.0 || raw.height == 0.0 {
            return Err(Unsupported("ellipse requires positive width and height"));
        }
        (TiledObjectShape2d::Ellipse, dimensions)
    } else if raw.point || (raw.width == 0.0 && raw.height == 0.0) {
        (TiledObjectShape2d::Point, [0.0; 2])
    } else {
        (TiledObjectShape2d::Rect, dimensions)
    };

    let class = if !raw.class.is_empty() {
        raw.class.clone()
    } else {
        raw.type_name.clone()
    };
    if class.len() > limits.max_object_name_bytes {
        return Err(TiledImportError::ObjectName);
    }
    let properties = convert_properties(raw.properties.as_deref().unwrap_or(&[]), limits)?;
    Ok(ImportedTiledObject2d {
        visible: raw.visible != Some(false),
        name: raw.name.clone(),
        class,
        position_px: [raw.x as f32, raw.y as f32],
        size_px,
        shape,
        properties,
    })
}

fn path_bounds(points_px: &[[f32; 2]]) -> ([f32; 2], [f32; 2]) {
    if points_px.is_empty() {
        return ([0.0; 2], [0.0; 2]);
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for point in points_px {
        min_x = min_x.min(point[0]);
        min_y = min_y.min(point[1]);
        max_x = max_x.max(point[0]);
        max_y = max_y.max(point[1]);
    }
    ([min_x, min_y], [max_x, max_y])
}

#[cfg(feature = "source-import")]
fn convert_properties(
    raw: &[RawProperty],
    limits: &TiledImportLimits,
) -> Result<Vec<(String, TiledPropertyValue)>, TiledImportError> {
    if raw.len() > limits.max_properties_per_object {
        return Err(TiledImportError::ObjectPropertyLimit {
            limit: limits.max_properties_per_object,
            actual: raw.len(),
        });
    }
    let mut out = Vec::with_capacity(raw.len());
    for property in raw {
        if property.name.is_empty() || property.name.len() > limits.max_object_name_bytes {
            return Err(TiledImportError::ObjectName);
        }
        let value = match &property.value {
            serde_json::Value::Bool(value) => TiledPropertyValue::Bool(*value),
            serde_json::Value::String(value) => {
                if value.len() > limits.max_property_string_bytes {
                    return Err(TiledImportError::ObjectPropertyString);
                }
                TiledPropertyValue::String(value.clone())
            }
            serde_json::Value::Number(value) => {
                let number = value.as_f64().ok_or(TiledImportError::Unsupported(
                    "object property number must be finite f64",
                ))?;
                if !number.is_finite() {
                    return Err(TiledImportError::Unsupported(
                        "object property number must be finite",
                    ));
                }
                TiledPropertyValue::Number(number)
            }
            _ => {
                return Err(TiledImportError::Unsupported(
                    "object properties support bool/string/number only",
                ));
            }
        };
        out.push((property.name.clone(), value));
    }
    Ok(out)
}

#[cfg(feature = "source-import")]
/// Parses TMX `points="x,y x,y ..."` into relative path vertices.
pub(super) fn parse_tmx_points(text: &str) -> Result<Vec<RawPoint>, TiledImportError> {
    let mut points = Vec::new();
    for token in text.split_whitespace() {
        if points.len() == MAX_PATH_POINTS {
            return Err(Unsupported("Tiled path exceeds vertex limit"));
        }
        let (x_text, y_text) = token.split_once(',').ok_or(TiledImportError::Unsupported(
            "tmx path points must be x,y pairs",
        ))?;
        let x: f32 = x_text
            .parse()
            .map_err(|_| TiledImportError::Unsupported("invalid tmx path x"))?;
        let y: f32 = y_text
            .parse()
            .map_err(|_| TiledImportError::Unsupported("invalid tmx path y"))?;
        if !x.is_finite() || !y.is_finite() {
            return Err(TiledImportError::Unsupported(
                "tmx path points must be finite",
            ));
        }
        points.push(RawPoint { x, y });
    }
    Ok(points)
}

impl fmt::Display for TiledPropertyValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(value) => write!(formatter, "{value}"),
            Self::String(value) => formatter.write_str(value),
            Self::Number(value) => write!(formatter, "{value}"),
        }
    }
}
