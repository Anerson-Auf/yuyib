#![cfg_attr(feature = "source-import", doc = include_str!("world/README.md"))]
#![cfg_attr(
    not(feature = "source-import"),
    doc = "Открытие мира `LDtk` без исходного проекта и внешних документов."
)]
#![doc = include_str!("world/atlases.md")]

mod atlases;
mod bind;
mod pack;
pub mod stream;

#[cfg(feature = "source-import")]
pub use atlases::cook_ldtk_world_with_atlases;
pub use atlases::{LdtkAtlasWorldPack, MAX_WORLD_ATLAS_ENTRIES};
pub use bind::{LdtkLevelLayers2d, LdtkLevelPoint2d, LoadedLdtkLevels2d};
#[cfg(feature = "source-import")]
pub use pack::cook_ldtk_world;

use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, error::Error, fmt};
use yuyib_assets::{CookedArtifact, YPackError};
use yuyib_game_2d::{TileLevelError2d, TileNavError2d};

use super::{MapCookError, decode_artifact, limit};
use crate::{
    ImportedTiledMap, LdtkLevelPlacement2d, LdtkWorld2d, LdtkWorldLayoutKind2d, TiledBindError,
};

/// Версия записи раскладки. У карт собственная версия YMAP.
pub const WORLD_SCHEMA: u32 = 1;
/// Предел всего пакета в байтах, включая индекс и раскладку.
pub const MAX_WORLD_PACK_BYTES: usize = 32 * 1024 * 1024;
/// Максимальное число уровней в одном мире.
pub const MAX_WORLD_LEVELS: usize = crate::layout::WORLD_LEVELS;
/// Максимальное число этажей в одной операции привязки.
pub const MAX_LOADED_LEVELS: usize = 8;
/// Суммарный предел ячеек визуальных слоёв в одной операции привязки.
pub const MAX_LOADED_CELLS: usize = 4 * 1024 * 1024;

#[cfg(feature = "source-import")]
/// Предел исходного проекта и каждого отдельного документа уровня в байтах.
pub const MAX_WORLD_DOCUMENT_BYTES: usize = 4 * 1024 * 1024;
/// Предел суммарной длины выбранных записей YMAP в байтах.
pub const MAX_LOADED_MAP_BYTES: usize = 12 * 1024 * 1024;

const MAX_LEVEL_BYTES: usize = 8 * 1024 * 1024;
const MAX_LAYOUT_BYTES: usize = 128 * 1024;
const MAX_NAME_BYTES: usize = 256;
type Result<T> = std::result::Result<T, WorldError>;

/// Ошибки сборки, открытия и привязки мира.
#[derive(Debug)]
pub enum WorldError {
    /// Ошибка карты или превышение общего бюджета.
    Map(MapCookError),
    /// Повреждён контейнер ypack.
    Pack(YPackError),
    /// Ошибка метаданных раскладки.
    Layout(serde_json::Error),
    /// Несогласованные данные мира.
    Invalid(&'static str),
    /// Один и тот же ID встретился в проекте или запросе дважды.
    DuplicateIid(String),
    /// Неизвестный постоянный ID.
    UnknownIid(String),
    /// Ошибка уровня по его постоянному ID.
    Level(String, MapCookError),
    /// Не удалось разрешить текстуру по URI.
    Texture(String, &'static str),
    /// Ошибка привязки уровня.
    Bind(String, TiledBindError),
    /// Уровень отвергнут набором `TileLevels2d`.
    Grid(String, TileLevelError2d),
    /// Маска не соответствует навигационной сетке.
    Navigation(TileNavError2d),
}

impl From<MapCookError> for WorldError {
    fn from(error: MapCookError) -> Self {
        Self::Map(error)
    }
}

impl fmt::Display for WorldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Map(e) => e.fmt(f),
            Self::Pack(e) => e.fmt(f),
            Self::Layout(e) => write!(f, "invalid LDtk layout: {e}"),
            Self::Invalid(why) => write!(f, "invalid LDtk world: {why}"),
            Self::DuplicateIid(id) => write!(f, "duplicate LDtk level iid {id:?}"),
            Self::UnknownIid(id) => write!(f, "unknown LDtk level iid {id:?}"),
            Self::Level(id, e) => write!(f, "LDtk level {id:?}: {e}"),
            Self::Texture(uri, why) => write!(f, "texture {uri:?}: {why}"),
            Self::Bind(id, e) => write!(f, "binding LDtk level {id:?}: {e}"),
            Self::Grid(id, e) => write!(f, "placing LDtk level {id:?}: {e}"),
            Self::Navigation(e) => e.fmt(f),
        }
    }
}

impl Error for WorldError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Map(e) | Self::Level(_, e) => Some(e),
            Self::Pack(e) => Some(e),
            Self::Layout(e) => Some(e),
            Self::Bind(_, e) => Some(e),
            Self::Grid(_, e) => Some(e),
            Self::Navigation(e) => Some(e),
            _ => None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Directory {
    layout: LdtkWorld2d,
    depths: Vec<i32>,
    project_options: String,
}

struct LevelRecord {
    artifact: CookedArtifact,
    origin_px: [i32; 2],
    cells: usize,
}

/// Проверенная раскладка и записи YMAP.
/// Распакованные карты не накапливаются при переходах.
pub struct LdtkWorldPack {
    directory: Directory,
    records: Vec<LevelRecord>,
}

impl fmt::Debug for LdtkWorldPack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LdtkWorldPack")
            .field("layout", &self.directory.layout.layout)
            .field("levels", &self.records.len())
            .finish_non_exhaustive()
    }
}

impl LdtkWorldPack {
    /// Раскладка в порядке проекта, с исходными координатами и связями.
    #[must_use]
    pub fn layout(&self) -> &LdtkWorld2d {
        &self.directory.layout
    }

    fn index(&self, iid: &str) -> Option<usize> {
        self.layout()
            .levels
            .iter()
            .position(|level| level.iid == iid)
    }

    /// Начало этажа в пикселях. В линейной раскладке учитывается порядок уровней.
    #[must_use]
    pub fn origin_px(&self, iid: &str) -> Option<[i32; 2]> {
        self.index(iid).map(|i| self.records[i].origin_px)
    }

    /// Значение worldDepth. Этажи с одинаковыми координатами сохраняют разные ID.
    #[must_use]
    pub fn depth(&self, iid: &str) -> Option<i32> {
        self.index(iid).map(|i| self.directory.depths[i])
    }

    /// Декодирует только указанную карту в локальных координатах.
    ///
    /// # Errors
    /// Возвращает ошибку для неизвестного ID или некорректной карты.
    pub fn map(&self, iid: &str) -> Result<ImportedTiledMap> {
        self.decode(self.require_index(iid)?)
    }

    fn require_index(&self, iid: &str) -> Result<usize> {
        check_name(iid)?;
        self.index(iid)
            .ok_or_else(|| WorldError::UnknownIid(iid.to_owned()))
    }

    fn decode(&self, index: usize) -> Result<ImportedTiledMap> {
        decode_artifact(&self.records[index].artifact)
            .map_err(|error| WorldError::Level(self.layout().levels[index].iid.clone(), error))
    }
}

fn check_name(name: &str) -> Result<()> {
    limit("level name or iid bytes", name.len(), MAX_NAME_BYTES)?;
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err(WorldError::Invalid(
            "empty level name, iid or control character",
        ));
    }
    Ok(())
}

impl Directory {
    fn origins(&self) -> Result<Vec<[i32; 2]>> {
        use LdtkWorldLayoutKind2d as Kind;
        let levels = &self.layout.levels;
        limit("world levels", levels.len(), MAX_WORLD_LEVELS)?;
        if levels.is_empty() || levels.len() != self.depths.len() {
            return Err(WorldError::Invalid("missing levels or mismatched depths"));
        }
        let linear = match self.layout.layout {
            Kind::Free | Kind::GridVania => None,
            Kind::LinearHorizontal => Some(0),
            Kind::LinearVertical => Some(1),
            Kind::Unknown => return Err(WorldError::Invalid("unsupported layout")),
        };
        let mut ids = BTreeSet::new();
        let mut origins = Vec::with_capacity(levels.len());
        let mut next = 0i64;
        for level in levels {
            check_name(&level.identifier)?;
            check_name(&level.iid)?;
            if !ids.insert(level.iid.as_str()) {
                return Err(WorldError::DuplicateIid(level.iid.clone()));
            }
            let mut origin = level.world_px;
            if let Some(axis) = linear {
                origin = [0; 2];
                origin[axis] = i32::try_from(next)
                    .map_err(|_| WorldError::Invalid("linear origin overflow"))?;
                next += i64::from(level.size_px[axis]);
            }
            if level.size_px.contains(&0)
                || (0..2).any(|axis| {
                    origin[axis]
                        .checked_add_unsigned(level.size_px[axis] - 1)
                        .is_none()
                })
            {
                return Err(WorldError::Invalid("zero or overflowing level bounds"));
            }
            origins.push(origin);
        }
        for level in levels {
            limit(
                "neighbours per level",
                level.neighbours.len(),
                MAX_WORLD_LEVELS - 1,
            )?;
            let mut seen = BTreeSet::new();
            for link in &level.neighbours {
                check_name(&link.level_iid)?;
                if !ids.contains(link.level_iid.as_str()) {
                    return Err(WorldError::UnknownIid(link.level_iid.clone()));
                }
                if link.level_iid == level.iid || !seen.insert(&link.level_iid) {
                    return Err(WorldError::Invalid(
                        "repeated or self-referencing neighbour",
                    ));
                }
                if !matches!(
                    link.dir.as_str(),
                    "n" | "s" | "w" | "e" | "nw" | "ne" | "sw" | "se" | "<" | ">" | "o"
                ) {
                    return Err(WorldError::Invalid("unknown neighbour direction"));
                }
            }
        }
        Ok(origins)
    }
}

fn check_grid(level: &LdtkLevelPlacement2d, grid: [u32; 2], tile: [u32; 2]) -> Result<()> {
    if tile[0] != tile[1]
        || (0..2).any(|axis| grid[axis].checked_mul(tile[axis]) != Some(level.size_px[axis]))
    {
        return Err(WorldError::Level(
            level.iid.clone(),
            MapCookError::Invalid("level extent does not match tile grid"),
        ));
    }
    Ok(())
}
