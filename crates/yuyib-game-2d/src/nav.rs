//! Grid pathfinding over [`TileCollision2d`] walkability.

use std::{collections::HashMap, error::Error, fmt, sync::Arc};

use crate::{TileChanges2d, TileCollision2d, TileCollisionError, TileLevels2d, TileMapComposer2d};

mod circle;
mod search;
pub use search::{TileNavOutcome2d, TileNavSearch2d, TileNavStats2d};

#[cfg(test)]
mod tests;

const BITS: usize = u64::BITS as usize;

fn pack(cells: &[bool]) -> u64 {
    let mut word = 0;
    for (bit, &solid) in cells.iter().enumerate() {
        word |= u64::from(solid) << bit;
    }
    word
}

/// Снимок проходимости одной сетки и временных препятствий на ней.
/// Для активного этажа вызовите [`Self::from_active`], затем
/// [`Self::sync_active`] после правки, перехода или загрузки сохранения.
#[doc = include_str!("nav/navigation.md")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TileNavGrid2d {
    grid: [u32; 2],
    solid: Vec<u64>,
    version: Arc<()>,
    registration: Option<Arc<str>>,
    limits: TileNavLimits2d,
    obstacles: HashMap<u64, usize>,
    counts: HashMap<usize, usize>,
}

/// Ограничения на один снимок. Бюджет поиска задаётся отдельно при вызове
/// [`TileNavGrid2d::find_path_bounded`], [`TileNavGrid2d::find_nearest_where`]
/// или [`TileNavGrid2d::find_path_for_circle`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileNavLimits2d {
    /// Максимальная площадь карты при построении или смене этажа.
    pub max_cells: usize,
    /// Число одновременно зарегистрированных временных препятствий.
    pub max_obstacles: usize,
}

impl Default for TileNavLimits2d {
    fn default() -> Self {
        Self {
            max_cells: TileMapComposer2d::DEFAULT_MAX_CELLS,
            max_obstacles: 65_536,
        }
    }
}

/// Фактическая работа [`TileNavGrid2d::sync_active`] или [`TileNavGrid2d::apply_changes`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileNavSync2d {
    /// Снимок уже соответствует версии источника.
    Unchanged,
    /// Просмотрены только клетки из одной операции.
    Patched {
        /// Все клетки операции, включая чисто визуальные правки.
        examined: usize,
        /// Записи, в которых изменилась твёрдость.
        updated: usize,
    },
    /// Полное чтение маски при смене карты или пропуске правок.
    Rebuilt {
        /// Сколько клеток прочитано.
        cells: usize,
        /// Сколько временных препятствий снято при смене регистрации.
        cleared_obstacles: usize,
    },
}

/// Ошибка синхронизации, управления препятствиями или запроса на снимке.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileNavUpdateError2d {
    /// В наборе нет активного уровня.
    NoActiveLevel,
    /// Другая регистрация уровня, ID или размеры сетки.
    WrongLevel,
    /// Правка не продолжает версию снимка.
    StaleChanges,
    /// Слишком большая карта.
    CellLimit {
        /// Площадь новой сетки.
        required: usize,
        /// Разрешённое число клеток.
        maximum: usize,
    },
    /// Нельзя добавить ещё один ID препятствия.
    ObstacleLimit {
        /// Разрешённое число препятствий.
        maximum: usize,
    },
    /// Не удалось зарезервировать место под сетку или препятствие.
    Allocation,
    /// Неверные координаты препятствия, начала или цели.
    OutOfBounds,
    /// Радиус круга отрицателен или не является конечным числом.
    InvalidRadius,
    /// Исчерпан бюджет проверок клеток. Безопасность маршрута неизвестна.
    CheckLimit {
        /// Число проверок, доступных в начале вызова с учётом верхней границы.
        maximum: usize,
    },
}

impl fmt::Display for TileNavUpdateError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActiveLevel => f.write_str("no active navigation level"),
            Self::WrongLevel => f.write_str("navigation update belongs to another grid"),
            Self::StaleChanges => f.write_str("navigation updates are out of sequence"),
            Self::CellLimit { required, maximum } => write!(
                f,
                "navigation grid needs {required} cells, limit is {maximum}"
            ),
            Self::ObstacleLimit { maximum } => write!(f, "navigation obstacle limit is {maximum}"),
            Self::Allocation => f.write_str("navigation allocation failed"),
            Self::OutOfBounds => f.write_str("navigation cell outside grid"),
            Self::InvalidRadius => f.write_str("navigation radius must be finite and nonnegative"),
            Self::CheckLimit { maximum } => write!(f, "navigation cell check limit is {maximum}"),
        }
    }
}

impl Error for TileNavUpdateError2d {}

/// Failure building or querying a [`TileNavGrid2d`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileNavError2d {
    /// Grid / solid length rejected by [`TileCollision2d`].
    Collision(TileCollisionError),
    /// Cell coordinate outside the grid.
    OutOfBounds,
}

impl fmt::Display for TileNavError2d {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Collision(error) => write!(formatter, "tile nav: {error}"),
            Self::OutOfBounds => formatter.write_str("tile nav: cell out of bounds"),
        }
    }
}

impl Error for TileNavError2d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Collision(error) => Some(error),
            Self::OutOfBounds => None,
        }
    }
}

impl TileNavGrid2d {
    /// Строит самостоятельный снимок без ограничения размера исходной маски.
    /// При необходимости ограничить размер используйте [`Self::from_active`].
    ///
    /// # Errors
    ///
    /// [`TileNavError2d::Collision`] при несовпадении размеров.
    pub fn from_collision(
        grid: [u32; 2],
        collision: &TileCollision2d,
    ) -> Result<Self, TileNavError2d> {
        TileCollision2d::validate_len(grid, collision.solid.len())
            .map_err(TileNavError2d::Collision)?;
        Ok(Self {
            grid,
            solid: collision.solid().chunks(BITS).map(pack).collect(),
            version: Arc::clone(&collision.cell_version),
            registration: None,
            limits: TileNavLimits2d::default(),
            obstacles: HashMap::new(),
            counts: HashMap::new(),
        })
    }

    /// Строит снимок активного этажа. Повторные запросы используют [`Self::sync_active`].
    ///
    /// # Errors
    ///
    /// Возвращает ошибку при отсутствии активного этажа, превышении бюджета или нехватке памяти.
    pub fn from_active(
        levels: &TileLevels2d,
        limits: TileNavLimits2d,
    ) -> Result<Self, TileNavUpdateError2d> {
        let level = levels.active().ok_or(TileNavUpdateError2d::NoActiveLevel)?;
        let required = level.collision.solid.len();
        if required > limits.max_cells {
            return Err(TileNavUpdateError2d::CellLimit {
                required,
                maximum: limits.max_cells,
            });
        }
        let mut solid = Vec::new();
        solid
            .try_reserve_exact(required.div_ceil(BITS))
            .map_err(|_| TileNavUpdateError2d::Allocation)?;
        solid.extend(level.collision.solid().chunks(BITS).map(pack));
        Ok(Self {
            grid: level.map.grid(),
            solid,
            version: Arc::clone(&level.collision.cell_version),
            registration: levels.active_registration().cloned(),
            limits,
            obstacles: HashMap::new(),
            counts: HashMap::new(),
        })
    }

    /// Размер сетки в клетках.
    #[must_use]
    pub const fn grid(&self) -> [u32; 2] {
        self.grid
    }

    /// ID зарегистрированного этажа. После [`Self::from_collision`] отсутствует
    /// до первой непустой правки или синхронизации.
    #[must_use]
    pub fn level_id(&self) -> Option<&str> {
        self.registration.as_deref()
    }

    /// Проверяет постоянные стены и временные препятствия. Вне карты возвращает `false`.
    #[must_use]
    pub fn is_walkable(&self, cell: [u32; 2]) -> bool {
        self.index(cell).is_some_and(|index| self.open(index))
    }

    fn open(&self, index: usize) -> bool {
        self.solid[index / BITS] & (1 << (index % BITS)) == 0 && !self.counts.contains_key(&index)
    }

    fn index(&self, [x, y]: [u32; 2]) -> Option<usize> {
        if x >= self.grid[0] || y >= self.grid[1] {
            return None;
        }
        Some(y as usize * self.grid[0] as usize + x as usize)
    }

    /// Передавайте результаты `commit`, `undo` и `redo` по порядку.
    /// Повтор последней правки ничего не меняет. Визуальные правки продвигают
    /// версию и не пишут маску. Временные препятствия остаются на месте.
    ///
    /// # Errors
    ///
    /// Чужая карта или разрыв последовательности отвергаются до первой записи.
    pub fn apply_changes(
        &mut self,
        changes: &TileChanges2d,
    ) -> Result<TileNavSync2d, TileNavUpdateError2d> {
        if changes.grid != self.grid
            || changes.registration.as_ref() != changes.level_id
            || self
                .registration
                .as_ref()
                .is_some_and(|id| !Arc::ptr_eq(id, &changes.registration))
        {
            return Err(TileNavUpdateError2d::WrongLevel);
        }
        if Arc::ptr_eq(&self.version, &changes.current) {
            return Ok(TileNavSync2d::Unchanged);
        }
        if !Arc::ptr_eq(&self.version, &changes.previous[1]) {
            return Err(TileNavUpdateError2d::StaleChanges);
        }
        let examined = changes.cells().len();
        if examined == 0 {
            return Ok(TileNavSync2d::Unchanged);
        }
        let mut updated = 0;
        for change in changes.cells() {
            if change.before.solid != change.after.solid {
                // Проверенные размеры и версия соответствуют исходной транзакции.
                let index = self.index(change.cell).expect("validated tile change");
                let bit = 1 << (index % BITS);
                let word = &mut self.solid[index / BITS];
                if change.after.solid {
                    *word |= bit;
                } else {
                    *word &= !bit;
                }
                updated += 1;
            }
        }
        self.version = Arc::clone(&changes.current);
        self.registration = Some(Arc::clone(&changes.registration));
        Ok(TileNavSync2d::Patched { examined, updated })
    }

    /// Синхронизирует снимок с выбранным этажом, включая загрузку сохранения.
    /// После одной операции посещает только её клетки. Если пропущено несколько
    /// операций, повторно читает маску, сохраняя препятствия того же этажа.
    /// При смене регистрации снимает все временные препятствия.
    ///
    /// # Errors
    ///
    /// Если нет активного уровня или превышен бюджет, прежний снимок остаётся
    /// доступным. Для поиска по текущему этажу используйте [`Self::find_path_active`].
    pub fn sync_active(
        &mut self,
        levels: &TileLevels2d,
    ) -> Result<TileNavSync2d, TileNavUpdateError2d> {
        let level = levels.active().ok_or(TileNavUpdateError2d::NoActiveLevel)?;
        let same = self
            .registration
            .as_ref()
            .zip(levels.active_registration())
            .is_some_and(|(previous, current)| Arc::ptr_eq(previous, current));
        if same {
            if Arc::ptr_eq(&self.version, &level.collision.cell_version) {
                return Ok(TileNavSync2d::Unchanged);
            }
            if let Some(changes) = levels.last_changes()
                && Arc::ptr_eq(&changes.current, &level.collision.cell_version)
                && let Ok(update) = self.apply_changes(changes)
            {
                return Ok(update);
            }
            for (word, cells) in self
                .solid
                .iter_mut()
                .zip(level.collision.solid().chunks(BITS))
            {
                *word = pack(cells);
            }
            self.version = Arc::clone(&level.collision.cell_version);
            return Ok(TileNavSync2d::Rebuilt {
                cells: level.collision.solid().len(),
                cleared_obstacles: 0,
            });
        }
        let replacement = Self::from_active(levels, self.limits)?;
        let cleared_obstacles = self.obstacles.len();
        *self = replacement;
        Ok(TileNavSync2d::Rebuilt {
            cells: level.collision.solid().len(),
            cleared_obstacles,
        })
    }

    /// Сначала сверяет активный этаж, затем запускает ограниченный A*.
    ///
    /// # Errors
    ///
    /// При ошибке синхронизации или неверных координатах не ищет путь по старой сетке.
    pub fn find_path_active(
        &mut self,
        levels: &TileLevels2d,
        start: [u32; 2],
        goal: [u32; 2],
        max_nodes: usize,
    ) -> Result<TileNavSearch2d, TileNavUpdateError2d> {
        let level = levels.active().ok_or(TileNavUpdateError2d::NoActiveLevel)?;
        let [width, height] = level.map.grid();
        if [start, goal]
            .iter()
            .any(|&[x, y]| x >= width || y >= height)
        {
            return Err(TileNavUpdateError2d::OutOfBounds);
        }
        self.sync_active(levels)?;
        self.find_path_bounded(start, goal, max_nodes)
            .map_err(|_| TileNavUpdateError2d::OutOfBounds)
    }

    /// Добавляет или перемещает препятствие с идентификатором приложения.
    /// Несколько ID в клетке блокируют её до снятия последнего. Один и тот же
    /// ID можно перемещать и при полном бюджете.
    ///
    /// # Errors
    ///
    /// Выход за сетку, превышение лимита или отказ резервирования оставляют
    /// прежнее положение и все счётчики без изменений.
    pub fn set_obstacle(&mut self, id: u64, cell: [u32; 2]) -> Result<(), TileNavUpdateError2d> {
        let index = self.index(cell).ok_or(TileNavUpdateError2d::OutOfBounds)?;
        let previous = self.obstacles.get(&id).copied();
        if previous == Some(index) {
            return Ok(());
        }
        if previous.is_none() {
            if self.obstacles.len() >= self.limits.max_obstacles {
                return Err(TileNavUpdateError2d::ObstacleLimit {
                    maximum: self.limits.max_obstacles,
                });
            }
            self.obstacles
                .try_reserve(1)
                .map_err(|_| TileNavUpdateError2d::Allocation)?;
        }
        if !self.counts.contains_key(&index) {
            self.counts
                .try_reserve(1)
                .map_err(|_| TileNavUpdateError2d::Allocation)?;
        }
        if let Some(old) = previous {
            self.release(old);
        }
        self.obstacles.insert(id, index);
        *self.counts.entry(index).or_default() += 1;
        Ok(())
    }

    /// Снимает один ID. Возвращает `false`, если такого препятствия уже нет.
    pub fn remove_obstacle(&mut self, id: u64) -> bool {
        let Some(index) = self.obstacles.remove(&id) else {
            return false;
        };
        self.release(index);
        true
    }

    fn release(&mut self, index: usize) {
        let count = self.counts.get_mut(&index).expect("registered obstacle");
        *count -= 1;
        if *count == 0 {
            self.counts.remove(&index);
        }
    }

    /// Сколько временных препятствий занимает клетку. Вне карты возвращает ноль.
    #[must_use]
    pub fn obstacle_count(&self, cell: [u32; 2]) -> usize {
        self.index(cell)
            .and_then(|i| self.counts.get(&i).copied())
            .unwrap_or_default()
    }

    /// Убирает все временные препятствия, сохраняя статические стены.
    pub fn clear_obstacles(&mut self) {
        self.obstacles.clear();
        self.counts.clear();
    }
}
