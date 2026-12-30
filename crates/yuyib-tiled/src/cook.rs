#![cfg_attr(feature = "source-import", doc = include_str!("cook/README.md"))]
#![cfg_attr(
    not(feature = "source-import"),
    doc = "Чтение YMAP и проверка манифестов без исходников. См. [atlas], [chunks] и [world]."
)]

pub mod atlas;
#[cfg(feature = "source-import")]
mod cache;
pub mod chunks;
mod decode;
mod encode;
mod manifest;
mod pack;
mod validate;
pub mod world;

#[cfg(feature = "source-import")]
pub use cache::{CookedMap, MapSelection, cook_map, cook_map_cached};
pub use manifest::decode_artifact;

use std::{error::Error, fmt};
#[cfg(feature = "source-import")]
use yuyib_assets::CookCacheError;
use yuyib_assets::{AssetCooker, CookContext, CookerIdentity};

use crate::{ImportedTiledMap, TiledObjectAlignment2d as Alignment};
#[cfg(feature = "source-import")]
use crate::{TiledImportError, TiledImportLimitsError};

/// Версия двоичного представления карты.
pub const MAP_COOK_SCHEMA: u32 = 1;
/// Идентификатор общего формата готовых карт Tiled и `LDtk`.
pub const MAP_COOKER_ID: &str = "yuyib.tiled.map";
/// Верхняя граница размера одного артефакта вместе с заголовком.
pub const MAX_COOKED_MAP_BYTES: usize = 128 * 1024 * 1024;

// Ordering is part of schema 1, independent of Rust enum discriminants.
const ALIGNMENTS: [Alignment; 9] = [
    Alignment::TopLeft,
    Alignment::Top,
    Alignment::TopRight,
    Alignment::Left,
    Alignment::Center,
    Alignment::Right,
    Alignment::BottomLeft,
    Alignment::Bottom,
    Alignment::BottomRight,
];

const MAGIC: &[u8; 4] = b"YMAP";
const HASH_LEN: usize = b"blake3:".len() + 64;
const HEADER_LEN: usize = 12 + HASH_LEN;
const MAX_TILESETS: usize = 64;
pub(super) const MAX_REGIONS: usize = 262_144;
const MAX_LAYERS: usize = 256;
const MAX_OBJECTS: usize = 32_768;
const MAX_PROPERTIES: usize = 131_072;
const MAX_OBJECT_PROPERTIES: usize = 256;
const MAX_TEXT: usize = 8 * 1024 * 1024;
const MAX_STRING: usize = 65_536;
const MAX_URI: usize = 4096;
const MAX_ANIMATIONS: usize = MAX_TILESETS * crate::MAX_ANIMATED_TILES;
const MAX_BIND_ITEMS: usize = 4 * 1024 * 1024;

type Result<T> = std::result::Result<T, MapCookError>;

/// Ошибка импорта, сборки, кэша или проверки готовой карты.
#[derive(Debug)]
pub enum MapCookError {
    /// Неподдерживаемая версия в заголовке или манифесте.
    Schema(u32),
    /// Неполное поле или массив.
    Truncated,
    /// Контрольная сумма тела не совпала с заголовком.
    Checksum,
    /// Нарушен инвариант формата.
    Invalid(&'static str),
    /// Превышен бюджет, независимо от настроек импортёра.
    Limit {
        /// Название ресурса.
        field: &'static str,
        /// Полученное значение.
        actual: usize,
        /// Верхняя граница включительно.
        limit: usize,
    },
    #[cfg(feature = "source-import")]
    /// Хост не передал данные обязательной зависимости.
    MissingDependency(String),
    #[cfg(feature = "source-import")]
    /// Один URI указан несколько раз.
    DuplicateDependency(String),
    #[cfg(feature = "source-import")]
    /// Неверные параметры импорта.
    Limits(TiledImportLimitsError),
    #[cfg(feature = "source-import")]
    /// Ошибка исходного документа.
    Import(TiledImportError),
    #[cfg(feature = "source-import")]
    /// Ошибка штатного кэша.
    Cache(CookCacheError),
    /// Ошибка формата или целостности пакета.
    Pack(yuyib_assets::YPackError),
}

impl fmt::Display for MapCookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Schema(found) => write!(f, "map schema {found}, expected {MAP_COOK_SCHEMA}"),
            Self::Truncated => f.write_str("truncated cooked map"),
            Self::Checksum => f.write_str("cooked map checksum mismatch"),
            Self::Invalid(reason) => write!(f, "invalid cooked map: {reason}"),
            Self::Limit {
                field,
                actual,
                limit,
            } => write!(f, "map {field} {actual} exceeds limit {limit}"),
            #[cfg(feature = "source-import")]
            Self::MissingDependency(uri) => write!(f, "missing map dependency {uri:?}"),
            #[cfg(feature = "source-import")]
            Self::DuplicateDependency(uri) => write!(f, "duplicate map dependency {uri:?}"),
            #[cfg(feature = "source-import")]
            Self::Limits(error) => error.fmt(f),
            #[cfg(feature = "source-import")]
            Self::Import(error) => error.fmt(f),
            #[cfg(feature = "source-import")]
            Self::Cache(error) => error.fmt(f),
            Self::Pack(error) => error.fmt(f),
        }
    }
}

impl Error for MapCookError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            #[cfg(feature = "source-import")]
            Self::Limits(error) => Some(error),
            #[cfg(feature = "source-import")]
            Self::Import(error) => Some(error),
            #[cfg(feature = "source-import")]
            Self::Cache(error) => Some(error),
            Self::Pack(error) => Some(error),
            _ => None,
        }
    }
}

// Three low bits store the Tiled flip flags. Zero remains the empty cell.
fn cell_bytes(regions: usize) -> usize {
    match regions {
        0..=31 => 1,
        32..=8191 => 2,
        _ => 4,
    }
}

fn valid_hash(text: &[u8]) -> bool {
    text.len() == HASH_LEN
        && text.strip_prefix(b"blake3:").is_some_and(|hex| {
            hex.iter()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
        })
}

fn limit(field: &'static str, actual: usize, limit: usize) -> Result<()> {
    if actual > limit {
        return Err(MapCookError::Limit {
            field,
            actual,
            limit,
        });
    }
    Ok(())
}

/// Кодирует уже импортированную карту без доступа к файлам и текстурам.
#[derive(Clone, Debug, Default)]
pub struct MapCooker {
    manifest_hash: Option<String>,
}

impl AssetCooker<ImportedTiledMap, Vec<u8>> for MapCooker {
    type Error = MapCookError;

    fn identity(&self) -> CookerIdentity {
        CookerIdentity::new(MAP_COOKER_ID, env!("CARGO_PKG_VERSION"))
    }

    fn cook(&self, input: &ImportedTiledMap, _: &CookContext) -> Result<Vec<u8>> {
        encode::map(input, self.manifest_hash.as_deref())
    }
}

/// Сохраняет карту без манифеста. Для дискового кэша см. `cook_map_cached` при включённом `source-import`.
///
/// # Errors
/// Возвращает [`MapCookError`] при нарушении бюджета или инвариантов карты.
pub fn encode_map(map: &ImportedTiledMap) -> Result<Vec<u8>> {
    MapCooker::default().cook(map, &CookContext::default())
}

/// Восстанавливает карту только из байтов. Привязка текстур остаётся у хоста.
///
/// # Errors
/// Возвращает [`MapCookError`] при несовместимой версии, повреждении или превышении бюджета.
pub fn decode_map(bytes: &[u8]) -> Result<ImportedTiledMap> {
    decode::map(bytes, None)
}
