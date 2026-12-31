use std::{error::Error, fmt};

use super::{AssetLoadSubmitError, ChunkError, ChunkRequest, MAX_CHUNKS_PER_TASK};

/// Ошибки постановки запроса и получения окна. Ни одна не публикует часть карты.
#[derive(Debug)]
pub enum ChunkStreamError {
    /// Поток закрыт вызовом [`close`](super::ChunkStream::close).
    Closed,
    /// Лимит чанков за задачу вне допустимого диапазона.
    InvalidBudget(usize),
    /// Поколения и номера запросов не переиспользуются при переполнении.
    IdExhausted,
    /// Камера, координаты или объём запроса недопустимы. Старый запрос сохранён.
    InvalidWindow(ChunkError),
    /// Пул не принял задачу. Запрос сохранён для следующего опроса.
    Submit(AssetLoadSubmitError),
    /// Пул принял, затем удалил задачу без результата.
    TaskDropped(ChunkRequest),
    /// Паника при работе с читателем. Нужен новый [`ChunkMap`](super::ChunkMap).
    WorkerPanicked {
        /// Поколение, чей читатель больше нельзя использовать.
        generation: u64,
    },
    /// Ошибка сборки актуального окна. Проверенные чанки могут остаться в кэше.
    Read {
        /// Неудавшийся запрос.
        request: ChunkRequest,
        /// Ошибка чтения, проверки данных или построения окна.
        source: ChunkError,
    },
}

impl fmt::Display for ChunkStreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("chunk stream is closed"),
            Self::InvalidBudget(value) => {
                write!(
                    f,
                    "expected 1..={MAX_CHUNKS_PER_TASK} chunks per task, got {value}"
                )
            }
            Self::IdExhausted => f.write_str("chunk stream request or generation ID exhausted"),
            Self::InvalidWindow(error) => error.fmt(f),
            Self::Submit(error) => write!(f, "cannot submit chunk task: {error}"),
            Self::TaskDropped(request) => write!(f, "chunk task dropped for {request:?}"),
            Self::WorkerPanicked { generation } => {
                write!(
                    f,
                    "chunk reader panicked in generation {generation}, replace the map"
                )
            }
            Self::Read { request, source } => write!(f, "cannot load {request:?}: {source}"),
        }
    }
}

impl Error for ChunkStreamError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidWindow(error) | Self::Read { source: error, .. } => Some(error),
            Self::Submit(error) => Some(error),
            _ => None,
        }
    }
}
