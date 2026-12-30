//! Выбор загруженных уровней по ID и координатам в мире.

use std::sync::Arc;

use crate::{TileCollision2d, TileFlip2d, TileMap2d, TileStamp2d};

mod edit;
mod save;
pub use edit::{TileCellChange2d, TileChanges2d, TileEdit2d, TileEditError2d, TileEditLimits2d};
pub use save::{TileSaveError2d, TileSaveLimits2d};

#[cfg(test)]
mod tests;

/// Карта и маска столкновений одной сетки из
/// [`TileMapComposer2d::build`](crate::TileMapComposer2d::build).
#[derive(Clone, Debug)]
pub struct TileLevel2d {
    /// Стабильный ID с учётом регистра, например `iid` уровня LDtk.
    pub id: String,
    /// Название для показа. Может повторяться.
    pub name: String,
    /// Карта задаёт начало координат, размер клеток и видимость.
    pub map: TileMap2d,
    /// Признаки столкновений, в том числе у пустых клеток.
    pub collision: TileCollision2d,
}

/// Результат запроса к видимому уровню без копирования карты.
#[derive(Clone, Copy, Debug)]
pub struct TileLevelHit2d<'a> {
    /// Уровень, в который попала точка.
    pub level: &'a TileLevel2d,
    /// Смещение от начала карты в единицах мира.
    pub local: [f32; 2],
    /// Столбец и строка с отсчётом от нуля.
    pub cell: [u32; 2],
    /// Исходный индекс в атласе и признак столкновения.
    pub stamp: TileStamp2d,
}

impl TileLevel2d {
    fn project(
        &self,
        point: [f32; 2],
        from: [f32; 2],
        to: [f32; 2],
    ) -> Option<([f32; 2], [u32; 2])> {
        let mut cell = [0; 2];
        let mut result = [0.0; 2];
        for i in 0..2 {
            let edge = |n| self.map.edge(i, from[i], n);
            if !(from[i]..edge(self.map.grid[i])).contains(&point[i]) {
                return None;
            }
            cell[i] = self.map.partition_axis(i, |n| edge(n + 1) <= point[i]);
            // Сложение со смещением может округлить точку до соседней клетки.
            let min = self.map.edge(i, to[i], cell[i]);
            let max = self.map.edge(i, to[i], cell[i] + 1);
            if !max.is_finite() || min >= max {
                return None;
            }
            result[i] = (point[i] - from[i] + to[i]).clamp(min, max.next_down());
        }
        Some((result, cell))
    }

    /// Координаты внутри карты, в том числе скрытой. Левая и верхняя границы
    /// входят в карту. На правой, нижней и за пределами карты возвращает `None`.
    #[must_use]
    pub fn world_to_local(&self, world: [f32; 2]) -> Option<[f32; 2]> {
        self.project(world, self.map.position, [0.0; 2])
            .map(|(local, _)| local)
    }

    /// Переводит локальную точку в мировые координаты с сохранением клетки.
    /// Для точки вне карты возвращает `None` независимо от видимости.
    #[must_use]
    pub fn local_to_world(&self, local: [f32; 2]) -> Option<[f32; 2]> {
        self.project(local, [0.0; 2], self.map.position)
            .map(|(world, _)| world)
    }

    fn index_of(&self, [x, y]: [u32; 2]) -> Option<usize> {
        let [width, height] = self.map.grid;
        if x >= width || y >= height {
            return None;
        }
        usize::try_from(u64::from(y) * u64::from(width) + u64::from(x)).ok()
    }

    /// Читает исходную плитку и маску по столбцу и строке даже у скрытой карты.
    #[must_use]
    pub fn cell(&self, cell: [u32; 2]) -> Option<TileStamp2d> {
        let index = self.index_of(cell)?;
        Some(TileStamp2d {
            tile: *self.map.tiles.get(index)?,
            solid: *self.collision.solid().get(index)?,
        })
    }

    /// Ориентация клетки, включая пустые клетки и скрытые уровни.
    #[must_use]
    pub fn flip(&self, cell: [u32; 2]) -> Option<TileFlip2d> {
        self.map.flips.get(self.index_of(cell)?).copied()
    }

    fn state(&self, index: usize) -> Cell {
        Cell {
            stamp: TileStamp2d {
                tile: self.map.tiles[index],
                solid: self.collision.solid[index],
            },
            flip: self.map.flips[index],
        }
    }

    /// Возвращает данные клетки по мировой точке. Скрытый уровень даёт `None`.
    #[must_use]
    pub fn sample(&self, world: [f32; 2]) -> Option<TileLevelHit2d<'_>> {
        if !self.map.visible {
            return None;
        }
        let (local, cell) = self.project(world, self.map.position, [0.0; 2])?;
        Some(TileLevelHit2d {
            level: self,
            local,
            cell,
            stamp: self.cell(cell)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Cell {
    stamp: TileStamp2d,
    flip: TileFlip2d,
}

#[derive(Clone, Copy, Debug)]
struct Change {
    cell: [u32; 2],
    before: Cell,
    after: Cell,
}

#[derive(Debug)]
struct LoadedLevel {
    // Даже копии одной сетки в разных наборах получают разные регистрации.
    registration: Arc<str>,
    level: TileLevel2d,
    history: edit::History,
    last_changes: Option<TileChanges2d>,
    base: Option<save::Baseline>,
}

/// Набор загруженных карт с независимой историей правок.
/// В ECS отрисовка и коллизии читают активный уровень прямо из компонента.
/// Он имеет приоритет над отдельной картой на той же сущности даже без выбора.
/// Для больших карт добавьте [`crate::TileQueryCache2d`] на ту же сущность.
/// Для продолжения после перезапуска создайте набор через [`Self::with_saves`].
///
/// ```
/// # use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
/// # use yuyib_assets::Assets;
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let mut textures = Assets::new();
/// # let size = TextureSize::new(16, 16)?;
/// # let texture = textures.insert(Texture::new(size));
/// # let region = TextureRegion::new(texture, size, PixelPoint::default(), size)?;
/// use yuyib_game_2d::{TileLevel2d, TileLevels2d, TileMapComposer2d};
///
/// let mut levels = TileLevels2d::default();
/// for (id, x) in [("west", -32.0), ("east", 0.0)] {
///     let (map, collision) = TileMapComposer2d::new([4, 2], [16.0; 2], vec![region])?
///         .fill(Some(0))
///         .build()?;
///     levels.insert(TileLevel2d {
///         id: id.into(), name: "Зал".into(), map: map.with_position([x, 0.0]), collision,
///     })?;
/// }
/// let world = levels.activate_at("west", [40.0, 8.0])?;
/// assert_eq!(world, [8.0, 8.0]);
/// assert_eq!(levels.visible_at(world).count(), 2);
/// let hit = levels.active().and_then(|level| level.sample(world)).unwrap();
/// assert_eq!(hit.cell, [2, 0]);
/// levels.activate("east")?;
/// assert_eq!(levels.active().unwrap().sample(world).unwrap().cell, [0, 0]);
/// # Ok(())
/// # }
/// ```
#[derive(bevy_ecs::prelude::Component, Default, Debug)]
pub struct TileLevels2d {
    levels: Vec<LoadedLevel>,
    active: Option<usize>,
    limits: TileEditLimits2d,
    saves: Option<save::Policy>,
}

impl TileLevels2d {
    /// Добавляет уровень без копирования сеток и смены активного уровня.
    ///
    /// # Errors
    ///
    /// Отклоняет пустой или повторный ID, неверные границы, разное число клеток
    /// и превышение бюджета исходных карт при включённых сохранениях.
    pub fn insert(&mut self, level: TileLevel2d) -> Result<(), TileLevelError2d> {
        if level.id.trim().is_empty() {
            return Err(TileLevelError2d::EmptyId);
        }
        if self.get(&level.id).is_some() {
            return Err(TileLevelError2d::DuplicateId);
        }
        if level.map.tiles.len() != level.collision.solid().len() {
            return Err(TileLevelError2d::CollisionSize);
        }
        if let Some(policy) = &self.saves {
            policy
                .check_source(&level, &self.levels)
                .map_err(TileLevelError2d::Save)?;
        }
        for (i, origin) in level.map.position.into_iter().enumerate() {
            let mut previous = origin;
            for edge in 1..=level.map.grid[i] {
                let end = level.map.edge(i, origin, edge);
                if !end.is_finite() || end <= previous {
                    return Err(TileLevelError2d::InvalidBounds);
                }
                previous = end;
            }
        }
        self.levels.push(LoadedLevel {
            registration: Arc::from(level.id.as_str()),
            base: self.saves.as_ref().map(|policy| policy.baseline(&level)),
            level,
            history: edit::History::default(),
            last_changes: None,
        });
        Ok(())
    }

    /// Находит уровень по ID, даже если он скрыт.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&TileLevel2d> {
        self.index(id).ok().map(|index| &self.levels[index].level)
    }

    /// Возвращает выбранный уровень за постоянное время.
    #[must_use]
    pub fn active(&self) -> Option<&TileLevel2d> {
        self.active.map(|index| &self.levels[index].level)
    }

    pub(super) fn last_changes(&self) -> Option<&TileChanges2d> {
        self.levels[self.active?].last_changes.as_ref()
    }

    pub(super) fn active_registration(&self) -> Option<&Arc<str>> {
        Some(&self.levels[self.active?].registration)
    }

    pub(super) fn active_map_mut(&mut self) -> Option<&mut TileMap2d> {
        self.active.map(|index| &mut self.levels[index].level.map)
    }

    /// Выбирает видимый уровень. Видимость остальных карт сохраняется.
    ///
    /// # Errors
    ///
    /// Неизвестный или скрытый уровень оставляет прежний выбор.
    pub fn activate(&mut self, id: &str) -> Result<(), TileLevelError2d> {
        self.activate_at(id, [0.0; 2]).map(|_| ())
    }

    /// Выбирает уровень и возвращает мировые координаты локальной точки входа.
    /// Допустимость входа в твёрдую клетку определяет вызывающий код.
    ///
    /// # Errors
    ///
    /// Для неизвестного или скрытого уровня и точки вне карты выбор сохраняется.
    pub fn activate_at(&mut self, id: &str, local: [f32; 2]) -> Result<[f32; 2], TileLevelError2d> {
        let index = self.index(id)?;
        let level = &self.levels[index].level;
        if !level.map.visible {
            return Err(TileLevelError2d::Hidden);
        }
        let world = level
            .local_to_world(local)
            .ok_or(TileLevelError2d::OutOfBounds)?;
        self.active = Some(index);
        Ok(world)
    }

    /// Скрытие активного уровня снимает выбор. Повторный показ его не восстанавливает.
    ///
    /// # Errors
    ///
    /// Для неизвестного ID возвращает [`TileLevelError2d::UnknownId`].
    pub fn set_visible(&mut self, id: &str, visible: bool) -> Result<(), TileLevelError2d> {
        let index = self.index(id)?;
        self.levels[index].level.map.visible = visible;
        if !visible && self.active == Some(index) {
            self.active = None;
        }
        Ok(())
    }

    /// Все видимые уровни в мировой точке, в порядке добавления.
    /// Выбор и порядок отрисовки не меняют порядок обхода.
    pub fn visible_at(&self, world: [f32; 2]) -> impl Iterator<Item = TileLevelHit2d<'_>> {
        self.levels
            .iter()
            .filter_map(move |entry| entry.level.sample(world))
    }

    fn index(&self, id: &str) -> Result<usize, TileLevelError2d> {
        self.levels
            .iter()
            .position(|entry| entry.level.id == id)
            .ok_or(TileLevelError2d::UnknownId)
    }
}

/// Ошибка добавления, выбора или изменения видимости уровня.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileLevelError2d {
    /// При регистрации превышен бюджет исходных данных сохранения.
    Save(TileSaveError2d),
    /// ID пуст или состоит из пробельных символов.
    EmptyId,
    /// Такой ID уже занят.
    DuplicateId,
    /// Уровень с таким ID отсутствует.
    UnknownId,
    /// Число клеток в карте и маске столкновений различается.
    CollisionSize,
    /// Граница клетки не конечна или совпадает с соседней при данном смещении.
    InvalidBounds,
    /// Запрошенный уровень скрыт.
    Hidden,
    /// Точка входа вне выбранного уровня.
    OutOfBounds,
}

impl std::fmt::Display for TileLevelError2d {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Save(error) => return error.fmt(f),
            Self::EmptyId => "tile level ID is empty",
            Self::DuplicateId => "tile level ID is already registered",
            Self::UnknownId => "unknown tile level ID",
            Self::CollisionSize => "tile level collision cell count differs from the map",
            Self::InvalidBounds => "invalid tile level bounds",
            Self::Hidden => "tile level is hidden",
            Self::OutOfBounds => "entry point is outside the tile level",
        })
    }
}

impl std::error::Error for TileLevelError2d {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Save(error) => Some(error),
            _ => None,
        }
    }
}
