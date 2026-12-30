//! Версионированное состояние уровня поверх исходных карт. Файлами владеет приложение.

use std::{collections::BTreeMap, fmt};

use super::{Cell, Change, LoadedLevel, TileEditLimits2d, TileLevel2d, TileLevels2d};

mod format;

#[cfg(test)]
mod tests;

/// Ограничения на регистрацию исходных карт, правки и обмен данными.
/// Ноль запрещает соответствующую работу.
///
#[doc = include_str!("save/format.md")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileSaveLimits2d {
    /// Число загруженных уровней, включая скрытые.
    pub max_levels: usize,
    /// Длина одного ID в байтах UTF-8.
    pub max_id_bytes: usize,
    /// Общее число клеток во всех исходных картах.
    pub max_source_cells: usize,
    /// Общее число областей текстур на всех картах.
    pub max_regions: usize,
    /// Число отличий от исходной сетки на одном уровне, независимо от глубины undo.
    pub max_edits_per_level: usize,
    /// Сумма уже применённых и загружаемых отличий всех уровней, включая совпавшие.
    pub max_restore_work: usize,
    /// Размер всего блока с заголовком и контрольной суммой.
    pub max_bytes: usize,
}

impl Default for TileSaveLimits2d {
    fn default() -> Self {
        Self {
            max_levels: 1024,
            max_id_bytes: 1024,
            max_source_cells: 64 * 1024 * 1024,
            max_regions: 1024 * 1024,
            max_edits_per_level: 256 * 1024,
            max_restore_work: 4 * 1024 * 1024,
            max_bytes: 16 * 1024 * 1024,
        }
    }
}

/// Причина отказа при регистрации карты, сохранении или восстановлении.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileSaveError2d {
    /// Набор создан без [`TileLevels2d::with_saves`].
    Disabled,
    /// Превышен один из бюджетов [`TileSaveLimits2d`].
    Limit {
        /// Название поля в [`TileSaveLimits2d`].
        field: &'static str,
        /// Запрошено единиц.
        required: usize,
        /// Разрешено единиц.
        maximum: usize,
    },
    /// Размер или индекс не представим в памяти или схеме.
    Overflow,
    /// Не удалось зарезервировать буфер.
    Allocation,
    /// Неверная сигнатура блока.
    BadMagic,
    /// Неизвестная версия формата.
    UnsupportedVersion(u32),
    /// Приложение указало другую ревизию исходного контента.
    RevisionMismatch(u64),
    /// Неверное число уровней или неизвестный ID.
    LevelSetMismatch,
    /// Пустой ID или неверный UTF-8.
    InvalidId,
    /// Повторный ID уровня.
    DuplicateId,
    /// Нарушен порядок ID или линейных индексов.
    OutOfOrder,
    /// Исходная геометрия, атлас или клетки уровня изменились. Индекс в порядке регистрации.
    SourceMismatch(usize),
    /// Выбрано несколько активных уровней.
    MultipleActive,
    /// Активен скрытый уровень.
    HiddenActive,
    /// Неизвестные флаги или индекс плитки у пустой клетки.
    InvalidFlags,
    /// Повторный линейный индекс клетки.
    DuplicateCell(u32),
    /// Записей больше, чем клеток на уровне.
    TooManyCells(u32),
    /// Линейный индекс вне сетки.
    InvalidCell(u32),
    /// Индекс плитки отсутствует в атласе.
    InvalidTile(u32),
    /// Линейный индекс записан без отличий от исходной карты.
    RedundantCell(u32),
    /// Блок оборван.
    Truncated,
    /// Данные после последней записи.
    TrailingBytes,
    /// Не совпала контрольная сумма блока.
    Checksum,
}

impl fmt::Display for TileSaveError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disabled => f.write_str("tile saves are disabled"),
            Self::Limit {
                field,
                required,
                maximum,
            } => write!(f, "tile save {field} needs {required}, limit is {maximum}"),
            Self::Overflow => f.write_str("tile save size or index overflow"),
            Self::Allocation => f.write_str("tile save buffer allocation failed"),
            Self::BadMagic => f.write_str("invalid tile save signature"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported tile save version {v}"),
            Self::RevisionMismatch(v) => write!(f, "unexpected tile content revision {v}"),
            Self::LevelSetMismatch => f.write_str("saved and loaded level IDs differ"),
            Self::InvalidId => f.write_str("invalid saved level ID"),
            Self::DuplicateId => f.write_str("duplicate saved level ID"),
            Self::OutOfOrder => f.write_str("tile save records out of order"),
            Self::SourceMismatch(i) => write!(f, "source of level {i} has changed"),
            Self::MultipleActive => f.write_str("multiple active levels in tile save"),
            Self::HiddenActive => f.write_str("active saved level is hidden"),
            Self::InvalidFlags => f.write_str("invalid tile save flags"),
            Self::DuplicateCell(i) => write!(f, "duplicate saved cell {i}"),
            Self::TooManyCells(n) => write!(f, "{n} saved cells exceed map area"),
            Self::InvalidCell(i) => write!(f, "saved cell {i} outside map"),
            Self::InvalidTile(i) => write!(f, "saved tile {i} outside atlas"),
            Self::RedundantCell(i) => write!(f, "saved cell {i} equals source"),
            Self::Truncated => f.write_str("truncated tile save"),
            Self::TrailingBytes => f.write_str("trailing bytes in tile save"),
            Self::Checksum => f.write_str("tile save checksum mismatch"),
        }
    }
}

impl std::error::Error for TileSaveError2d {}

type Result<T> = std::result::Result<T, TileSaveError2d>;

fn check(field: &'static str, required: usize, maximum: usize) -> Result<()> {
    if required > maximum {
        Err(TileSaveError2d::Limit {
            field,
            required,
            maximum,
        })
    } else {
        Ok(())
    }
}

#[derive(Debug)]
pub(super) struct Policy {
    revision: u64,
    limits: TileSaveLimits2d,
}

impl Policy {
    pub(super) fn check_source(&self, level: &TileLevel2d, levels: &[LoadedLevel]) -> Result<()> {
        let limits = self.limits;
        let count = levels
            .len()
            .checked_add(1)
            .ok_or(TileSaveError2d::Overflow)?;
        check("max_levels", count, limits.max_levels)?;
        check("max_id_bytes", level.id.len(), limits.max_id_bytes)?;
        for n in [count, level.id.len(), level.map.tiles.len()] {
            u32::try_from(n).map_err(|_| TileSaveError2d::Overflow)?;
        }
        let mut cells = level.map.tiles.len();
        let mut regions = level.map.regions.len();
        for entry in levels {
            cells = cells
                .checked_add(entry.level.map.tiles.len())
                .ok_or(TileSaveError2d::Overflow)?;
            regions = regions
                .checked_add(entry.level.map.regions.len())
                .ok_or(TileSaveError2d::Overflow)?;
        }
        check("max_source_cells", cells, limits.max_source_cells)?;
        check("max_regions", regions, limits.max_regions)
    }

    pub(super) fn baseline(&self, level: &TileLevel2d) -> Baseline {
        Baseline {
            fingerprint: format::source_fingerprint(level),
            originals: BTreeMap::new(),
            maximum: self.limits.max_edits_per_level,
        }
    }
}

// Исходное значение нужно лишь пока клетка отличается. Вытеснение шага
// из истории не должно стирать изменение из следующего сохранения.
#[derive(Debug)]
pub(super) struct Baseline {
    fingerprint: u64,
    originals: BTreeMap<usize, Cell>,
    maximum: usize,
}

impl Baseline {
    pub(super) fn fits(&self, level: &TileLevel2d, changes: &[Change]) -> bool {
        if changes.len() <= self.maximum - self.originals.len() {
            return true;
        }
        // Считаем итог транзакции. Замена одной правки на другую допустима и при полном бюджете.
        let mut count = self.originals.len();
        for change in changes {
            let index = level.index_of(change.cell).expect("validated cell");
            match self.originals.get(&index) {
                Some(base) if *base == change.after => count -= 1,
                None => count += 1,
                Some(_) => {}
            }
        }
        count <= self.maximum
    }

    pub(super) fn update(&mut self, index: usize, before: Cell, after: Cell) {
        if *self.originals.entry(index).or_insert(before) == after {
            self.originals.remove(&index);
        }
    }
}

impl TileLevels2d {
    /// Версия двоичного блока [`Self::save_edits`].
    pub const SAVE_VERSION: u32 = 1;

    /// Создаёт набор, который запоминает отличия от карт на момент `insert`.
    /// Ревизия принадлежит приложению. Измените её при смене назначения
    /// индексов атласа, рисунков текстур или описаний анимаций.
    ///
    /// Регистрация один раз читает все клетки и области текстур. При правке
    /// сохраняются только исходные значения изменённых клеток. Без этого
    /// конструктора расходы на индекс исходных значений отсутствуют.
    /// См. [формат блока и бюджеты](TileSaveLimits2d).
    ///
    /// ```
    /// # use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
    /// # use yuyib_assets::Assets;
    /// # use yuyib_game_2d::{TileMapComposer2d, TileLevel2d};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # let mut textures = Assets::new();
    /// # let size = TextureSize::new(8, 8)?;
    /// # let handle = textures.insert(Texture::new(size));
    /// # let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
    /// # let (map, collision) = TileMapComposer2d::new([2, 1], [8.0; 2], vec![region])?.build()?;
    /// # let original = TileLevel2d { id: "west".into(), name: "Зал".into(), map, collision };
    /// use yuyib_game_2d::{TileLevels2d, TileStamp2d};
    /// let mut levels = TileLevels2d::with_saves(7, Default::default(), Default::default());
    /// levels.insert(original.clone())?;
    /// levels.activate("west")?;
    /// let mut edit = levels.edit()?;
    /// edit.paint([1, 0], TileStamp2d::filled(0, true))?;
    /// edit.commit()?;
    /// let bytes = levels.save_edits()?;
    ///
    /// let mut fresh = TileLevels2d::with_saves(7, Default::default(), Default::default());
    /// fresh.insert(original)?;
    /// fresh.restore_edits(&bytes)?;
    /// assert!(fresh.active().unwrap().cell([1, 0]).unwrap().solid);
    /// assert!(fresh.undo()?.is_none());
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn with_saves(
        source_revision: u64,
        edit_limits: TileEditLimits2d,
        save_limits: TileSaveLimits2d,
    ) -> Self {
        Self {
            saves: Some(Policy {
                revision: source_revision,
                limits: save_limits,
            }),
            ..Self::with_edit_limits(edit_limits)
        }
    }

    /// Возвращает самостоятельный блок со стабильными ID, видимостью, выбором
    /// уровня и отличиями клеток в порядке строк. Время анимации, история
    /// и дескрипторы текстур остаются в памяти. Порядок вставки карт не важен.
    ///
    /// # Errors
    ///
    /// Нужен [`Self::with_saves`]. До выделения буфера проверяет размер блока
    /// и бюджет загрузки на чистые карты.
    pub fn save_edits(&self) -> Result<Vec<u8>> {
        format::encode(self, self.saves.as_ref().ok_or(TileSaveError2d::Disabled)?)
    }

    /// Проверяет весь блок и заменяет правки, видимость и выбор для всех уровней.
    /// При успехе очищает undo и redo. Повторная загрузка снимает позднейшие
    /// правки. Текстуры и анимации берутся из зарегистрированных карт.
    ///
    /// # Errors
    ///
    /// При ошибке формата, версии, бюджета или несовместимости с исходными
    /// картами сохраняет прежние клетки, выбор, историю и версии для кэша.
    /// Контрольная сумма обнаруживает случайные повреждения. Подлинность
    /// данных проверяет приложение.
    pub fn restore_edits(&mut self, bytes: &[u8]) -> Result<()> {
        let policy = self.saves.as_ref().ok_or(TileSaveError2d::Disabled)?;
        let plan = format::decode(self, policy, bytes)?;
        self.active = None;
        for item in plan {
            let entry = &mut self.levels[item.index];
            if !item.changes.is_empty() {
                entry.apply(item.changes, false);
            }
            entry.history = Default::default();
            entry.level.map.visible = item.visible;
            if item.active {
                self.active = Some(item.index);
            }
        }
        Ok(())
    }
}
