//! Связь зарегистрированного этажа с неподвижной геометрией Rapier.

use std::{fmt, sync::Arc};

use yuyib_ecs::prelude::Component;
use yuyib_physics::{RapierDynamicsWorld2d, RapierFixedChunks2d, RapierFixedError2d};

use crate::{
    TileChanges2d, TileEditLimits2d, TileLevel2d, TileLevels2d, TileMap2d, TileMapComposer2d,
    TileQueryCache2d,
    cache::{Chunk, SIDE},
};

mod geometry;
#[cfg(test)]
mod tests;

/// Бюджеты одной привязки. Ноль запрещает соответствующую работу.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileRapierLimits2d {
    /// Площадь исходной карты.
    pub max_cells: usize,
    /// Число чанков 32 × 32, включая пустые и крайние.
    pub max_chunks: usize,
    /// Все клетки одной операции, включая смену плитки или ориентации.
    pub max_edit_cells: usize,
    /// Чанки с изменённой маской за одну правку или сравнение двух индексов.
    /// При полной загрузке действует `max_chunks`.
    pub max_dirty_chunks: usize,
    /// Общее число прямоугольников после применения, включая нетронутые чанки.
    pub max_colliders: usize,
}

impl Default for TileRapierLimits2d {
    fn default() -> Self {
        Self {
            max_cells: TileMapComposer2d::DEFAULT_MAX_CELLS,
            max_chunks: RapierFixedChunks2d::MAX_CHUNKS,
            max_edit_cells: TileEditLimits2d::default().max_work,
            max_dirty_chunks: 1024,
            max_colliders: 65_536,
        }
    }
}

/// Объём одной успешной синхронизации. Повтор возвращает нулевые счётчики.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TileRapierSync2d {
    /// Заменена вся таблица чанков, включая пустые.
    pub rebuilt: bool,
    /// Проверенные записи журнала при локальной правке.
    pub examined_changes: usize,
    /// Чанки, для которых заново прочитана маска.
    pub updated_chunks: usize,
    /// Клетки, прочитанные напрямую из карты. Готовые битовые маски сюда не входят.
    pub scanned_cells: usize,
    /// Прямоугольники, снятые с мира.
    pub removed_colliders: usize,
    /// Прямоугольники, добавленные в мир.
    pub inserted_colliders: usize,
}

/// Причина отказа. Предыдущая геометрия и версия сохраняются.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileRapierError2d {
    /// Выберите видимый этаж или вызовите [`TileRapier2d::release`].
    NoActiveLevel,
    /// Правка не принадлежит активной привязке.
    WrongLevel,
    /// Версия начала или конца операции не совпадает с миром или картой.
    StaleChanges,
    /// Границы карты или прямоугольника не представимы в мире Rapier.
    InvalidBounds,
    /// Превышен бюджет площади карты.
    CellLimit,
    /// Превышен бюджет таблицы чанков.
    ChunkLimit,
    /// Журнал правки превышает бюджет чтения.
    EditLimit,
    /// Превышен бюджет локальной перестройки.
    DirtyChunkLimit,
    /// Превышен бюджет прямоугольников на привязку.
    ColliderLimit,
    /// Не удалось зарезервировать память под план обновления.
    Allocation,
    /// Мир, общий лимит Rapier или границы отдельного прямоугольника.
    Physics(RapierFixedError2d),
}

impl From<RapierFixedError2d> for TileRapierError2d {
    fn from(error: RapierFixedError2d) -> Self {
        Self::Physics(error)
    }
}

impl fmt::Display for TileRapierError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoActiveLevel => "no active tile level",
            Self::WrongLevel => "tile change belongs to another level",
            Self::StaleChanges => "tile change does not connect physics to the current map",
            Self::InvalidBounds => "invalid Rapier tile bounds",
            Self::CellLimit => "Rapier tile map exceeds the cell limit",
            Self::ChunkLimit => "Rapier tile map exceeds the chunk limit",
            Self::EditLimit => "Rapier tile edit exceeds the cell limit",
            Self::DirtyChunkLimit => "Rapier tile edit exceeds the dirty chunk limit",
            Self::ColliderLimit => "Rapier tile layer exceeds the collider limit",
            Self::Allocation => "cannot allocate Rapier tile update",
            Self::Physics(error) => return error.fmt(f),
        })
    }
}

impl std::error::Error for TileRapierError2d {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Physics(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct Source {
    registration: Arc<str>,
    version: Arc<()>,
    tiles: Arc<()>,
    placement: Placement,
}

#[derive(Debug, PartialEq)]
struct Placement {
    grid: [u32; 2],
    size: [f32; 2],
    origin: [f32; 2],
}

impl From<&TileMap2d> for Placement {
    fn from(map: &TileMap2d) -> Self {
        Self {
            grid: map.grid,
            size: map.tile_size,
            origin: map.position,
        }
    }
}

impl Source {
    fn new(level: &TileLevel2d, registration: &Arc<str>) -> Self {
        Self {
            registration: Arc::clone(registration),
            version: Arc::clone(&level.collision.cell_version),
            tiles: Arc::clone(&level.map.cell_version),
            placement: Placement::from(&level.map),
        }
    }
}

/// Неподвижные стены одного активного уровня в существующем мире.
/// Для сохранения динамики передавайте один и тот же мир между шагами.
#[doc = include_str!("rapier_tiles/levels.md")]
#[derive(Component, Debug, Default)]
#[must_use]
pub struct TileRapier2d {
    limits: TileRapierLimits2d,
    source: Option<Source>,
    chunks: RapierFixedChunks2d,
}

impl TileRapier2d {
    /// Пустая привязка. Мир фиксируется при первой успешной загрузке.
    pub fn new(limits: TileRapierLimits2d) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    /// Бюджеты этой привязки.
    #[must_use]
    pub const fn limits(&self) -> TileRapierLimits2d {
        self.limits
    }

    /// ID установленного этажа, даже если следующий вызов завершился ошибкой.
    #[must_use]
    pub fn level_id(&self) -> Option<&str> {
        self.source.as_ref().map(|s| s.registration.as_ref())
    }

    /// Число живых прямоугольников этой карты.
    #[must_use]
    pub const fn collider_count(&self) -> usize {
        self.chunks.collider_count()
    }

    /// Подхватывает последнюю правку, включая отмену, повтор и восстановление
    /// сохранения. Смена регистрации или пропуск операций требуют полной загрузки.
    ///
    /// # Errors
    ///
    /// При отсутствии этажа, несовпадении мира или превышении лимита сохраняет
    /// прежние стены. Ошибка бюджета локальной правки не запускает полный обход.
    pub fn sync_active(
        &mut self,
        world: &mut RapierDynamicsWorld2d,
        levels: &TileLevels2d,
    ) -> Result<TileRapierSync2d, TileRapierError2d> {
        self.sync(world, levels, None)
    }

    /// Читает битовые маски после [`TileQueryCache2d::sync_active`].
    /// При смене этажа с тем же размером сетки, шагом и началом координат
    /// сравнивает два доступных индекса. Тела одинаковых чанков сохраняют ID.
    /// Если прежний индекс вытеснен, заменяет все стены по новому индексу.
    ///
    /// # Errors
    ///
    /// Отсутствие нужной версии в кэше даёт [`TileRapierError2d::StaleChanges`].
    /// Ограничения [`Self::sync_active`] действуют и здесь. Если разница
    /// превышает `max_dirty_chunks`, можно явно вызвать [`Self::rebuild_active`].
    pub fn sync_indexed(
        &mut self,
        world: &mut RapierDynamicsWorld2d,
        levels: &TileLevels2d,
        cache: &TileQueryCache2d,
    ) -> Result<TileRapierSync2d, TileRapierError2d> {
        self.sync(world, levels, Some(cache))
    }

    fn sync(
        &mut self,
        world: &mut RapierDynamicsWorld2d,
        levels: &TileLevels2d,
        cache: Option<&TileQueryCache2d>,
    ) -> Result<TileRapierSync2d, TileRapierError2d> {
        self.chunks.check_world(world)?;
        let level = levels.active().ok_or(TileRapierError2d::NoActiveLevel)?;
        let masks = if let Some(cache) = cache {
            Some(
                cache
                    .masks(&level.map.cell_version, &level.collision.cell_version)
                    .ok_or(TileRapierError2d::StaleChanges)?,
            )
        } else {
            None
        };
        if let Some(source) = &self.source
            && levels
                .active_registration()
                .is_some_and(|id| Arc::ptr_eq(id, &source.registration))
        {
            if Arc::ptr_eq(&source.version, &level.collision.cell_version) {
                return Ok(TileRapierSync2d::default());
            }
            if let Some(delta) = levels.last_changes()
                && Arc::ptr_eq(&source.version, &delta.previous[1])
                && Arc::ptr_eq(&delta.current, &level.collision.cell_version)
            {
                return self.apply(world, levels, delta, masks);
            }
        }
        if let (Some(source), Some(cache), Some(current)) = (&self.source, cache, masks)
            && source.placement == Placement::from(&level.map)
            && let Some(previous) = cache.masks(&source.tiles, &source.version)
        {
            let id = levels
                .active_registration()
                .ok_or(TileRapierError2d::NoActiveLevel)?;
            let mut dirty = Vec::new();
            for (i, (old, new)) in previous.iter().zip(current).enumerate() {
                if old.solid_rows() != new.solid_rows() {
                    if dirty.len() >= self.limits.max_dirty_chunks {
                        return Err(TileRapierError2d::DirtyChunkLimit);
                    }
                    dirty
                        .try_reserve(1)
                        .map_err(|_| TileRapierError2d::Allocation)?;
                    dirty.push(i);
                }
            }
            let report = self.replace_dirty(world, level, dirty, 0, masks)?;
            self.source = Some(Source::new(level, id));
            return Ok(report);
        }
        self.rebuild(world, levels, masks)
    }

    /// Загружает весь активный этаж в пределах бюджетов карты и коллайдеров.
    ///
    /// # Errors
    ///
    /// При неверном мире, уровне, геометрии или превышении бюджета ничего не меняет.
    pub fn rebuild_active(
        &mut self,
        world: &mut RapierDynamicsWorld2d,
        levels: &TileLevels2d,
    ) -> Result<TileRapierSync2d, TileRapierError2d> {
        self.rebuild(world, levels, None)
    }

    fn rebuild(
        &mut self,
        world: &mut RapierDynamicsWorld2d,
        levels: &TileLevels2d,
        masks: Option<&[Chunk]>,
    ) -> Result<TileRapierSync2d, TileRapierError2d> {
        self.chunks.check_world(world)?;
        let level = levels.active().ok_or(TileRapierError2d::NoActiveLevel)?;
        let id = levels
            .active_registration()
            .ok_or(TileRapierError2d::NoActiveLevel)?;
        let map = &level.map;
        if map.tiles.len() > self.limits.max_cells {
            return Err(TileRapierError2d::CellLimit);
        }
        let [cols, rows] = map.grid.map(|n| n.div_ceil(SIDE) as usize);
        // Площадь сетки уже проверена при построении карты.
        let count = cols * rows;
        if count > self.limits.max_chunks.min(RapierFixedChunks2d::MAX_CHUNKS) {
            return Err(TileRapierError2d::ChunkLimit);
        }
        geometry::validate_bounds(map)?;
        let report = TileRapierSync2d {
            rebuilt: true,
            updated_chunks: count,
            removed_colliders: self.collider_count(),
            ..Default::default()
        };
        let report = self.install(world, level, 0..count, report, masks)?;
        self.source = Some(Source::new(level, id));
        Ok(report)
    }

    /// Применяет одну правку строго между установленной и текущей версиями.
    /// Вызывайте сразу после `commit`, `undo` или `redo`, до следующей операции.
    ///
    /// # Errors
    ///
    /// Чужие и устаревшие правки отклоняются. Если превышен бюджет чтения
    /// или перестройки, можно явно вызвать [`Self::rebuild_active`].
    pub fn apply_changes(
        &mut self,
        world: &mut RapierDynamicsWorld2d,
        levels: &TileLevels2d,
        changes: &TileChanges2d,
    ) -> Result<TileRapierSync2d, TileRapierError2d> {
        self.apply(world, levels, changes, None)
    }

    fn apply(
        &mut self,
        world: &mut RapierDynamicsWorld2d,
        levels: &TileLevels2d,
        changes: &TileChanges2d,
        masks: Option<&[Chunk]>,
    ) -> Result<TileRapierSync2d, TileRapierError2d> {
        self.chunks.check_world(world)?;
        let level = levels.active().ok_or(TileRapierError2d::NoActiveLevel)?;
        let source = self.source.as_ref().ok_or(TileRapierError2d::WrongLevel)?;
        if !Arc::ptr_eq(&source.registration, &changes.registration)
            || !levels
                .active_registration()
                .is_some_and(|id| Arc::ptr_eq(id, &source.registration))
            || changes.level_id != changes.registration.as_ref()
            || changes.grid != level.map.grid
        {
            return Err(TileRapierError2d::WrongLevel);
        }
        let examined = changes.cells().len();
        let end = if examined == 0 {
            &changes.previous[1]
        } else {
            &changes.current
        };
        if !Arc::ptr_eq(end, &level.collision.cell_version) {
            return Err(TileRapierError2d::StaleChanges);
        }
        if Arc::ptr_eq(&source.version, end) {
            return Ok(TileRapierSync2d::default());
        }
        if !Arc::ptr_eq(&source.version, &changes.previous[1]) {
            return Err(TileRapierError2d::StaleChanges);
        }
        if examined > self.limits.max_edit_cells {
            return Err(TileRapierError2d::EditLimit);
        }
        let columns = level.map.grid[0].div_ceil(SIDE) as usize;
        let mut dirty = Vec::new();
        for change in changes.cells() {
            if change.before.solid == change.after.solid {
                continue;
            }
            let [x, y] = change.cell;
            let index = (y / SIDE) as usize * columns + (x / SIDE) as usize;
            // Журнал упорядочен по строкам. На чанк приходится не более
            // одной записи в строке, в том числе при заливке всего этажа.
            if dirty.last() != Some(&index) {
                dirty
                    .try_reserve(1)
                    .map_err(|_| TileRapierError2d::Allocation)?;
                dirty.push(index);
            }
        }
        dirty.sort_unstable();
        dirty.dedup();
        let report = self.replace_dirty(world, level, dirty, examined, masks)?;
        self.source = Some(Source::new(level, &changes.registration));
        Ok(report)
    }

    fn replace_dirty(
        &mut self,
        world: &mut RapierDynamicsWorld2d,
        level: &TileLevel2d,
        dirty: Vec<usize>,
        examined: usize,
        masks: Option<&[Chunk]>,
    ) -> Result<TileRapierSync2d, TileRapierError2d> {
        if dirty.len() > self.limits.max_dirty_chunks {
            return Err(TileRapierError2d::DirtyChunkLimit);
        }
        let report = TileRapierSync2d {
            examined_changes: examined,
            updated_chunks: dirty.len(),
            removed_colliders: dirty.iter().map(|&i| self.chunks.chunk_len(i)).sum(),
            ..Default::default()
        };
        if dirty.is_empty() {
            Ok(report)
        } else {
            self.install(world, level, dirty.into_iter(), report, masks)
        }
    }

    fn install(
        &mut self,
        world: &mut RapierDynamicsWorld2d,
        level: &TileLevel2d,
        indices: impl Iterator<Item = usize>,
        mut report: TileRapierSync2d,
        masks: Option<&[Chunk]>,
    ) -> Result<TileRapierSync2d, TileRapierError2d> {
        let retained = self.collider_count() - report.removed_colliders;
        let mut room = self
            .limits
            .max_colliders
            .min(RapierFixedChunks2d::MAX_COLLIDERS)
            - retained;
        let mut plan = Vec::new();
        plan.try_reserve_exact(report.updated_chunks)
            .map_err(|_| TileRapierError2d::Allocation)?;
        for index in indices {
            let (rects, scanned) = geometry::chunk(level, index, room, masks.map(|c| &c[index]))?;
            report.scanned_cells += scanned;
            report.inserted_colliders += rects.len();
            room -= rects.len();
            if !rects.is_empty() || !report.rebuilt {
                plan.push((index, rects));
            }
        }
        let size = report.rebuilt.then_some(report.updated_chunks);
        self.chunks.replace(world, size, &plan)?;
        Ok(report)
    }

    /// Снимает стены, сохраняя все прочие тела, и разрешает привязку к новому миру.
    /// Вызывайте перед удалением компонента, если мир продолжит работу.
    ///
    /// # Errors
    ///
    /// Другой мир отклоняется даже при совпадении числовых идентификаторов тел.
    pub fn release(&mut self, world: &mut RapierDynamicsWorld2d) -> Result<(), TileRapierError2d> {
        self.chunks.release(world)?;
        self.source = None;
        Ok(())
    }
}
