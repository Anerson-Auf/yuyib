use std::collections::BTreeMap;

use yuyib_2d::{Texture, TextureHandle};
use yuyib_assets::Assets;
use yuyib_game_2d::{TileLevel2d, TileLevelError2d, TileLevels2d, TileMap2d, TileNavGrid2d};

use super::{
    LdtkWorldPack, MAX_LOADED_CELLS, MAX_LOADED_LEVELS, MAX_LOADED_MAP_BYTES, MapCookError, Result,
    WorldError, check_name, limit,
};
use crate::{ImportedTiledMap, ImportedTiledObjectLayer2d};

/// Точка возврата, независимая от положения этажа и масштаба следующей привязки.
#[derive(Clone, Debug, PartialEq)]
pub struct LdtkLevelPoint2d {
    /// Постоянный ID уровня LDtk.
    pub iid: String,
    /// Положение относительно начала этажа в пикселях LDtk.
    pub local_px: [f32; 2],
}

/// Слои этажа, которые не помещаются в единственную сетку TileLevel2d.
#[derive(Debug)]
pub struct LdtkLevelLayers2d {
    /// Длина стороны клетки LDtk в пикселях.
    pub tile_px: u32,
    tile_size: [f32; 2],
    /// Имена всех визуальных слоёв в порядке отрисовки.
    pub names: Vec<String>,
    /// Остальные визуальные слои в мировых координатах с исходным номером layer.
    pub additional: Vec<TileMap2d>,
    /// Объекты в локальных пикселях уровня.
    pub objects: Vec<ImportedTiledObjectLayer2d>,
}

/// Набор загруженных этажей. Смена активного этажа не читает пакет повторно.
#[derive(Debug)]
pub struct LoadedLdtkLevels2d {
    /// Первая сетка без смещения и маска столкновений каждого выбранного этажа.
    pub levels: TileLevels2d,
    layers: BTreeMap<String, LdtkLevelLayers2d>,
    visual_cells: usize,
}

impl LoadedLdtkLevels2d {
    pub(super) fn empty(visual_cells: usize) -> Self {
        Self {
            levels: TileLevels2d::default(),
            layers: BTreeMap::new(),
            visual_cells,
        }
    }

    pub(super) fn insert(
        &mut self,
        level: &crate::LdtkLevelPlacement2d,
        origin_px: [i32; 2],
        map: ImportedTiledMap,
        bindings: &[(&str, TextureHandle)],
        units_per_pixel: [f32; 2],
    ) -> Result<()> {
        let iid = level.iid.as_str();
        let base = map
            .visual_layers()
            .iter()
            .position(|v| v.offset_px() == [0.; 2])
            .ok_or_else(|| {
                WorldError::Level(
                    iid.to_owned(),
                    MapCookError::Invalid("no layer aligned to collision grid"),
                )
            })?;
        let tile_px = map.tile_pixel_size()[0];
        let tile_size = units_per_pixel.map(|scale| tile_px as f32 * scale);
        let positions = layer_positions(&map, origin_px, units_per_pixel, tile_size)
            .map_err(|error| WorldError::Grid(iid.to_owned(), error))?;
        let mut bound = map
            .bind_textures_with_world_tile_size(bindings, tile_size)
            .map_err(|e| WorldError::Bind(iid.to_owned(), e))?;
        for (visual, position) in bound.tile_maps.iter_mut().zip(positions) {
            visual.position = position;
        }
        self.levels
            .insert(TileLevel2d {
                id: iid.to_owned(),
                name: level.identifier.clone(),
                map: bound.tile_maps.remove(base),
                collision: bound.collision,
            })
            .map_err(|e| WorldError::Grid(iid.to_owned(), e))?;
        self.layers.insert(
            iid.to_owned(),
            LdtkLevelLayers2d {
                tile_px,
                tile_size,
                names: bound.visual_layers,
                additional: bound.tile_maps,
                objects: bound.object_layers,
            },
        );
        Ok(())
    }

    /// Слои по постоянному ID уровня.
    #[must_use]
    pub fn layers(&self, iid: &str) -> Option<&LdtkLevelLayers2d> {
        self.layers.get(iid)
    }

    /// Общее число загруженных ячеек, включая дополнительные визуальные слои.
    #[must_use]
    pub const fn visual_cells(&self) -> usize {
        self.visual_cells
    }

    /// Запоминает мировую точку внутри активного этажа. Правый и нижний края исключены.
    #[must_use]
    pub fn active_point(&self, world: [f32; 2]) -> Option<LdtkLevelPoint2d> {
        let hit = self.levels.active()?.sample(world)?;
        let layers = self.layers(&hit.level.id)?;
        let pixels = [layers.tile_px as f32; 2];
        Some(LdtkLevelPoint2d {
            iid: hit.level.id.clone(),
            local_px: scale_point(hit.local, hit.cell, layers.tile_size, pixels)?,
        })
    }

    /// Выбирает этаж по ID и локальной точке в пикселях LDtk.
    /// Возвращает мировую точку для текущего масштаба.
    ///
    /// # Errors
    /// Для неизвестного этажа и недопустимой точки прежний выбор сохраняется.
    pub fn activate_at_px(&mut self, iid: &str, local_px: [f32; 2]) -> Result<[f32; 2]> {
        let local = self.local_units(iid, local_px)?;
        self.levels
            .activate_at(iid, local)
            .map_err(|e| WorldError::Grid(iid.to_owned(), e))
    }

    /// Восстанавливает мировую точку без смены активного этажа. Подходит
    /// для сохранённых координат после повторной загрузки в потоке.
    ///
    /// # Errors
    /// Неизвестный этаж или точка вне его границ.
    pub fn world_at_px(&self, iid: &str, local_px: [f32; 2]) -> Result<[f32; 2]> {
        let local = self.local_units(iid, local_px)?;
        self.levels
            .get(iid)
            .and_then(|level| level.local_to_world(local))
            .ok_or_else(|| WorldError::Grid(iid.to_owned(), TileLevelError2d::OutOfBounds))
    }

    fn local_units(&self, iid: &str, local_px: [f32; 2]) -> Result<[f32; 2]> {
        check_name(iid)?;
        let layers = self
            .layers(iid)
            .ok_or_else(|| WorldError::UnknownIid(iid.to_owned()))?;
        let level = self
            .levels
            .get(iid)
            .ok_or_else(|| WorldError::UnknownIid(iid.to_owned()))?;
        let outside = || WorldError::Grid(iid.to_owned(), TileLevelError2d::OutOfBounds);
        let mut cell = [0; 2];
        for axis in 0..2 {
            let at = f64::from(local_px[axis]) / f64::from(layers.tile_px);
            if !(0.0..f64::from(level.map.grid()[axis])).contains(&at) {
                return Err(outside());
            }
            cell[axis] = at as u32;
        }
        scale_point(local_px, cell, [layers.tile_px as f32; 2], layers.tile_size)
            .ok_or_else(outside)
    }

    /// Создаёт сетку по текущей маске столкновений, включая правки после загрузки.
    ///
    /// # Errors
    /// Неизвестный этаж или несовместимая сетка.
    pub fn navigation(&self, iid: &str) -> Result<TileNavGrid2d> {
        check_name(iid)?;
        let level = self
            .levels
            .get(iid)
            .ok_or_else(|| WorldError::UnknownIid(iid.to_owned()))?;
        TileNavGrid2d::from_collision(level.map.grid(), &level.collision)
            .map_err(WorldError::Navigation)
    }
}

// Scaling a point just inside an edge may round it into the next tile.
// Keep the original cell, as TileLevel2d does for local/world translation.
fn scale_point(point: [f32; 2], cell: [u32; 2], from: [f32; 2], to: [f32; 2]) -> Option<[f32; 2]> {
    let mut result = [0.; 2];
    for axis in 0..2 {
        let min = cell[axis] as f32 * to[axis];
        let end = (cell[axis] + 1) as f32 * to[axis];
        if !end.is_finite() || min >= end {
            return None;
        }
        let value = f64::from(point[axis]) * f64::from(to[axis]) / f64::from(from[axis]);
        result[axis] = (value as f32).clamp(min, end.next_down());
    }
    Some(result)
}

pub(super) fn binding_items(map: &ImportedTiledMap) -> usize {
    let frames = map
        .tile_animations()
        .iter()
        .map(|a| a.frames.len() + 1)
        .sum::<usize>();
    (map.region_count() + frames) * map.visual_layers().len()
}

pub(super) fn check_binding_items(items: usize) -> Result<()> {
    Ok(limit(
        "loaded regions, animations and frames",
        items,
        1_048_576,
    )?)
}

impl LdtkWorldPack {
    /// Привязывает выбранные этажи в порядке запроса. Масштаб задаётся в единицах
    /// мира на пиксель. Вызывающий код получает весь набор после последней проверки.
    ///
    /// # Errors
    /// Отклоняет неверный выбор, превышение бюджета, отсутствующие текстуры,
    /// неверный масштаб и этажи без визуальной сетки на начале координат коллизий.
    pub fn bind_levels(
        &self,
        iids: &[&str],
        textures: &Assets<Texture>,
        handles: &[(&str, TextureHandle)],
        units_per_pixel: [f32; 2],
    ) -> Result<LoadedLdtkLevels2d> {
        let (selected, cells) = self.selection(iids)?;
        if !units_per_pixel.iter().all(|v| v.is_finite() && *v > 0.) {
            return Err(WorldError::Invalid("invalid pixel scale"));
        }
        limit("texture handles", handles.len(), 256)?;
        let mut by_uri = BTreeMap::new();
        for &(uri, handle) in handles {
            crate::cook::manifest::check_uri(uri)?;
            if by_uri.insert(uri, handle).is_some() {
                return Err(WorldError::Texture(uri.to_owned(), "ambiguous URI"));
            }
        }

        let mut loaded = LoadedLdtkLevels2d::empty(cells);
        let mut bind_items = 0;
        for index in selected {
            let map = self.decode(index)?;
            bind_items += binding_items(&map);
            check_binding_items(bind_items)?;
            let bindings = texture_bindings(&map, textures, &by_uri)?;
            loaded.insert(
                &self.layout().levels[index],
                self.records[index].origin_px,
                map,
                &bindings,
                units_per_pixel,
            )?;
        }
        Ok(loaded)
    }

    fn selection(&self, iids: &[&str]) -> Result<(Vec<usize>, usize)> {
        limit("loaded levels", iids.len(), MAX_LOADED_LEVELS)?;
        if iids.is_empty() {
            return Err(WorldError::Invalid("empty level selection"));
        }
        let mut selected = Vec::with_capacity(iids.len());
        let mut cells = 0;
        let mut bytes = 0;
        for &iid in iids {
            let index = self.require_index(iid)?;
            if selected.contains(&index) {
                return Err(WorldError::DuplicateIid(iid.to_owned()));
            }
            selected.push(index);
            cells += self.records[index].cells;
            bytes += self.records[index].artifact.bytes.len();
        }
        limit("loaded visual cells", cells, MAX_LOADED_CELLS)?;
        limit("loaded map bytes", bytes, MAX_LOADED_MAP_BYTES)?;
        Ok((selected, cells))
    }
}

fn texture_bindings<'a>(
    map: &ImportedTiledMap,
    textures: &Assets<Texture>,
    by_uri: &BTreeMap<&'a str, TextureHandle>,
) -> Result<Vec<(&'a str, TextureHandle)>> {
    let mut bindings = Vec::with_capacity(map.tilesets().len());
    for atlas in map.tilesets() {
        let uri = atlas.image_uri();
        let (&name, &handle) = by_uri
            .get_key_value(uri)
            .ok_or_else(|| WorldError::Texture(uri.to_owned(), "missing handle"))?;
        let size = textures
            .get(handle)
            .ok_or_else(|| WorldError::Texture(uri.to_owned(), "stale or unavailable handle"))?
            .size();
        if [size.width(), size.height()] != atlas.image_pixel_size() {
            return Err(WorldError::Texture(
                uri.to_owned(),
                "texture dimensions differ",
            ));
        }
        bindings.push((name, handle));
    }
    Ok(bindings)
}

fn layer_positions(
    map: &ImportedTiledMap,
    origin: [i32; 2],
    scale: [f32; 2],
    tile_size: [f32; 2],
) -> std::result::Result<Vec<[f32; 2]>, TileLevelError2d> {
    let mut positions = Vec::with_capacity(map.visual_layers().len());
    for layer in map.visual_layers() {
        let mut position = [0.; 2];
        for axis in 0..2 {
            // Sum pixel offsets before rounding. A large negative origin can
            // cancel a positive offset before conversion to world units.
            let px = f64::from(origin[axis]) + f64::from(layer.offset_px()[axis]);
            position[axis] = (px * f64::from(scale[axis])) as f32;
            let mut previous = position[axis];
            for index in 1..=map.grid()[axis] {
                let edge = position[axis] + index as f32 * tile_size[axis];
                if !edge.is_finite() || edge <= previous {
                    return Err(TileLevelError2d::InvalidBounds);
                }
                previous = edge;
            }
        }
        positions.push(position);
    }
    Ok(positions)
}
