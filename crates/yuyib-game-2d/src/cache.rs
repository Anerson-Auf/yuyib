//! Индекс занятых клеток. Геометрию, кадры анимации и слои читаем из самой карты.

use std::{fmt, sync::Arc};

use yuyib_ecs::prelude::Component;

use crate::{
    SelectedTiles, TileChanges2d, TileCollision2d, TileMap2d, TileMapComposer2d, TileViewport2d,
};

mod collision;
pub(crate) mod rectangles;
mod retained;
pub(crate) mod shadows;
pub use collision::extract_tile_collisions_in_2d;
pub(super) use collision::{all_collisions, movement_candidates};

#[cfg(test)]
mod tests;

pub(super) const SIDE: u32 = u32::BITS;

/// Ограничения на одну карту. Один блок охватывает 32 × 32 клетки.
/// Нулевой лимит запрещает соответствующую работу.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileCacheLimits2d {
    /// Число клеток при полной перестройке.
    pub max_cells: usize,
    /// Число блоков в памяти, включая неполные блоки по краям.
    pub max_chunks: usize,
    /// Максимальная площадь запроса в блоках, включая пустые.
    pub max_query_chunks: usize,
}

impl Default for TileCacheLimits2d {
    fn default() -> Self {
        Self {
            max_cells: TileMapComposer2d::DEFAULT_MAX_CELLS,
            max_chunks: 65_536,
            max_query_chunks: 16_384,
        }
    }
}

/// Накопленные счётчики работы одного [`TileQueryCache2d`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TileCacheStats2d {
    /// Успешные полные построения.
    pub rebuilds: u64,
    /// Клетки, прочитанные при полных построениях.
    pub indexed_cells: u64,
    /// Клетки, обновлённые через [`TileChanges2d`].
    pub patched_cells: u64,
    /// Проверенные блоки, включая пустые.
    pub visited_chunks: u64,
    /// Занятые клетки внутри диапазона, переданные на извлечение.
    pub visited_cells: u64,
}

/// Причина отказа при построении, правке или запросе индекса.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileCacheError2d {
    /// Размер маски столкновений отличается от размера карты.
    CollisionSize,
    /// Неконечные границы или пустая область запроса.
    InvalidBounds,
    /// Площадь карты превышает бюджет построения.
    CellLimit {
        /// Число клеток в карте.
        required: usize,
        /// Разрешённое число клеток.
        maximum: usize,
    },
    /// Число блоков превышает бюджет хранения.
    ChunkLimit {
        /// Число блоков в карте.
        required: usize,
        /// Разрешённое число блоков.
        maximum: usize,
    },
    /// Превышен бюджет обхода за один запрос к карте.
    QueryLimit {
        /// Число блоков в пересечении с картой.
        required: usize,
        /// Разрешённое число блоков.
        maximum: usize,
    },
    /// Не удалось зарезервировать память под блоки.
    Allocation,
    /// Пропущен шаг, заменена карта или правка относится к другой сетке.
    StaleChanges,
}

impl fmt::Display for TileCacheError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CollisionSize => f.write_str("tile cache mask length differs from the map"),
            Self::InvalidBounds => f.write_str("invalid tile cache bounds"),
            Self::CellLimit { required, maximum } => {
                write!(f, "tile cache needs {required} cells, limit is {maximum}")
            }
            Self::ChunkLimit { required, maximum } => {
                write!(f, "tile cache needs {required} chunks, limit is {maximum}")
            }
            Self::QueryLimit { required, maximum } => {
                write!(f, "tile query covers {required} chunks, limit is {maximum}")
            }
            Self::Allocation => f.write_str("tile cache allocation failed"),
            Self::StaleChanges => f.write_str("tile changes do not follow the indexed grid"),
        }
    }
}

impl std::error::Error for TileCacheError2d {}

pub(super) fn validate_region(region: TileViewport2d) -> Result<(), TileCacheError2d> {
    for i in 0..2 {
        let start = region.origin[i];
        let end = start + region.size[i];
        if !start.is_finite() || !end.is_finite() || region.size[i] <= 0.0 {
            return Err(TileCacheError2d::InvalidBounds);
        }
    }
    Ok(())
}

pub(super) fn validate_map(map: &TileMap2d, origin: [f32; 2]) -> Result<(), TileCacheError2d> {
    for (axis, start) in origin.into_iter().enumerate() {
        let last = map.edge(axis, start, map.grid[axis] - 1);
        let half = map.tile_size[axis] * 0.5;
        if !start.is_finite()
            || !map.edge(axis, start, map.grid[axis]).is_finite()
            || !(last + map.tile_size[axis]).is_finite()
            || !(last + half + half).is_finite()
            || half == 0.0
        {
            return Err(TileCacheError2d::InvalidBounds);
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default)]
struct Mask {
    rows: u32,
    columns: [u32; SIDE as usize],
}

impl Mask {
    fn set(&mut self, x: u32, y: u32, occupied: bool) {
        let row = &mut self.columns[y as usize];
        if occupied {
            *row |= 1 << x;
            self.rows |= 1 << y;
        } else {
            *row &= !(1 << x);
            if *row == 0 {
                self.rows &= !(1 << y);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Chunk {
    visual: Mask,
    solid: Mask,
}

impl Chunk {
    #[cfg(feature = "rapier2d")]
    pub(super) const fn solid_rows(&self) -> &[u32; SIDE as usize] {
        &self.solid.columns
    }

    fn set(&mut self, [x, y]: [u32; 2], visual: bool, solid: bool) {
        self.visual.set(x % SIDE, y % SIDE, visual);
        self.solid.set(x % SIDE, y % SIDE, solid);
    }
}

#[derive(Clone, Copy)]
pub(super) enum Cells {
    Visual,
    Solid,
}

impl Cells {
    const fn mask(self, chunk: &Chunk) -> &Mask {
        match self {
            Self::Visual => &chunk.visual,
            Self::Solid => &chunk.solid,
        }
    }
}

#[derive(Debug)]
struct Versions {
    tiles: Arc<()>,
    solid: Option<Arc<()>>,
    registration: Option<Arc<str>>,
}

impl Versions {
    fn matches(&self, tiles: &Arc<()>, solid: Option<&Arc<()>>) -> bool {
        Arc::ptr_eq(&self.tiles, tiles)
            && match (&self.solid, solid) {
                (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                (None, None) => true,
                _ => false,
            }
    }
}

/// Добавьте компонент к сущности с [`TileMap2d`] или [`crate::TileLevels2d`].
/// [`crate::Game2dScene`], [`crate::extract_tiles_chunked_2d`] и
/// [`crate::resolve_kinematic_tilemap_aabb_2d`] используют один индекс.
/// У движения лимит коллайдеров учитывает кандидатов вдоль пути, включая
/// начальное положение и зазор до стены. Отрисовка учитывает параллакс,
/// столкновения всегда используют исходные координаты карты.
///
/// Первый запрос строит индекс. Для загрузки до кадра вызовите
/// [`Self::rebuild`]. Одну правку активного уровня следующий запрос подхватит
/// сам. Для нескольких правок подряд передавайте каждую в [`Self::apply_changes`].
/// При пропуске правок или смене карты следующий запрос заново читает обе сетки.
/// Для частых переходов между этажами используйте [`Self::retaining`].
/// Индекс не хранит текстуры, спрайты или копию истории.
/// Для [`crate::Game2dScene::render_lit`] он по запросу собирает стены из масок
/// столкновений. Лимиты и порядок обновления описаны в [`crate::LitSceneSnapshot2d`].
///
/// По умолчанию до 16 777 216 клеток и 65 536 блоков на карту, до 16 384
/// блоков на запрос. Бюджеты вывода задаёт вызывающий код.
///
/// ```
/// # use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
/// # use yuyib_assets::Assets;
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let mut textures = Assets::new();
/// # let size = TextureSize::new(8, 8)?;
/// # let handle = textures.insert(Texture::new(size));
/// # let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
/// use yuyib_ecs::prelude::World;
/// use yuyib_game_2d::{
///     TileCollisionLimits, TileMapComposer2d, TileQueryCache2d, TileStamp2d,
///     TileViewport2d, extract_tile_collisions_in_2d,
/// };
///
/// let (map, collision) = TileMapComposer2d::new([128, 64], [8.0; 2], vec![region])?
///     .stamp([63, 31, 2, 1], |_, _| Some(TileStamp2d::filled(0, true)))?
///     .build()?;
/// let mut world = World::new();
/// let id = world.spawn((
///     map.with_position([-512.0, -256.0]), collision, TileQueryCache2d::default(),
/// )).id();
/// let area = TileViewport2d::new([-8.0, -8.0], [8.0; 2])?;
/// let hits = extract_tile_collisions_in_2d(&mut world, area, TileCollisionLimits::default())?;
/// assert_eq!(hits.len(), 1);
/// assert_eq!((hits[0].entity, hits[0].column, hits[0].row), (id, 63, 31));
/// # Ok(())
/// # }
/// ```
#[derive(Component, Debug, Default)]
pub struct TileQueryCache2d {
    limits: TileCacheLimits2d,
    stats: TileCacheStats2d,
    versions: Option<Versions>,
    columns: usize,
    chunks: Vec<Chunk>,
    shadows: shadows::ShadowCache,
    retained: retained::Retained,
}

impl TileQueryCache2d {
    /// Создаёт пустой индекс с заданными ограничениями.
    #[must_use]
    pub fn new(limits: TileCacheLimits2d) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    /// Ограничения на карту и запрос.
    #[must_use]
    pub const fn limits(&self) -> TileCacheLimits2d {
        self.limits
    }

    /// Счётчики с момента создания компонента.
    #[must_use]
    pub const fn stats(&self) -> TileCacheStats2d {
        self.stats
    }

    /// Строит новый индекс одной карты. Без маски индексирует только плитки.
    ///
    /// # Errors
    ///
    /// При неверной геометрии, размере маски, нехватке памяти или превышении лимита
    /// прежний индекс остаётся целым.
    pub fn rebuild(
        &mut self,
        map: &TileMap2d,
        collision: Option<&TileCollision2d>,
    ) -> Result<(), TileCacheError2d> {
        self.build(map, collision, None)
    }

    fn build(
        &mut self,
        map: &TileMap2d,
        collision: Option<&TileCollision2d>,
        registration: Option<&Arc<str>>,
    ) -> Result<(), TileCacheError2d> {
        validate_map(map, map.position)?;
        if map.tiles.len() > self.limits.max_cells {
            return Err(TileCacheError2d::CellLimit {
                required: map.tiles.len(),
                maximum: self.limits.max_cells,
            });
        }
        if collision.is_some_and(|mask| mask.solid.len() != map.tiles.len()) {
            return Err(TileCacheError2d::CollisionSize);
        }
        let [columns, rows] = map.grid.map(|n| n.div_ceil(SIDE) as usize);
        // Блоков не больше, чем клеток в проверенной сетке.
        let count = columns * rows;
        if count > self.limits.max_chunks {
            return Err(TileCacheError2d::ChunkLimit {
                required: count,
                maximum: self.limits.max_chunks,
            });
        }
        let mut chunks = Vec::new();
        chunks
            .try_reserve_exact(count)
            .map_err(|_| TileCacheError2d::Allocation)?;
        chunks.resize(count, Chunk::default());
        let mut index = 0;
        for y in 0..map.grid[1] {
            let base = (y / SIDE) as usize * columns;
            for x in 0..map.grid[0] {
                let visual = map.tiles[index].is_some();
                let solid = collision.is_some_and(|mask| mask.solid[index]);
                if visual || solid {
                    chunks[base + (x / SIDE) as usize].set([x, y], visual, solid);
                }
                index += 1;
            }
        }
        let versions = Versions {
            tiles: Arc::clone(&map.cell_version),
            solid: collision.map(|mask| Arc::clone(&mask.cell_version)),
            registration: registration.filter(|_| self.retained.budget > 0).cloned(),
        };
        self.install(versions, columns, chunks)?;
        self.stats.rebuilds = self.stats.rebuilds.saturating_add(1);
        self.stats.indexed_cells = self.stats.indexed_cells.saturating_add(index as u64);
        Ok(())
    }

    /// Применяет результат `commit`, `undo` или `redo` за один обход изменённых клеток.
    /// Повтор последней правки и пустой список ничего не меняют.
    ///
    /// # Errors
    ///
    /// Возвращает [`TileCacheError2d::StaleChanges`] до первой записи, если
    /// версии обеих сеток не совпадают с началом или концом операции.
    pub fn apply_changes(&mut self, changes: &TileChanges2d) -> Result<(), TileCacheError2d> {
        if changes.cells().len() == 0 {
            return Ok(());
        }
        let versions = self
            .versions
            .as_mut()
            .ok_or(TileCacheError2d::StaleChanges)?;
        if versions.matches(&changes.current, Some(&changes.current)) {
            return Ok(());
        }
        if !versions.matches(&changes.previous[0], Some(&changes.previous[1])) {
            return Err(TileCacheError2d::StaleChanges);
        }
        for change in changes.cells() {
            let [x, y] = change.cell;
            let block = (y / SIDE) as usize * self.columns + (x / SIDE) as usize;
            self.chunks[block].set(change.cell, change.after.tile.is_some(), change.after.solid);
            if change.before.solid != change.after.solid {
                self.shadows.invalidate(block);
            }
        }
        versions.tiles = Arc::clone(&changes.current);
        versions.solid = Some(Arc::clone(&changes.current));
        if self.retained.budget > 0 {
            versions.registration = Some(Arc::clone(&changes.registration));
        }
        self.stats.patched_cells = self
            .stats
            .patched_cells
            .saturating_add(changes.cells().len() as u64);
        Ok(())
    }

    fn sync(&mut self, source: &SelectedTiles<'_>) -> Result<(), TileCacheError2d> {
        self.sync_grid(
            source.map,
            source.collision,
            source.changes,
            source.registration,
        )
    }

    fn sync_grid(
        &mut self,
        map: &TileMap2d,
        collision: Option<&TileCollision2d>,
        changes: Option<&TileChanges2d>,
        registration: Option<&Arc<str>>,
    ) -> Result<(), TileCacheError2d> {
        let current =
            |v: &Versions| v.matches(&map.cell_version, collision.map(|mask| &mask.cell_version));
        if self.versions.as_ref().is_some_and(current) || self.restore(current)? {
            return Ok(());
        }
        if let Some(delta) = changes {
            // Два этажа могут начинаться с клона одной карты. Не расходуем
            // сохранённый индекс соседа на первую правку такой копии.
            let previous = |v: &Versions| {
                v.matches(&delta.previous[0], Some(&delta.previous[1]))
                    && v.registration
                        .as_ref()
                        .is_none_or(|id| Arc::ptr_eq(id, &delta.registration))
            };
            if self.versions.as_ref().is_some_and(previous) || self.restore(previous)? {
                return self.apply_changes(delta);
            }
        }
        self.build(map, collision, registration)
    }

    pub(super) fn visit<E: From<TileCacheError2d>>(
        &mut self,
        source: &SelectedTiles<'_>,
        cells: Cells,
        (first, last): ([u32; 2], [u32; 2]),
        mut emit: impl FnMut(u32, u32) -> Result<(), E>,
    ) -> Result<(), E> {
        let [x0, y0] = first.map(|n| n / SIDE);
        let [x1, y1] = last.map(|n| n / SIDE);
        let count = (x1 - x0 + 1) as usize * (y1 - y0 + 1) as usize;
        if count > self.limits.max_query_chunks {
            return Err(TileCacheError2d::QueryLimit {
                required: count,
                maximum: self.limits.max_query_chunks,
            }
            .into());
        }
        self.sync(source)?;
        for by in y0..=y1 {
            let y = by * SIDE;
            let base = by as usize * self.columns;
            let band = &self.chunks[base + x0 as usize..=base + x1 as usize];
            // Сначала строка целиком, затем следующая. Так на стыках чанков
            // сохраняется порядок рисования карты без сортировки каждой клетки.
            let occupied = band.iter().fold(0, |rows, c| rows | cells.mask(c).rows);
            self.stats.visited_chunks = self
                .stats
                .visited_chunks
                .saturating_add(u64::from(x1 - x0 + 1));
            let mut rows = occupied & coverage(y, first[1], last[1]);
            while rows != 0 {
                let row = rows.trailing_zeros();
                rows &= rows - 1;
                for (bx, chunk) in (x0..=x1).zip(band) {
                    let mut columns = cells.mask(chunk).columns[row as usize];
                    if columns == 0 {
                        continue;
                    }
                    let x = bx * SIDE;
                    columns &= coverage(x, first[0], last[0]);
                    while columns != 0 {
                        let column = columns.trailing_zeros();
                        columns &= columns - 1;
                        self.stats.visited_cells = self.stats.visited_cells.saturating_add(1);
                        emit(x + column, y + row)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn coverage(base: u32, first: u32, last: u32) -> u32 {
    let lo = first.saturating_sub(base);
    let hi = (last - base).min(SIDE - 1);
    (u32::MAX << lo) & (u32::MAX >> (SIDE - 1 - hi))
}
