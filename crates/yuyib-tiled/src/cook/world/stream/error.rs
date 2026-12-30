use std::{error::Error, fmt, io};

use super::{AssetLoadSubmitError, WorldError, WorldRequest};
use crate::cook::MapCookError;

/// Ошибка каталога, перехода или выполнения задачи. Активный этаж сохраняется.
#[derive(Debug)]
pub enum WorldStreamError {
    /// Ошибка открытия или чтения записи.
    Io(io::Error),
    /// Ограничения, целостность мира, привязка текстур и карт.
    World(WorldError),
    /// Очередь хоста не приняла задачу. Следующий опрос повторит попытку.
    Submit(AssetLoadSubmitError),
    /// Принятая задача снята с очереди. `None` означает фоновую выгрузку.
    TaskDropped(Option<WorldRequest>),
    /// Паника в задаче. Для продолжения откройте читатель заново.
    WorkerPanicked,
    /// Поток закрыт.
    Closed,
    /// Номера запросов исчерпаны.
    IdExhausted,
}

impl From<io::Error> for WorldStreamError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<WorldError> for WorldStreamError {
    fn from(error: WorldError) -> Self {
        Self::World(error)
    }
}

impl From<MapCookError> for WorldStreamError {
    fn from(error: MapCookError) -> Self {
        Self::World(error.into())
    }
}

impl fmt::Display for WorldStreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "reading LDtk world: {error}"),
            Self::World(error) => error.fmt(f),
            Self::Submit(error) => write!(f, "cannot submit LDtk world task: {error}"),
            Self::TaskDropped(request) => write!(f, "LDtk task dropped for {request:?}"),
            Self::WorkerPanicked => f.write_str("LDtk world reader panicked, reopen the pack"),
            Self::Closed => f.write_str("LDtk world stream closed"),
            Self::IdExhausted => f.write_str("LDtk world request ID exhausted"),
        }
    }
}

impl Error for WorldStreamError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::World(error) => Some(error),
            _ => None,
        }
    }
}
