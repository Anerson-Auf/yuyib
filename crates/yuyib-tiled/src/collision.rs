use std::{error::Error, fmt};

use crate::{ImportedTiledMap, ImportedTiledVisualLayer2d, bounds};

const MAX_NAME_BYTES: usize = 256;

/// Число клеток в локальной сетке после применения правила.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TiledCollisionStats2d {
    /// Непустые клетки выбранного слоя стен.
    pub wall_cells: usize,
    /// Пустые клетки обязательного пола. Могут пересекаться со стенами.
    pub missing_floor_cells: usize,
    /// Число ранее проходимых клеток, заблокированных этим вызовом.
    pub added_solid_cells: usize,
    /// Все заблокированные клетки, включая коллизии импортёра.
    pub solid_cells: usize,
}

/// Ошибка выбора или проверки слоёв. Исходная маска остаётся неизменной.
#[derive(Clone, Debug, PartialEq)]
pub enum TiledCollisionLayerError {
    /// Пустое имя, управляющий символ или превышение лимита UTF-8.
    InvalidName {
        /// Назначение слоя.
        role: &'static str,
        /// Длина имени в байтах.
        bytes: usize,
    },
    /// Пол и стены ссылаются на один слой.
    SameLayer(String),
    /// В импортированной карте нет видимого слоя с таким именем.
    MissingVisibleLayer(String),
    /// Найдено несколько подходящих визуальных слоёв.
    DuplicateLayer {
        /// Имя из запроса.
        name: String,
        /// Первые два индекса в `visual_layers`, начиная с нуля.
        indices: [usize; 2],
    },
    /// Смещение относительно локальной сетки после импорта.
    Offset {
        /// Имя слоя в карте.
        layer: String,
        /// Смещение в пикселях.
        offset_px: [f32; 2],
    },
    /// Слой движется относительно сетки при перемещении камеры.
    Parallax {
        /// Имя слоя в карте.
        layer: String,
        /// Факторы по осям X и Y.
        factors: [f32; 2],
    },
    /// Карта превышает пределы обработки.
    Limit {
        /// Имя ресурса.
        field: &'static str,
        /// Фактическое значение.
        actual: usize,
        /// Верхняя граница включительно.
        limit: usize,
    },
    /// Пустой атлас, разрыв нумерации или переполнение счётчика регионов.
    InvalidTileset(usize),
    /// Ошибка ссылки на регион или флаги отражения на пустой клетке.
    InvalidCell {
        /// Имя слоя в карте.
        layer: String,
        /// Координаты тайла в исходной карте с учётом начала окна.
        tile: [i32; 2],
        /// Индекс региона. `None` означает флаги на пустой клетке.
        region: Option<u32>,
        /// Число доступных регионов.
        regions: usize,
    },
}

impl fmt::Display for TiledCollisionLayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName { role, bytes } => write!(
                f,
                "{role} needs a nonblank layer name without control characters ({bytes} bytes, limit {MAX_NAME_BYTES})"
            ),
            Self::SameLayer(name) => {
                write!(f, "wall and floor must be different layers, got {name:?}")
            }
            Self::MissingVisibleLayer(name) => {
                write!(f, "no visible tile layer {name:?} (missing or hidden)")
            }
            Self::DuplicateLayer { name, indices } => write!(
                f,
                "ambiguous tile layer {name:?} at visual indices {indices:?}"
            ),
            Self::Offset { layer, offset_px } => write!(
                f,
                "layer {layer:?} has pixel offset {offset_px:?}, expected zero"
            ),
            Self::Parallax { layer, factors } => write!(
                f,
                "layer {layer:?} has parallax {factors:?}, expected [1, 1]"
            ),
            Self::Limit {
                field,
                actual,
                limit,
            } => write!(f, "collision {field} {actual} exceeds limit {limit}"),
            Self::InvalidTileset(index) => write!(
                f,
                "tileset {index} has an empty, non-contiguous or overflowing region range"
            ),
            Self::InvalidCell {
                layer,
                tile,
                region: Some(id),
                regions,
            } => write!(
                f,
                "layer {layer:?} at tile {tile:?} references region {id} outside 0..{regions}"
            ),
            Self::InvalidCell {
                layer,
                tile,
                region: None,
                ..
            } => write!(
                f,
                "layer {layer:?} at tile {tile:?} has flip flags on an empty cell"
            ),
        }
    }
}

impl Error for TiledCollisionLayerError {}

type Failure = TiledCollisionLayerError;

impl ImportedTiledMap {
    #[doc = include_str!("collision/README.md")]
    pub fn apply_collision_layers(
        &mut self,
        walls: &str,
        required_floor: Option<&str>,
    ) -> Result<TiledCollisionStats2d, TiledCollisionLayerError> {
        check_name("walls", walls)?;
        if let Some(floor) = required_floor {
            check_name("floor", floor)?;
            if walls.eq_ignore_ascii_case(floor) {
                return Err(Failure::SameLayer(walls.to_owned()));
            }
        }
        check_limits(self.visual_layers.len(), self.solid.len())?;
        let walls = unique_layer(&self.visual_layers, walls)?;
        let floor = required_floor
            .map(|name| unique_layer(&self.visual_layers, name))
            .transpose()?;

        // Public assembly and retargeting can supply arbitrary region indices.
        // Validate both layers before the first write, without a second mask.
        let mut regions = 0;
        for (i, atlas) in self.tilesets.iter().enumerate() {
            if atlas.region_base() as usize != regions || atlas.region_origins().is_empty() {
                return Err(Failure::InvalidTileset(i));
            }
            regions = regions
                .checked_add(atlas.region_origins().len())
                .ok_or(Failure::InvalidTileset(i))?;
        }
        for layer in [Some(walls), floor].into_iter().flatten() {
            validate_cells(layer, self.grid[0], self.tile_origin, regions)?;
        }

        let mut stats = TiledCollisionStats2d::default();
        for (index, solid) in self.solid.iter_mut().enumerate() {
            let wall = walls.cells[index].is_some();
            let gap = floor.is_some_and(|layer| layer.cells[index].is_none());
            stats.wall_cells += usize::from(wall);
            stats.missing_floor_cells += usize::from(gap);
            stats.added_solid_cells += usize::from(!*solid && (wall || gap));
            *solid |= wall || gap;
            stats.solid_cells += usize::from(*solid);
        }
        Ok(stats)
    }
}

fn check_limits(visual_layers: usize, cells: usize) -> Result<(), Failure> {
    for (field, actual, limit) in [
        ("visual layers", visual_layers, bounds::MAX_LAYERS),
        ("cells", cells, bounds::MAX_CELLS),
    ] {
        if actual > limit {
            return Err(Failure::Limit {
                field,
                actual,
                limit,
            });
        }
    }
    Ok(())
}

fn check_name(role: &'static str, name: &str) -> Result<(), Failure> {
    if name.len() > MAX_NAME_BYTES || name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err(Failure::InvalidName {
            role,
            bytes: name.len(),
        });
    }
    Ok(())
}

fn unique_layer<'a>(
    layers: &'a [ImportedTiledVisualLayer2d],
    name: &str,
) -> Result<&'a ImportedTiledVisualLayer2d, Failure> {
    let mut found = layers
        .iter()
        .enumerate()
        .filter(|(_, l)| l.name.eq_ignore_ascii_case(name));
    let (first, layer) = found
        .next()
        .ok_or_else(|| Failure::MissingVisibleLayer(name.to_owned()))?;
    if let Some((second, _)) = found.next() {
        return Err(Failure::DuplicateLayer {
            name: name.to_owned(),
            indices: [first, second],
        });
    }
    if !matches!(layer.offset_px, [0.0, 0.0]) {
        return Err(Failure::Offset {
            layer: layer.name.clone(),
            offset_px: layer.offset_px,
        });
    }
    if !matches!(layer.parallax, [1.0, 1.0]) {
        return Err(Failure::Parallax {
            layer: layer.name.clone(),
            factors: layer.parallax,
        });
    }
    Ok(layer)
}

fn validate_cells(
    layer: &ImportedTiledVisualLayer2d,
    width: u32,
    origin: [i32; 2],
    regions: usize,
) -> Result<(), Failure> {
    for (i, (&cell, flip)) in (0_u32..).zip(layer.cells.iter().zip(&layer.flips)) {
        if cell.map_or(flip.is_any(), |id| id as usize >= regions) {
            // The checked window fits signed coordinates, including its last cell.
            let tile = [
                origin[0].saturating_add_unsigned(i % width),
                origin[1].saturating_add_unsigned(i / width),
            ];
            return Err(Failure::InvalidCell {
                layer: layer.name.clone(),
                tile,
                region: cell,
                regions,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_limit_is_inclusive_even_for_manually_assembled_maps() {
        let limit = bounds::MAX_CELLS;
        assert_eq!(check_limits(bounds::MAX_LAYERS, limit), Ok(()));
        for actual in [limit + 1, usize::MAX] {
            assert_eq!(
                check_limits(1, actual),
                Err(Failure::Limit {
                    field: "cells",
                    actual,
                    limit
                })
            );
        }
    }
}
