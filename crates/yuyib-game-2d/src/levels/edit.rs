//! Транзакция хранит только новые значения посещённых клеток.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

use super::{Cell, Change, LoadedLevel, TileLevels2d};
use crate::{TileChunkConfig2d, TileFlip2d, TileStamp2d, composer::rect_end};

/// Бюджет одной правки и общей истории отмены и повтора каждого уровня.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileEditLimits2d {
    /// Число мазков, клеток прямоугольников и шагов заливки за транзакцию.
    pub max_work: usize,
    /// Число изменённых клеток по всем сохранённым шагам уровня.
    pub max_history_cells: usize,
    /// Число сохранённых транзакций уровня.
    pub max_history_steps: usize,
}

impl Default for TileEditLimits2d {
    fn default() -> Self {
        Self {
            max_work: 512 * 512,
            max_history_cells: 1024 * 1024,
            max_history_steps: 128,
        }
    }
}

/// Причина отклонения всей правки.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileEditError2d {
    /// Нет выбранной видимой карты.
    NoActiveLevel,
    /// Точка или часть прямоугольника за границей карты.
    OutOfBounds,
    /// Индекс отсутствует в атласе уровня.
    InvalidTile(u32),
    /// Превышен бюджет обхода за одну транзакцию.
    WorkLimit,
    /// Даже после вытеснения старых записей правку нельзя будет отменить.
    HistoryLimit,
    /// Число отличий от исходной карты превысило бюджет сохранения уровня.
    SaveLimit,
    /// Обработчик штампа прервался до окончания обхода.
    Interrupted,
}

impl std::fmt::Display for TileEditError2d {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoActiveLevel => f.write_str("no active tile level"),
            Self::OutOfBounds => f.write_str("tile edit outside the level"),
            Self::InvalidTile(tile) => write!(f, "tile {tile} outside the level atlas"),
            Self::WorkLimit => f.write_str("tile edit exceeds the work limit"),
            Self::HistoryLimit => f.write_str("tile edit exceeds the undo budget"),
            Self::SaveLimit => f.write_str("tile edit exceeds the saved cell budget"),
            Self::Interrupted => f.write_str("tile edit interrupted"),
        }
    }
}

impl std::error::Error for TileEditError2d {}

/// Одна клетка в направлении выполненной операции, включая отмену.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileCellChange2d {
    /// Столбец и строка внутри уровня.
    pub cell: [u32; 2],
    /// Значение до операции.
    pub before: TileStamp2d,
    /// Значение после операции.
    pub after: TileStamp2d,
}

/// Только фактические изменения. Список можно передать редактору без копии карты.
/// Для нескольких операций между запросами передавайте каждый результат в
/// [`crate::TileQueryCache2d::apply_changes`] в порядке выполнения.
#[derive(Clone, Debug)]
pub struct TileChanges2d {
    /// Стабильный ID изменённого уровня.
    pub level_id: String,
    changes: Arc<[Change]>,
    reversed: bool,
    // ID и размеры могут совпадать у разных загрузок и ветвей истории.
    pub(crate) registration: Arc<str>,
    pub(crate) grid: [u32; 2],
    pub(crate) previous: [Arc<()>; 2],
    pub(crate) current: Arc<()>,
}

impl TileChanges2d {
    /// Уникальные клетки по строкам слева направо. При отмене значения поменяны местами.
    /// Если изменилась только ориентация, значения штампа совпадают.
    pub fn cells(&self) -> impl ExactSizeIterator<Item = TileCellChange2d> + '_ {
        self.oriented_cells().map(|(change, _, _)| change)
    }

    /// Изменение штампа и ориентации до и после операции, включая отмену.
    pub fn oriented_cells(
        &self,
    ) -> impl ExactSizeIterator<Item = (TileCellChange2d, TileFlip2d, TileFlip2d)> + '_ {
        self.directed().map(|change| {
            (
                TileCellChange2d {
                    cell: change.cell,
                    before: change.before.stamp,
                    after: change.after.stamp,
                },
                change.before.flip,
                change.after.flip,
            )
        })
    }

    fn directed(&self) -> impl ExactSizeIterator<Item = Change> + '_ {
        self.changes.iter().copied().map(|mut change| {
            if self.reversed {
                std::mem::swap(&mut change.before, &mut change.after);
            }
            change
        })
    }

    /// Индексы затронутых чанков по строкам, без дубликатов и промежутков между мазками.
    pub fn chunks(&self, config: TileChunkConfig2d) -> impl Iterator<Item = [u32; 2]> {
        let [w, h] = config.size();
        self.changes
            .iter()
            .map(|change| [change.cell[1] / h, change.cell[0] / w])
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|[row, col]| [col, row])
    }
}

#[derive(Default, Debug)]
pub(super) struct History {
    steps: VecDeque<Arc<[Change]>>,
    applied: usize,
    stored_cells: usize,
}

impl LoadedLevel {
    pub(super) fn apply(&mut self, changes: Arc<[Change]>, reversed: bool) -> TileChanges2d {
        let result = TileChanges2d {
            level_id: self.level.id.clone(),
            registration: Arc::clone(&self.registration),
            grid: self.level.map.grid(),
            changes,
            reversed,
            previous: [
                Arc::clone(&self.level.map.cell_version),
                Arc::clone(&self.level.collision.cell_version),
            ],
            current: Arc::default(),
        };
        if result.changes.is_empty() {
            return result;
        }
        for change in result.directed() {
            // Сетка и атлас после регистрации неизменяемы. Все индексы проверены до записи.
            let index = self.level.index_of(change.cell).expect("validated cell");
            if let Some(base) = &mut self.base {
                base.update(index, change.before, change.after);
            }
            self.level.map.tiles[index] = change.after.stamp.tile;
            self.level.map.flips[index] = change.after.flip;
            self.level.collision.solid[index] = change.after.stamp.solid;
        }
        self.level.map.cell_version = Arc::clone(&result.current);
        self.level.collision.cell_version = Arc::clone(&result.current);
        self.last_changes = Some(result.clone());
        result
    }

    fn record(
        &mut self,
        changes: Arc<[Change]>,
        limits: TileEditLimits2d,
    ) -> Result<TileChanges2d, TileEditError2d> {
        if changes.is_empty() {
            return Ok(self.apply(changes, false));
        }
        if changes.len() > limits.max_history_cells || limits.max_history_steps == 0 {
            return Err(TileEditError2d::HistoryLimit);
        }
        if let Some(base) = &self.base
            && !base.fits(&self.level, &changes)
        {
            return Err(TileEditError2d::SaveLimit);
        }
        let history = &mut self.history;
        while history.steps.len() > history.applied {
            history.stored_cells -= history.steps.pop_back().expect("redo step").len();
        }
        while history.steps.len() >= limits.max_history_steps
            || history.stored_cells > limits.max_history_cells - changes.len()
        {
            history.stored_cells -= history.steps.pop_front().expect("oldest step").len();
        }
        history.stored_cells += changes.len();
        history.steps.push_back(Arc::clone(&changes));
        history.applied = history.steps.len();
        Ok(self.apply(changes, false))
    }
}

impl TileLevels2d {
    /// Пустой набор с заданным бюджетом редактирования.
    #[must_use]
    pub fn with_edit_limits(limits: TileEditLimits2d) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    fn selected_mut(&mut self) -> Result<&mut LoadedLevel, TileEditError2d> {
        let index = self.active.ok_or(TileEditError2d::NoActiveLevel)?;
        Ok(&mut self.levels[index])
    }

    /// Начинает один шаг истории. До завершения нельзя сменить карту.
    ///
    /// # Errors
    ///
    /// Без активного уровня возвращает [`TileEditError2d::NoActiveLevel`].
    pub fn edit(&mut self) -> Result<TileEdit2d<'_>, TileEditError2d> {
        Ok(TileEdit2d {
            limits: self.limits,
            target: self.selected_mut()?,
            pending: BTreeMap::new(),
            failure: None,
        })
    }

    /// Отменяет шаг только активного уровня. В начале истории возвращает `None`.
    ///
    /// # Errors
    ///
    /// Без активного уровня возвращает [`TileEditError2d::NoActiveLevel`].
    pub fn undo(&mut self) -> Result<Option<TileChanges2d>, TileEditError2d> {
        let entry = self.selected_mut()?;
        let Some(index) = entry.history.applied.checked_sub(1) else {
            return Ok(None);
        };
        entry.history.applied = index;
        Ok(Some(
            entry.apply(Arc::clone(&entry.history.steps[index]), true),
        ))
    }

    /// Повторяет отменённый шаг активного уровня. В конце истории возвращает `None`.
    ///
    /// # Errors
    ///
    /// Без активного уровня возвращает [`TileEditError2d::NoActiveLevel`].
    pub fn redo(&mut self) -> Result<Option<TileChanges2d>, TileEditError2d> {
        let entry = self.selected_mut()?;
        let Some(changes) = entry.history.steps.get(entry.history.applied) else {
            return Ok(None);
        };
        entry.history.applied += 1;
        Ok(Some(entry.apply(Arc::clone(changes), false)))
    }
}

/// Один мазок или несколько операций. Уничтожение без `commit` отменяет весь черновик.
#[must_use = "use commit to apply a tile edit"]
#[derive(Debug)]
pub struct TileEdit2d<'a> {
    target: &'a mut LoadedLevel,
    limits: TileEditLimits2d,
    // Ключ [строка, столбец] задаёт порядок результатов без сортировки всей карты.
    pending: BTreeMap<[u32; 2], Cell>,
    failure: Option<TileEditError2d>,
}

impl TileEdit2d<'_> {
    /// Значение с учётом уже нанесённых мазков или `None` за пределами карты.
    #[must_use]
    pub fn cell(&self, cell: [u32; 2]) -> Option<TileStamp2d> {
        self.state(cell).map(|state| state.stamp)
    }

    fn state(&self, [x, y]: [u32; 2]) -> Option<Cell> {
        self.pending.get(&[y, x]).copied().or_else(|| {
            let level = &self.target.level;
            Some(level.state(level.index_of([x, y])?))
        })
    }

    fn put_stamp(&mut self, [x, y]: [u32; 2], value: TileStamp2d) {
        self.pending
            .entry([y, x])
            .or_insert_with(|| Cell {
                stamp: value,
                flip: self.target.level.flip([x, y]).expect("validated cell"),
            })
            .stamp = value;
    }

    /// Текущая ориентация с учётом черновика.
    #[must_use]
    pub fn flip(&self, cell: [u32; 2]) -> Option<TileFlip2d> {
        self.state(cell).map(|state| state.flip)
    }

    /// Меняет только ориентацию. Следующий мазок сохраняет её.
    ///
    /// # Errors
    ///
    /// Отклоняет весь черновик при выходе за границы или превышении бюджета работы.
    pub fn set_flip(&mut self, [x, y]: [u32; 2], flip: TileFlip2d) -> Result<(), TileEditError2d> {
        self.stage(|edit| {
            edit.charge(1)?;
            let mut state = edit.state([x, y]).ok_or(TileEditError2d::OutOfBounds)?;
            state.flip = flip;
            edit.pending.insert([y, x], state);
            Ok(())
        })
    }

    fn stage(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<(), TileEditError2d>,
    ) -> Result<(), TileEditError2d> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        // Даже пойманная снаружи паника callback не позволит принять часть штампа.
        self.failure = Some(TileEditError2d::Interrupted);
        let result = operation(self);
        self.failure = result.err();
        result
    }

    fn charge(&mut self, work: usize) -> Result<(), TileEditError2d> {
        self.limits.max_work = self
            .limits
            .max_work
            .checked_sub(work)
            .ok_or(TileEditError2d::WorkLimit)?;
        Ok(())
    }

    fn validate(&self, value: TileStamp2d) -> Result<(), TileEditError2d> {
        if let Some(tile) = value.tile
            && tile as usize >= self.target.level.map.regions.len()
        {
            return Err(TileEditError2d::InvalidTile(tile));
        }
        Ok(())
    }

    /// Кисть по координатам клетки.
    ///
    /// # Errors
    ///
    /// Ошибки границ, индекса плитки или бюджета отменяют всю транзакцию.
    pub fn paint(&mut self, [x, y]: [u32; 2], value: TileStamp2d) -> Result<(), TileEditError2d> {
        self.fill_rect([x, y, 1, 1], value)
    }

    /// Кисть по мировой точке до параллакса. Учитывает смещение и обе стороны плитки.
    ///
    /// # Errors
    ///
    /// Отклоняет нечисловые и внешние точки, неверную плитку или превышение бюджета.
    pub fn paint_world(
        &mut self,
        world: [f32; 2],
        value: TileStamp2d,
    ) -> Result<(), TileEditError2d> {
        self.stage(|edit| {
            let [x, y] = edit
                .target
                .level
                .sample(world)
                .ok_or(TileEditError2d::OutOfBounds)?
                .cell;
            edit.charge(1)?;
            edit.validate(value)?;
            edit.put_stamp([x, y], value);
            Ok(())
        })
    }

    /// Заполняет прямоугольник `[x, y, ширина, высота]` в клетках.
    ///
    /// # Errors
    ///
    /// Те же условия, что у [`Self::stamp`].
    pub fn fill_rect(&mut self, rect: [u32; 4], value: TileStamp2d) -> Result<(), TileEditError2d> {
        self.stamp(rect, |_, _, _| Some(value))
    }

    /// Обходит прямоугольник по строкам. Обработчик получает столбец, строку и
    /// текущее значение черновика. Возврат `None` пропускает клетку.
    ///
    /// # Errors
    ///
    /// Проверяет весь прямоугольник и бюджет до первого вызова обработчика.
    /// Неверный индекс плитки в любом вызове отменяет всю правку.
    pub fn stamp(
        &mut self,
        rect: [u32; 4],
        mut brush: impl FnMut(u32, u32, TileStamp2d) -> Option<TileStamp2d>,
    ) -> Result<(), TileEditError2d> {
        self.stage(|edit| {
            let [x, y, width, height] = rect;
            let [end_x, end_y] =
                rect_end(rect, edit.target.level.map.grid).ok_or(TileEditError2d::OutOfBounds)?;
            if width == 0 || height == 0 {
                return Ok(());
            }
            // Площадь проверенного прямоугольника не превышает длины массива карты.
            edit.charge(width as usize * height as usize)?;
            for row in y..end_y {
                for col in x..end_x {
                    let old = edit.cell([col, row]).ok_or(TileEditError2d::OutOfBounds)?;
                    if let Some(value) = brush(col, row, old) {
                        edit.validate(value)?;
                        if old != value {
                            edit.put_stamp([col, row], value);
                        }
                    }
                }
            }
            Ok(())
        })
    }

    /// Заливает связанную по сторонам область той же плитки и той же твёрдости.
    /// Границами служат и мазки, нанесённые в этой же транзакции.
    ///
    /// # Errors
    ///
    /// Отклоняет неверный старт, индекс плитки и превышение бюджета обхода.
    pub fn flood_fill(
        &mut self,
        seed: [u32; 2],
        value: TileStamp2d,
    ) -> Result<(), TileEditError2d> {
        self.stage(|edit| {
            let source = edit.cell(seed).ok_or(TileEditError2d::OutOfBounds)?;
            edit.validate(value)?;
            edit.charge(1)?;
            if value == source {
                return Ok(());
            }
            edit.put_stamp(seed, value);
            let mut frontier = vec![seed];
            while let Some([x, y]) = frontier.pop() {
                // Максимальный допустимый индекс меньше u32::MAX. Отрицательные
                // соседи через wrapping_sub попадают за пределы той же сетки.
                for [col, row] in [
                    [x.wrapping_sub(1), y],
                    [x + 1, y],
                    [x, y.wrapping_sub(1)],
                    [x, y + 1],
                ] {
                    if edit.cell([col, row]) == Some(source) {
                        edit.charge(1)?;
                        edit.put_stamp([col, row], value);
                        frontier.push([col, row]);
                    }
                }
            }
            Ok(())
        })
    }

    /// Записывает плитки и маску вместе. Возврат к исходным значениям
    /// оставляет историю и возможность повтора без изменений.
    ///
    /// # Errors
    ///
    /// Возвращает первую ошибку черновика или отказ из-за бюджета истории или сохранения.
    /// В обоих случаях карта, маска и история сохраняют прежние значения.
    pub fn commit(self) -> Result<TileChanges2d, TileEditError2d> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        let changes = self
            .pending
            .into_iter()
            .filter_map(|([y, x], after)| {
                let cell = [x, y];
                let level = &self.target.level;
                let before = level.state(level.index_of(cell).expect("validated cell"));
                (before != after).then_some(Change {
                    cell,
                    before,
                    after,
                })
            })
            .collect();
        self.target.record(changes, self.limits)
    }
}
