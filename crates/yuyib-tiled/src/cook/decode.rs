use yuyib_2d::{PixelPoint, TextureSize};
use yuyib_assets::content_hash_blake3;
use yuyib_game_2d::TileFlip2d;

use crate::{
    GID_MASK, HEX_ROTATION, ImportedTileAnimation2d, ImportedTiledMap, ImportedTiledObject2d,
    ImportedTiledObjectLayer2d, ImportedTiledTileset2d, ImportedTiledVisualLayer2d,
    MAX_POLYGON_POINTS, MAX_POLYLINE_POINTS, MAX_TILE_ANIM_FRAMES, TiledObjectShape2d as Shape,
    TiledPropertyValue as Property,
};

use super::{
    ALIGNMENTS, HASH_LEN, HEADER_LEN, MAGIC, MAP_COOK_SCHEMA, MAX_ANIMATIONS, MAX_COOKED_MAP_BYTES,
    MAX_LAYERS, MAX_TILESETS, MAX_URI, MapCookError, Result, limit, valid_hash,
    validate::{self, Budget},
};
use MapCookError::{Invalid, Truncated};

pub(super) fn unpack_cell(code: u32) -> (Option<u32>, TileFlip2d) {
    (
        (code >> 3).checked_sub(1),
        TileFlip2d::from_tiled_gid_flags(code << 29),
    )
}

pub(super) struct MapHeader {
    pub tile_origin: [i32; 2],
    pub grid: [u32; 2],
    pub tile_pixel_size: [u32; 2],
    pub visuals: usize,
    pub area: usize,
}

pub(super) fn header<'a>(
    bytes: &'a [u8],
    manifest_hash: Option<&str>,
) -> Result<(MapHeader, Reader<'a>)> {
    limit("artifact bytes", bytes.len(), MAX_COOKED_MAP_BYTES)?;
    let mut input = Reader {
        bytes,
        budget: Budget::default(),
        used: 0,
        max_bytes: usize::MAX,
    };
    if input.take(4)? != MAGIC {
        return Err(Invalid("magic"));
    }
    let schema = input.word()?;
    if schema != MAP_COOK_SCHEMA {
        return Err(MapCookError::Schema(schema));
    }
    let length = input.count()?;
    limit("payload bytes", length, MAX_COOKED_MAP_BYTES - HEADER_LEN)?;
    let checksum = input.take(HASH_LEN)?;
    if length > input.bytes.len() {
        return Err(Truncated);
    }
    if length != input.bytes.len() {
        return Err(Invalid("trailing bytes"));
    }
    if checksum != content_hash_blake3(input.bytes).as_bytes() {
        return Err(MapCookError::Checksum);
    }
    let stamp = if input.boolean()? {
        let hash = input.take(HASH_LEN)?;
        if !valid_hash(hash) {
            return Err(Invalid("manifest fingerprint"));
        }
        Some(hash)
    } else {
        None
    };
    if manifest_hash.is_some_and(|expected| stamp != Some(expected.as_bytes())) {
        return Err(Invalid("cache manifest does not match map"));
    }

    let tile_origin = [
        i32::from_le_bytes(input.array()?),
        i32::from_le_bytes(input.array()?),
    ];
    let grid = input.pair()?;
    let tile_pixel_size = input.pair()?;
    let visuals = input.count()?;
    let area = validate::grid_area(tile_origin, grid, visuals)?;
    Ok((
        MapHeader {
            tile_origin,
            grid,
            tile_pixel_size,
            visuals,
            area,
        },
        input,
    ))
}

pub(super) fn map(bytes: &[u8], manifest_hash: Option<&str>) -> Result<ImportedTiledMap> {
    let (meta, input) = header(bytes, manifest_hash)?;
    body(&meta, input)
}

pub(super) fn body(meta: &MapHeader, input: Reader<'_>) -> Result<ImportedTiledMap> {
    finish(meta, tilesets(input)?)
}

// Keep the cursor and cell width with the table. An image pack can check
// all links and pixel budgets here, before expanding any map layers.
pub(super) struct Tilesets<'a> {
    pub sets: Vec<ImportedTiledTileset2d>,
    width: usize,
    input: Reader<'a>,
}

impl Tilesets<'_> {
    pub(super) fn charge_per_set<T>(&mut self) -> Result<()> {
        self.input.charge::<T>(self.sets.len())
    }
}

impl Reader<'_> {
    pub(super) fn limit_allocations(&mut self, max_bytes: usize) {
        self.max_bytes = max_bytes;
    }

    // Streaming counts the actual element types before reserving their backing
    // arrays. The encoded width alone underestimates sparse cells and objects.
    fn charge<T>(&mut self, count: usize) -> Result<()> {
        self.used = self
            .used
            .saturating_add(count.saturating_mul(size_of::<T>()));
        limit("decoded level bytes", self.used, self.max_bytes)
    }
}

pub(super) fn tilesets(mut input: Reader<'_>) -> Result<Tilesets<'_>> {
    let mut base = 0u32;
    let sets = read_tilesets(&mut input, |uri, size, tile, words| {
        let origins = region_origins(words);
        let count = u32::try_from(origins.len()).map_err(|_| Invalid("region count"))?;
        let set = ImportedTiledTileset2d::new(uri, size, origins.collect(), tile, base);
        base += count;
        Ok(set)
    })?;
    Ok(Tilesets {
        sets,
        width: super::cell_bytes(base as usize),
        input,
    })
}

pub(super) fn level_region_count(mut input: Reader<'_>) -> Result<usize> {
    let counts = read_tilesets(&mut input, |_, _, _, words| Ok(words.len() / 2))?;
    Ok(counts.into_iter().sum())
}

// Inspect even unselected floors without materializing any region or cell arrays.
pub(super) fn level_images(
    mut input: Reader<'_>,
    tile: [u32; 2],
) -> Result<Vec<(String, [u32; 2])>> {
    read_tilesets(&mut input, |uri, size, region, words| {
        if words.is_empty() || size.contains(&0) {
            return Err(Invalid("empty world tileset"));
        }
        if [region.width(), region.height()] != tile {
            return Err(Invalid("LDtk region size does not match level grid"));
        }
        for origin in region_origins(words) {
            validate::region(origin, region, size)?;
        }
        Ok((uri, size))
    })
}

fn region_origins(words: &[[u8; 4]]) -> impl ExactSizeIterator<Item = PixelPoint> + '_ {
    words.as_chunks::<2>().0.iter().map(|&[x, y]| PixelPoint {
        x: u32::from_le_bytes(x),
        y: u32::from_le_bytes(y),
    })
}

fn read_tilesets<T>(
    input: &mut Reader<'_>,
    mut make: impl FnMut(String, [u32; 2], TextureSize, &[[u8; 4]]) -> Result<T>,
) -> Result<Vec<T>> {
    let atlases = input.count()?;
    limit("tilesets", atlases, MAX_TILESETS)?;
    input.list(atlases, 24, |r| {
        let uri_len = r.count()?;
        limit("image URI bytes", uri_len, MAX_URI)?;
        let image_uri = r.text(uri_len)?;
        let image_pixel_size = r.pair()?;
        let [w, h] = r.pair()?;
        let region_size = TextureSize::new(w, h).map_err(|_| Invalid("atlas region size"))?;
        let count = r.count()?;
        r.budget.regions(count)?;
        r.charge::<PixelPoint>(count)?;
        let words = r.take(count * 8)?.as_chunks::<4>().0;
        make(image_uri, image_pixel_size, region_size, words)
    })
}

pub(super) fn finish(meta: &MapHeader, table: Tilesets<'_>) -> Result<ImportedTiledMap> {
    finish_measured(meta, table).map(|(map, _)| map)
}

pub(super) fn finish_measured(
    meta: &MapHeader,
    table: Tilesets<'_>,
) -> Result<(ImportedTiledMap, usize)> {
    let MapHeader {
        tile_origin,
        grid,
        tile_pixel_size,
        visuals,
        area,
    } = *meta;
    let Tilesets {
        sets: tilesets,
        width,
        mut input,
    } = table;
    let visual_layers = input.list(visuals, 20 + area * width, |r| r.visual_layer(area, width))?;
    let mask = input.take(area.div_ceil(8))?;
    if !area.is_multiple_of(8) && mask[area / 8] >> (area % 8) != 0 {
        return Err(Invalid("collision mask padding"));
    }
    input.charge::<bool>(area)?;
    let solid = (0..area)
        .map(|i| mask[i / 8] & (1 << (i % 8)) != 0)
        .collect();
    let animations = input.count()?;
    limit("animations", animations, MAX_ANIMATIONS)?;
    let tile_animations = input.list(animations, 8, |r| {
        let base_region = r.word()?;
        let count = r.count()?;
        limit("animation frames", count, MAX_TILE_ANIM_FRAMES)?;
        let frames = r.list(count, 8, |r| Ok((r.word()?, r.word()?)))?;
        Ok(ImportedTileAnimation2d {
            base_region,
            frames,
        })
    })?;
    let groups = input.count()?;
    limit("object layers", groups, MAX_LAYERS)?;
    let object_layers = input.list(groups, 21, Reader::object_layer)?;
    if !input.bytes.is_empty() {
        return Err(Invalid("trailing payload"));
    }
    let map = ImportedTiledMap {
        tile_origin,
        grid,
        tile_pixel_size,
        tilesets,
        visual_layers,
        solid,
        object_layers,
        tile_animations,
    };
    validate::map(&map)?;
    Ok((map, input.used))
}

pub(super) struct Reader<'a> {
    bytes: &'a [u8],
    budget: Budget,
    used: usize,
    max_bytes: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        self.bytes.split_off(..n).ok_or(Truncated)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| Truncated)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    fn boolean(&mut self) -> Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Invalid("boolean tag")),
        }
    }

    fn word(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn count(&mut self) -> Result<usize> {
        Ok(self.word()? as usize)
    }

    fn pair(&mut self) -> Result<[u32; 2]> {
        Ok([self.word()?, self.word()?])
    }

    fn point(&mut self) -> Result<[f32; 2]> {
        Ok(self.pair()?.map(f32::from_bits))
    }

    fn string(&mut self) -> Result<String> {
        let len = self.count()?;
        self.text(len)
    }

    fn text(&mut self, len: usize) -> Result<String> {
        self.budget.string(len)?;
        self.charge::<u8>(len)?;
        std::str::from_utf8(self.take(len)?)
            .map(str::to_owned)
            .map_err(|_| Invalid("string is not UTF-8"))
    }

    // Even an in-budget count must fit in the remaining input before reserving.
    fn list<T>(
        &mut self,
        count: usize,
        min_bytes: usize,
        mut read: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        if count > self.bytes.len() / min_bytes {
            return Err(Truncated);
        }
        self.charge::<T>(count)?;
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(read(self)?);
        }
        Ok(values)
    }

    fn visual_layer(&mut self, area: usize, width: usize) -> Result<ImportedTiledVisualLayer2d> {
        let name = self.string()?;
        let offset_px = self.point()?;
        let parallax = self.point()?;
        let data = self.take(area * width)?;
        self.charge::<Option<u32>>(area)?;
        self.charge::<TileFlip2d>(area)?;
        let mut cells = Vec::with_capacity(area);
        let mut flips = Vec::with_capacity(area);
        let mut push = |code: u32| {
            let (cell, flip) = unpack_cell(code);
            cells.push(cell);
            flips.push(flip);
        };
        match width {
            1 => {
                for &code in data {
                    push(u32::from(code));
                }
            }
            2 => {
                for &bytes in data.as_chunks::<2>().0 {
                    push(u32::from(u16::from_le_bytes(bytes)));
                }
            }
            _ => {
                for &bytes in data.as_chunks::<4>().0 {
                    push(u32::from_le_bytes(bytes));
                }
            }
        }
        Ok(ImportedTiledVisualLayer2d {
            name,
            cells,
            flips,
            offset_px,
            parallax,
        })
    }

    fn object_layer(&mut self) -> Result<ImportedTiledObjectLayer2d> {
        let name = self.string()?;
        let visual_layers_before = self.count()?;
        let visible = self.boolean()?;
        let parallax = self.point()?;
        let count = self.count()?;
        self.budget.objects(count)?;
        let objects = self.list(count, 30, Self::object)?;
        let mut layer = ImportedTiledObjectLayer2d::new(name, objects);
        layer.visual_layers_before = visual_layers_before;
        layer.visible = visible;
        layer.parallax = parallax;
        Ok(layer)
    }

    fn object(&mut self) -> Result<ImportedTiledObject2d> {
        let name = self.string()?;
        let class = self.string()?;
        let visible = self.boolean()?;
        let position = self.point()?;
        let size = self.point()?;
        let shape = match self.byte()? {
            0 => Shape::Point,
            1 => Shape::Rect,
            2 => Shape::Ellipse,
            tag @ (3 | 4) => {
                let count = self.count()?;
                let max = if tag == 3 {
                    MAX_POLYGON_POINTS
                } else {
                    MAX_POLYLINE_POINTS
                };
                limit("path points", count, max)?;
                let points_px = self.list(count, 8, Self::point)?;
                if tag == 3 {
                    Shape::Polygon { points_px }
                } else {
                    Shape::Polyline { points_px }
                }
            }
            5 => {
                let word = self.word()?;
                if word & HEX_ROTATION != 0 {
                    return Err(Invalid("reserved object flag"));
                }
                Shape::Tile {
                    gid: word & GID_MASK,
                    flip: TileFlip2d::from_tiled_gid_flags(word),
                    region_index: self.word()?,
                    alignment: *ALIGNMENTS
                        .get(self.byte()? as usize)
                        .ok_or(Invalid("tile alignment"))?,
                    draw_offset_px: self.point()?,
                    draw_size_px: self.point()?,
                }
            }
            _ => return Err(Invalid("object shape")),
        };
        let count = self.count()?;
        self.budget.properties(count)?;
        let properties = self.list(count, 5, |r| {
            let key = r.string()?;
            let value = match r.byte()? {
                0 => Property::Bool(false),
                1 => Property::Bool(true),
                2 => Property::String(r.string()?),
                3 => Property::Number(f64::from_le_bytes(r.array()?)),
                _ => return Err(Invalid("property type")),
            };
            Ok((key, value))
        })?;
        let mut object =
            ImportedTiledObject2d::new(name, class, position, size, properties).with_shape(shape);
        object.visible = visible;
        Ok(object)
    }
}
