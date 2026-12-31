//! Разреженные правки этажей. Снимок каждого изменённого этажа живёт независимо
//! от сетки, текстур и задачи привязки.

mod save;

use std::{
    error::Error,
    fmt,
    io::{Read, Seek},
    sync::Arc,
};

use super::{Catalog, ChunkEdits, LdtkWorldStream, WorldRequest, WorldStreamError};
use crate::cook::chunks::edits::ChunkEditError;
/// Команды для локальных клеток этажа и общий бюджет на весь мир.
pub use crate::cook::chunks::edits::{ChunkEdit as LevelEdit, ChunkEditLimits as WorldEditLimits};

type Result<T> = std::result::Result<T, WorldEditError>;

/// Ошибка правки, выбора или восстановления мира.
#[derive(Debug)]
pub enum WorldEditError {
    /// Набор относится к другой раскладке или другому содержимому этажей.
    WrongWorld,
    /// Тот же мир открыт заново. Переносите данные через сохранение.
    WrongGeneration,
    /// Для изменения нужна выданная сетка этажа.
    NotResident,
    /// Ошибка команды или бюджета.
    Edit(ChunkEditError),
    /// Ошибка чтения мира или запроса.
    Stream(WorldStreamError),
    /// Повреждённое или несовместимое сохранение.
    Invalid(&'static str),
}

impl From<ChunkEditError> for WorldEditError {
    fn from(error: ChunkEditError) -> Self {
        Self::Edit(error)
    }
}

impl From<WorldStreamError> for WorldEditError {
    fn from(error: WorldStreamError) -> Self {
        Self::Stream(error)
    }
}

impl fmt::Display for WorldEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongWorld => f.write_str("LDtk edits belong to another world"),
            Self::WrongGeneration => f.write_str("LDtk edits belong to another reader generation"),
            Self::NotResident => f.write_str("LDtk level must be resident before editing"),
            Self::Edit(e) => write!(f, "LDtk level edit: {e}"),
            Self::Stream(e) => e.fmt(f),
            Self::Invalid(reason) => write!(f, "invalid LDtk edits: {reason}"),
        }
    }
}

impl Error for WorldEditError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Edit(e) => Some(e),
            Self::Stream(e) => Some(e),
            _ => None,
        }
    }
}

/// Правки одного открытия мира. Не удерживают читатель, этажи и атласы.
/// Для переноса в другой процесс используйте [`Self::entry`] или [`Self::encode`].
#[derive(Clone)]
pub struct LdtkWorldEdits {
    catalog: Arc<Catalog>,
    limits: WorldEditLimits,
    pub(super) floors: Vec<Option<Arc<ChunkEdits>>>,
    count: usize,
}

impl LdtkWorldEdits {
    fn new(catalog: &Arc<Catalog>, limits: WorldEditLimits) -> Result<Self> {
        limits.validate()?;
        Ok(Self {
            catalog: Arc::clone(catalog),
            limits,
            floors: vec![None; catalog.levels.len()],
            count: 0,
        })
    }

    fn check(&self, catalog: &Arc<Catalog>) -> Result<()> {
        if Arc::ptr_eq(&self.catalog, catalog) {
            Ok(())
        } else if self.catalog.world_id != catalog.world_id {
            Err(WorldEditError::WrongWorld)
        } else {
            Err(WorldEditError::WrongGeneration)
        }
    }

    /// Отпечаток раскладки и упорядоченных YMAP, включая ссылки на атласы.
    #[must_use]
    pub fn world_id(&self) -> &str {
        &self.catalog.world_id
    }

    /// Число плиток и изменений проходимости во всём мире.
    #[must_use]
    pub fn len(&self) -> usize {
        self.count
    }

    /// Нет сохранённых изменений.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Сброс всех этажей. Повторите запрос для обновления показанных сеток.
    pub fn clear(&mut self) {
        self.floors.fill(None);
        self.count = 0;
    }

    /// Атомарно применяет команды к активному или подготовленному этажу.
    /// Координаты локальные для сетки слоя, порядок слоёв задан `layers(iid).names`.
    /// Для показа новой версии вызовите [`LdtkWorldStream::request_with_edits`].
    ///
    /// # Errors
    /// Чужое открытие, недоступный этаж, неверный адрес, повтор или превышение бюджета.
    pub fn apply_batch<R: Read + Seek + Send + 'static>(
        &mut self,
        stream: &LdtkWorldStream<R>,
        iid: &str,
        commands: &[LevelEdit],
    ) -> Result<()> {
        self.update(stream, iid, commands).map(drop)
    }

    pub(super) fn update<R: Read + Seek + Send + 'static>(
        &mut self,
        stream: &LdtkWorldStream<R>,
        iid: &str,
        commands: &[LevelEdit],
    ) -> Result<bool> {
        self.check(&stream.catalog)?;
        if stream.worker.is_none() {
            return Err(WorldStreamError::Closed.into());
        }
        super::check_name(iid).map_err(WorldStreamError::from)?;
        let index = stream.index(iid).ok_or_else(|| {
            WorldStreamError::World(super::WorldError::UnknownIid(iid.to_owned()))
        })?;
        let loaded = stream.level(iid).ok_or(WorldEditError::NotResident)?;
        let level = loaded.levels.active().ok_or(WorldEditError::NotResident)?;
        let layers = loaded.layers(iid).ok_or(WorldEditError::NotResident)?;
        if commands.is_empty() {
            return Ok(false);
        }
        let empty;
        let old = match &self.floors[index] {
            Some(data) => data.as_ref(),
            None => {
                empty = ChunkEdits::level(
                    level.map.grid(),
                    layers.names.len(),
                    level.map.regions().len(),
                    self.limits,
                )?;
                &empty
            }
        };
        let other = self.count - old.len();
        let next = old.edited_level(commands, self.limits.max_edits - other)?;
        let changed = !next.same_rows(old);
        if changed {
            self.count = other + next.len();
            self.floors[index] = (!next.is_empty()).then(|| Arc::new(next));
        }
        Ok(changed)
    }
}

impl<R: Read + Seek + Send + 'static> LdtkWorldStream<R> {
    /// Новый набор с общим для всех этажей лимитом. Не читает файл.
    ///
    /// # Errors
    /// Поток закрыт или превышены жёсткие границы.
    pub fn edits(&self, limits: WorldEditLimits) -> Result<LdtkWorldEdits> {
        if self.worker.is_none() {
            return Err(WorldStreamError::Closed.into());
        }
        LdtkWorldEdits::new(&self.catalog, limits)
    }

    /// Запрашивает снимок с правками. Можно передать пустой список для выгрузки.
    /// Дальнейшие команды попадут только в следующий запрос.
    ///
    /// # Errors
    /// Чужой набор или ошибка [`Self::request`]. Предыдущий выбор остаётся доступным.
    pub fn request_with_edits(
        &mut self,
        iids: &[&str],
        edits: &LdtkWorldEdits,
    ) -> Result<WorldRequest> {
        edits.check(&self.catalog)?;
        Ok(self.select(iids, Some(edits))?)
    }
}
