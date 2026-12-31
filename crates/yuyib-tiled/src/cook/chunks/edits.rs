#![doc = include_str!("edits/README.md")]

mod error;
mod pack;
mod view;

pub use error::ChunkEditError;
pub(in crate::cook) use pack::RECORD;
pub use pack::{EDIT_SCHEMA, MAX_EDIT_INDEX_BYTES};
pub use view::EditableWindow;

use super::{ChunkMap, ImportedTiledMap, TileFlip2d, stream::ChunkStream};
use crate::cook::encode::cell_code;
use std::sync::Arc;

type Result<T> = std::result::Result<T, ChunkEditError>;

/// Число сохранённых значений. Плитка и проходимость занимают разные записи.
pub const MAX_EDITS: usize = 65_536;
/// Максимальное число команд в одной транзакции.
pub const MAX_EDIT_BATCH: usize = 4096;

/// Ограничения хоста. Обе границы можно независимо уменьшить до нуля.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkEditLimits {
    /// Максимальное число записей после применения всей транзакции.
    pub max_edits: usize,
    /// Максимальная длина среза команд, включая сбросы. Не ограничивает загрузку.
    pub max_batch: usize,
}

impl Default for ChunkEditLimits {
    fn default() -> Self {
        Self {
            max_edits: MAX_EDITS,
            max_batch: MAX_EDIT_BATCH,
        }
    }
}

impl ChunkEditLimits {
    pub(in crate::cook) fn validate(self) -> Result<()> {
        check_limit("edits", self.max_edits, MAX_EDITS)?;
        check_limit("batch", self.max_batch, MAX_EDIT_BATCH)
    }
}

/// Команда в мировых координатах тайлов. Слои и регионы нумеруются с нуля
/// в порядке готовой карты. Визуальные команды не меняют маску коллизий.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChunkEdit {
    /// Поставить плитку, заменив также прежние флаги.
    Paint {
        /// Индекс визуального слоя.
        layer: u32,
        /// Мировые `[x, y]`.
        cell: [i32; 2],
        /// Глобальный индекс региона среди всех тайлсетов.
        region: u32,
        /// Отражения Tiled.
        flip: TileFlip2d,
    },
    /// Скрыть плитку, в том числе исходную. Флаги сбрасываются.
    Erase {
        /// Индекс визуального слоя.
        layer: u32,
        /// Мировые `[x, y]`.
        cell: [i32; 2],
    },
    /// Вернуть исходную плитку и её флаги.
    ResetTile {
        /// Индекс визуального слоя.
        layer: u32,
        /// Мировые `[x, y]`.
        cell: [i32; 2],
    },
    /// Явно разрешить или запретить проход независимо от визуальных слоёв.
    Solid {
        /// Мировые `[x, y]`.
        cell: [i32; 2],
        /// `true` блокирует проход.
        solid: bool,
    },
    /// Вернуть проходимость из готовой карты.
    ResetSolid {
        /// Мировые `[x, y]`.
        cell: [i32; 2],
    },
}

#[derive(Debug)]
struct Source {
    directory: String,
    layers: usize,
    regions: usize,
    grid: Option<[u32; 2]>,
}

// An open reader owns a unique generation, shared only with its stream and
// delivered windows. The stable directory fingerprint travels between processes.
#[derive(Clone, Debug)]
pub(super) struct Target(Arc<Source>);

impl Target {
    pub(super) fn new(map: &ImportedTiledMap, directory: String) -> Self {
        Self(Arc::new(Source {
            directory,
            layers: map.visual_layers.len(),
            regions: map.region_count(),
            grid: None,
        }))
    }

    fn edits(&self, limits: ChunkEditLimits) -> Result<ChunkEdits> {
        limits.validate()?;
        Ok(ChunkEdits {
            target: self.clone(),
            limits,
            rows: Vec::new(),
        })
    }

    fn check(&self, other: &Self) -> Result<()> {
        if Arc::ptr_eq(&self.0, &other.0) {
            Ok(())
        } else if self.0.directory != other.0.directory {
            Err(ChunkEditError::WrongMap)
        } else {
            Err(ChunkEditError::WrongGeneration)
        }
    }
}

impl<R> ChunkMap<R> {
    /// Создаёт пустой набор правок текущего открытия без чтения файла.
    ///
    /// # Errors
    /// Лимиты хоста превышают границы формата.
    pub fn edits(&self, limits: ChunkEditLimits) -> Result<ChunkEdits> {
        self.catalog.target.edits(limits)
    }
}

impl<R> ChunkStream<R> {
    /// Создаёт набор для текущего поколения без блокировки читателя в пуле.
    ///
    /// # Errors
    /// Поток закрыт либо лимиты превышают границы формата.
    pub fn edits(&self, limits: ChunkEditLimits) -> Result<ChunkEdits> {
        self.edit_target
            .as_ref()
            .ok_or(ChunkEditError::Closed)?
            .edits(limits)
    }
}

fn check_limit(field: &'static str, actual: usize, limit: usize) -> Result<()> {
    if actual > limit {
        return Err(ChunkEditError::Limit {
            field,
            actual,
            limit,
        });
    }
    Ok(())
}

// The collision mask is shared by all visual layers. RESET is a command only
// and is never a valid persisted cell code.
const SOLID: u32 = u32::MAX;
const RESET: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Key {
    y: i32,
    x: i32,
    layer: u32,
}

impl Key {
    fn duplicate(self) -> ChunkEditError {
        ChunkEditError::Duplicate {
            cell: [self.x, self.y],
            layer: (self.layer != SOLID).then_some(self.layer),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Row {
    key: Key,
    code: u32,
}

impl Source {
    fn check_cell(&self, x: i32, y: i32) -> Result<()> {
        if let Some([w, h]) = self.grid
            && (x.cast_unsigned() >= w || y.cast_unsigned() >= h)
        {
            return Err(ChunkEditError::Invalid("cell outside LDtk level grid"));
        }
        Ok(())
    }

    fn check_layer(&self, layer: u32) -> Result<()> {
        if layer as usize >= self.layers {
            return Err(ChunkEditError::Layer {
                layer,
                layers: self.layers,
            });
        }
        Ok(())
    }

    fn check_region(&self, region: u32) -> Result<()> {
        if region as usize >= self.regions {
            return Err(ChunkEditError::Region {
                region,
                regions: self.regions,
            });
        }
        Ok(())
    }

    fn command(&self, change: ChunkEdit) -> Result<Row> {
        use ChunkEdit::{Erase, Paint, ResetSolid, ResetTile, Solid};
        let ([x, y], layer, code) = match change {
            Paint {
                layer,
                cell,
                region,
                flip,
            } => {
                self.check_layer(layer)?;
                self.check_region(region)?;
                (cell, layer, cell_code(Some(region), flip))
            }
            Erase { layer, cell } | ResetTile { layer, cell } => {
                self.check_layer(layer)?;
                let code = if matches!(change, Erase { .. }) {
                    0
                } else {
                    RESET
                };
                (cell, layer, code)
            }
            Solid { cell, solid } => (cell, SOLID, u32::from(solid)),
            ResetSolid { cell } => (cell, SOLID, RESET),
        };
        self.check_cell(x, y)?;
        Ok(Row {
            key: Key { y, x, layer },
            code,
        })
    }
}

/// Разреженные правки одной карты. В наборе нет ссылок на страницы кэша,
/// текстуры, читатель или сам файл.
#[derive(Debug)]
pub struct ChunkEdits {
    target: Target,
    limits: ChunkEditLimits,
    rows: Vec<Row>,
}

impl ChunkEdits {
    // LDtk uses local coordinates with the same commands and persisted rows.
    // The world owns the identity, file envelope and global quota.
    pub(in crate::cook) fn level(
        grid: [u32; 2],
        layers: usize,
        regions: usize,
        limits: ChunkEditLimits,
    ) -> Result<Self> {
        Target(Arc::new(Source {
            directory: String::new(),
            layers,
            regions,
            grid: Some(grid),
        }))
        .edits(limits)
    }

    pub(in crate::cook) fn same_rows(&self, other: &Self) -> bool {
        self.rows == other.rows
    }

    /// Отпечаток проверенного каталога `YDIR`. Для аутентификации нужна отдельная проверка.
    #[must_use]
    pub fn map_id(&self) -> &str {
        &self.target.0.directory
    }

    /// Число записей, включая явные стирания и изменения проходимости.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Нет ни одной правки.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Сбрасывает все правки. Примените набор повторно к уже выданному окну.
    pub fn clear(&mut self) {
        self.rows.clear();
    }

    /// Применяет все команды вместе. Порядок входа не влияет на результат.
    /// Для одного адреса допускается одна команда на каждый визуальный слой
    /// и одна команда для общей проходимости.
    ///
    /// # Errors
    /// При повторе адреса, неверном индексе или превышении лимита
    /// предыдущий набор сохраняется целиком.
    pub fn apply_batch(&mut self, commands: &[ChunkEdit]) -> Result<()> {
        check_limit("batch", commands.len(), self.limits.max_batch)?;
        if commands.is_empty() {
            return Ok(());
        }
        let source = &self.target.0;
        if let &[command] = commands {
            return self.change_one(source.command(command)?);
        }
        self.rows = self.merged(commands, self.limits.max_edits)?;
        Ok(())
    }

    pub(in crate::cook) fn edited_level(
        &self,
        commands: &[ChunkEdit],
        remaining: usize,
    ) -> Result<Self> {
        check_limit("batch", commands.len(), self.limits.max_batch)?;
        Ok(Self {
            target: self.target.clone(),
            limits: self.limits,
            rows: self.merged(commands, remaining)?,
        })
    }

    fn merged(&self, commands: &[ChunkEdit], remaining: usize) -> Result<Vec<Row>> {
        let source = &self.target.0;
        let mut batch = Vec::with_capacity(commands.len());
        for &command in commands {
            batch.push(source.command(command)?);
        }
        batch.sort_unstable_by_key(|row| row.key);
        let mut count = self.len();
        let mut previous = None;
        for row in &batch {
            if previous == Some(row.key) {
                return Err(row.key.duplicate());
            }
            previous = Some(row.key);
            let exists = self.rows.binary_search_by_key(&row.key, |r| r.key).is_ok();
            match (exists, row.code == RESET) {
                (true, true) => count -= 1,
                (false, false) => count += 1,
                _ => {}
            }
        }
        check_limit("edits", count, remaining)?;
        // Merge only after validation. A reset can make room for a paint
        // later or earlier in the same batch, even at the hard limit.
        let mut next = Vec::with_capacity(count);
        let mut old = self.rows.as_slice();
        for row in batch {
            let at = old.partition_point(|entry| entry.key < row.key);
            next.extend_from_slice(&old[..at]);
            old = &old[at..];
            if old.first().is_some_and(|entry| entry.key == row.key) {
                old = &old[1..];
            }
            if row.code != RESET {
                next.push(row);
            }
        }
        next.extend_from_slice(old);
        debug_assert_eq!(next.len(), count);
        Ok(next)
    }

    fn change_one(&mut self, row: Row) -> Result<()> {
        match self.rows.binary_search_by_key(&row.key, |r| r.key) {
            Ok(at) if row.code == RESET => {
                self.rows.remove(at);
            }
            Ok(at) => self.rows[at] = row,
            Err(_) if row.code == RESET => {}
            Err(at) => {
                let max = self.limits.max_edits;
                check_limit("edits", self.len() + 1, max)?;
                if self.len() == self.rows.capacity() {
                    let capacity = (self.len() * 2).max(1).min(max);
                    self.rows.reserve_exact(capacity - self.len());
                }
                self.rows.insert(at, row);
            }
        }
        Ok(())
    }
}
