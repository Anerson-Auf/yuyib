use std::{error::Error, fmt, io};
use yuyib_assets::YPackError;

/// Причина отклонения транзакции, окна или сохранения.
#[derive(Debug)]
pub enum ChunkEditError {
    /// Изменения относятся к другому каталогу подготовленной карты.
    WrongMap,
    /// То же содержимое открыто другим читателем или повторно загружено в поток.
    WrongGeneration,
    /// Поток закрыт.
    Closed,
    /// Неподдерживаемая версия записей.
    Schema(u32),
    /// Визуальный слой отсутствует.
    Layer {
        /// Полученный индекс.
        layer: u32,
        /// Число визуальных слоёв.
        layers: usize,
    },
    /// Выход за пределы общего списка регионов.
    Region {
        /// Полученный индекс.
        region: u32,
        /// Число доступных регионов.
        regions: usize,
    },
    /// Несколько команд или записей для одного адреса.
    Duplicate {
        /// Мировые координаты.
        cell: [i32; 2],
        /// Индекс визуального слоя или `None` для проходимости.
        layer: Option<u32>,
    },
    /// Превышение границы формата или лимита приложения.
    Limit {
        /// Имя бюджета.
        field: &'static str,
        /// Запрошенное значение.
        actual: usize,
        /// Действующая граница.
        limit: usize,
    },
    /// Повреждённая или неполная запись.
    Invalid(&'static str),
    /// Ошибка записи контейнера или чтения его индекса.
    Pack(YPackError),
    /// Ошибка чтения сохранения.
    Io(io::Error),
}

impl From<YPackError> for ChunkEditError {
    fn from(error: YPackError) -> Self {
        Self::Pack(error)
    }
}

impl From<io::Error> for ChunkEditError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl fmt::Display for ChunkEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongMap => f.write_str("chunk edits belong to a different map directory"),
            Self::WrongGeneration => {
                f.write_str("chunk edits belong to a different reader generation")
            }
            Self::Closed => f.write_str("cannot edit a closed chunk stream"),
            Self::Schema(version) => write!(f, "unsupported chunk edit schema {version}"),
            Self::Layer { layer, layers } => {
                write!(f, "chunk edit layer {layer} outside 0..{layers}")
            }
            Self::Region { region, regions } => {
                write!(f, "chunk edit region {region} outside 0..{regions}")
            }
            Self::Duplicate {
                cell,
                layer: Some(i),
            } => write!(f, "duplicate tile edit at {cell:?} in layer {i}"),
            Self::Duplicate { cell, layer: None } => {
                write!(f, "duplicate collision edit at {cell:?}")
            }
            Self::Limit {
                field,
                actual,
                limit,
            } => write!(f, "chunk edit {field} exceeds limit ({actual} > {limit})"),
            Self::Invalid(reason) => write!(f, "invalid chunk edits: {reason}"),
            Self::Pack(error) => error.fmt(f),
            Self::Io(error) => error.fmt(f),
        }
    }
}

impl Error for ChunkEditError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Pack(error) => Some(error),
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}
