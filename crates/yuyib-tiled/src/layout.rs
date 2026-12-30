//! Общие метаданные `LDtk` для импортёра и готовых пакетов.

use serde::Deserialize;

pub(super) const NAME: &str = "ldtk.project";
pub(super) const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "+grid.1");

// Keep the one-level importer compatible with projects larger than a world pack.
pub(super) const WORLD_LEVELS: usize = 64;
pub(super) const WORLD_LEVEL_CELLS: usize = 1_048_576;

/// Значение `worldLayout` в проекте `LDtk`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum LdtkWorldLayoutKind2d {
    /// Свободное размещение.
    Free,
    /// Уровни на общей сетке.
    GridVania,
    /// Уровни в одну строку.
    LinearHorizontal,
    /// Уровни в один столбец.
    LinearVertical,
    /// Неизвестный тип раскладки, сохранённый для диагностики.
    Unknown,
}

/// Запись `__neighbours` уровня `LDtk`.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LdtkLevelNeighbour2d {
    /// Идентификатор соседнего уровня (`levelIid`).
    pub level_iid: String,
    /// Направление из проекта, например `n`, `se` или `<`.
    pub dir: String,
}

/// Положение уровня в мире. Тайлы хранятся отдельно.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LdtkLevelPlacement2d {
    /// Имя уровня (`identifier`).
    pub identifier: String,
    /// Постоянный идентификатор уровня (`iid`).
    pub iid: String,
    /// Начало уровня в мировых пикселях (`worldX`, `worldY`).
    pub world_px: [i32; 2],
    /// Размер в пикселях (`pxWid`, `pxHei`).
    pub size_px: [u32; 2],
    /// Связи с соседями (`__neighbours`).
    pub neighbours: Vec<LdtkLevelNeighbour2d>,
}

/// Раскладка мира проекта.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LdtkWorld2d {
    /// Способ размещения уровней (`worldLayout`).
    pub layout: LdtkWorldLayoutKind2d,
    /// Положение каждого уровня в порядке проекта.
    pub levels: Vec<LdtkLevelPlacement2d>,
}
