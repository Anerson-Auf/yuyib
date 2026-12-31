#![doc = include_str!("stream/README.md")]

mod error;
mod worker;

use std::{
    io::{Read, Seek},
    sync::{Arc, Mutex},
    task::Poll,
};

use super::{
    ChunkAtlas, ChunkAtlasSet, ChunkError, ChunkFrame, ChunkMap, TiledRegion, Window, WindowLimits,
};
use worker::{Flight, Worker};

pub use error::ChunkStreamError;
pub use yuyib_assets::AssetLoadSubmitError;

/// Порция работы по умолчанию. Учитываются и попадания в кэш.
pub const DEFAULT_CHUNKS_PER_TASK: usize = 8;
/// Верхняя граница одной порции работы.
pub const MAX_CHUNKS_PER_TASK: usize = 64;

/// Одна конечная задача для `TaskPool::try_spawn`. Не вызывайте её в потоке кадра.
pub type ChunkJob = Box<dyn FnOnce() + Send + 'static>;

/// Идентификатор окна внутри одного [`ChunkStream`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkRequest {
    /// Поколение открытого пакета, начиная с единицы.
    pub generation: u64,
    /// Монотонный номер запроса, включая возвраты камеры в прежнее окно.
    pub id: u64,
    /// Полуоткрытая область в тайлах карты.
    pub region: TiledRegion,
}

/// Проверенное окно для замены видимой карты в потоке кадра.
#[derive(Debug)]
pub struct ChunkDelivery {
    /// Запрос, актуальный на момент выдачи.
    pub request: ChunkRequest,
    /// Данные для привязки и суммарные счётчики окна за все порции работы.
    pub frame: ChunkFrame,
}

/// Накопительные счётчики диспетчеризации с насыщением при переполнении.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChunkStreamStats {
    /// Задачи, принятые пулом, включая продолжения.
    pub submitted: u64,
    /// Запросы, вытесненные движением камеры до выдачи результата.
    pub superseded: u64,
    /// Завершения устаревших задач, отброшенные при опросе.
    pub discarded: u64,
    /// Отказы пула из-за заполненной очереди.
    pub full: u64,
    /// Полные окна, переданные приложению.
    pub delivered: u64,
}

/// Одна задача в пуле и один последний запрос. Пул и видимая карта принадлежат хосту.
pub struct ChunkStream<R> {
    pub(super) edit_target: Option<super::edits::Target>,
    atlases: Option<ChunkAtlasSet>,
    flight: Option<Flight>,
    worker: Option<Arc<Mutex<Worker<R>>>>,
    limits: WindowLimits,
    generation: u64,
    sequence: u64,
    pending: Option<ChunkRequest>,
    last: Option<ChunkRequest>,
    budget: usize,
    stats: ChunkStreamStats,
}

impl<R: Read + Seek + Send + 'static> ChunkMap<R> {
    /// Передаёт открытый пакет вместе с уже прогретым кэшем. Не создаёт потоков.
    #[must_use]
    pub fn into_stream(mut self) -> ChunkStream<R> {
        ChunkStream {
            edit_target: Some(self.catalog.target.clone()),
            atlases: self.take_atlases(),
            flight: None,
            limits: WindowLimits::from_reader(&self),
            worker: Some(Worker::shared(self, 1)),
            generation: 1,
            sequence: 0,
            pending: None,
            last: None,
            budget: DEFAULT_CHUNKS_PER_TASK,
            stats: ChunkStreamStats::default(),
        }
    }
}

impl<R: Read + Seek + Send + 'static> ChunkStream<R> {
    /// Все изображения текущего поколения остаются доступны при занятом читателе.
    #[must_use]
    pub fn atlases(&self) -> Option<&ChunkAtlasSet> {
        self.atlases.as_ref()
    }

    /// Передаёт набор без копирования. После [`Self::replace_map`] заберите новый набор.
    pub fn take_atlases(&mut self) -> Option<ChunkAtlasSet> {
        self.atlases.take()
    }

    /// Сжатый атлас текущего поколения только для карты с одним тайлсетом.
    /// Атлас остаётся на стороне хоста, опрос не захватывает блокировку читателя.
    #[must_use]
    pub fn atlas(&self) -> Option<&ChunkAtlas> {
        self.atlases()?.as_single()
    }

    /// Передаёт атлас без копирования. После [`Self::replace_map`] заберите
    /// текстуру нового поколения и примените её вместе с его первым окном.
    pub fn take_atlas(&mut self) -> Option<ChunkAtlas> {
        ChunkAtlasSet::take_single(&mut self.atlases)
    }

    /// Поколение текущей карты.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Последний запрос, для которого ещё нет результата.
    #[must_use]
    pub fn pending(&self) -> Option<ChunkRequest> {
        self.pending
    }

    /// Последнее успешно выданное окно текущего поколения.
    #[must_use]
    pub fn last_delivered(&self) -> Option<ChunkRequest> {
        self.last
    }

    /// Счётчики за время жизни потока, включая предыдущие поколения.
    #[must_use]
    pub fn stats(&self) -> ChunkStreamStats {
        self.stats
    }

    /// Нет запроса и не требуется опрашивать даже отменённую задачу.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.pending.is_none() && self.flight.is_none()
    }

    /// Задаёт число чанков на задачу, начиная со следующей отправки в пул.
    ///
    /// # Errors
    /// Поток закрыт либо размер порции вне `1..=MAX_CHUNKS_PER_TASK`.
    pub fn set_chunks_per_task(&mut self, count: usize) -> Result<(), ChunkStreamError> {
        self.ensure_open()?;
        if !(1..=MAX_CHUNKS_PER_TASK).contains(&count) {
            return Err(ChunkStreamError::InvalidBudget(count));
        }
        self.budget = count;
        Ok(())
    }

    /// Меняет карту без ожидания старой задачи. У нового пакета свои лимиты и кэш.
    /// Возвращает новое поколение. Место в пуле освободится после старой задачи.
    ///
    /// # Errors
    /// Поток закрыт либо исчерпаны номера поколений.
    pub fn replace_map(&mut self, mut reader: ChunkMap<R>) -> Result<u64, ChunkStreamError> {
        self.ensure_open()?;
        let generation = next(self.generation)?;
        self.cancel();
        self.generation = generation;
        self.last = None;
        self.edit_target = Some(reader.catalog.target.clone());
        self.atlases = reader.take_atlases();
        self.limits = WindowLimits::from_reader(&reader);
        self.worker = Some(Worker::shared(reader, generation));
        Ok(generation)
    }

    /// Обновляет окно по [`TiledRegion::from_camera`]. Повтор уже видимого
    /// окна снимает промежуточный запрос и не запускает повторную сборку.
    ///
    /// # Errors
    /// Некорректная камера либо ошибка [`Self::request`].
    pub fn update_camera(
        &mut self,
        center: [f64; 2],
        viewport: [f64; 2],
        tile_size: [f64; 2],
    ) -> Result<ChunkRequest, ChunkStreamError> {
        self.ensure_open()?;
        let region = TiledRegion::from_camera(center, viewport, tile_size)
            .map_err(|why| ChunkStreamError::InvalidWindow(ChunkError::Invalid(why)))?;
        if let Some(last) = self.last.filter(|last| last.region == region)
            && self.pending.is_none_or(|request| request.region != region)
        {
            self.supersede();
            return Ok(last);
        }
        self.request(region)
    }

    /// Заказывает окно в тайлах. Совпадающие активные запросы объединяются.
    /// После выдачи этим методом можно запросить те же данные снова.
    ///
    /// # Errors
    /// Поток закрыт, исчерпаны номера либо нарушены границы или бюджет окна.
    /// Ошибка не отменяет предыдущий запрос.
    pub fn request(&mut self, region: TiledRegion) -> Result<ChunkRequest, ChunkStreamError> {
        self.ensure_open()?;
        if let Some(pending) = self.pending.filter(|pending| pending.region == region) {
            return Ok(pending);
        }
        self.limits
            .check(region)
            .map_err(ChunkStreamError::InvalidWindow)?;
        self.sequence = next(self.sequence)?;
        self.supersede();
        let request = ChunkRequest {
            generation: self.generation,
            id: self.sequence,
            region,
        };
        self.pending = Some(request);
        Ok(request)
    }

    /// Один опрос из кадра. Проверяет готовность без ожидания и отправляет
    /// не более одной порции работы. `submit` должен неблокирующе принять
    /// задачу в пул либо вернуть ошибку, уничтожив задачу без запуска.
    ///
    /// # Errors
    /// Закрытие, отказ пула, потеря задачи, паника читателя или ошибка окна.
    /// После отказа пула можно повторить опрос в следующем кадре.
    pub fn poll(
        &mut self,
        submit: impl FnOnce(ChunkJob) -> Result<(), AssetLoadSubmitError>,
    ) -> Result<Option<ChunkDelivery>, ChunkStreamError> {
        let worker = self.worker.as_ref().ok_or(ChunkStreamError::Closed)?;
        if let Some(flight) = &self.flight {
            let request = flight.request;
            let Poll::Ready(outcome) = flight.poll(worker) else {
                return Ok(None);
            };
            self.flight = None;
            if request.generation != self.generation || self.pending != Some(request) {
                self.stats.discarded = self.stats.discarded.saturating_add(1);
            } else {
                match outcome {
                    Ok(None) => {}
                    Ok(Some(frame)) => return self.deliver(request, frame).map(Some),
                    Err(error) => {
                        self.pending = None;
                        return Err(error);
                    }
                }
            }
        }
        if let Some(request) = self.pending {
            if worker.is_poisoned() {
                self.pending = None;
                return Err(ChunkStreamError::WorkerPanicked {
                    generation: self.generation,
                });
            }
            let (flight, job) = Worker::job(worker, request, self.budget);
            if let Err(error) = submit(job) {
                if matches!(error, AssetLoadSubmitError::Full { .. }) {
                    self.stats.full = self.stats.full.saturating_add(1);
                }
                return Err(ChunkStreamError::Submit(error));
            }
            self.flight = Some(flight);
            self.stats.submitted = self.stats.submitted.saturating_add(1);
        }
        Ok(None)
    }

    /// Снимает запрос. Уже начатый ввод завершится в пуле, окно не будет выдано.
    /// Читатель и кэш остаются пригодны для следующих запросов.
    pub fn cancel(&mut self) {
        self.pending = None;
        if let Some(flight) = &self.flight {
            flight.cancel();
        }
    }

    /// Отменяет запрос и прекращает приём результатов без ожидания и остановки пула.
    /// Повторное закрытие безопасно. Уничтожение потока даёт тот же эффект.
    pub fn close(&mut self) {
        self.cancel();
        self.flight = None;
        self.worker = None;
        self.edit_target = None;
        self.atlases = None;
    }

    fn deliver(
        &mut self,
        request: ChunkRequest,
        frame: ChunkFrame,
    ) -> Result<ChunkDelivery, ChunkStreamError> {
        self.pending = None;
        if frame.map.tile_origin() != request.region.origin
            || frame.map.grid() != request.region.size
        {
            return Err(ChunkStreamError::Read {
                request,
                source: ChunkError::Invalid("assembled window disagrees with request"),
            });
        }
        self.last = Some(request);
        self.stats.delivered = self.stats.delivered.saturating_add(1);
        Ok(ChunkDelivery { request, frame })
    }

    fn ensure_open(&self) -> Result<(), ChunkStreamError> {
        self.worker
            .as_ref()
            .map(|_| ())
            .ok_or(ChunkStreamError::Closed)
    }

    fn supersede(&mut self) {
        if self.pending.is_some() {
            self.stats.superseded = self.stats.superseded.saturating_add(1);
            self.cancel();
        }
    }
}

fn next(id: u64) -> Result<u64, ChunkStreamError> {
    id.checked_add(1).ok_or(ChunkStreamError::IdExhausted)
}

#[cfg(test)]
mod tests {
    use super::{ChunkMap, ChunkStreamError, TiledRegion};
    use std::io::Cursor;

    const PACK: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/cooked-v1/chunks.ypack"
    ));

    #[test]
    fn exhausted_ids_preserve_the_last_valid_request_and_generation() {
        let open = || ChunkMap::open(Cursor::new(PACK)).unwrap();
        let mut stream = open().into_stream();
        stream.generation = u64::MAX - 1;
        assert_eq!(stream.replace_map(open()).unwrap(), u64::MAX);
        stream.sequence = u64::MAX - 1;
        let last = stream.request(TiledRegion::new([-2, -1], [3, 1])).unwrap();
        assert_eq!(last.id, u64::MAX);
        assert!(matches!(
            stream.request(TiledRegion::new([1, 0], [1; 2])),
            Err(ChunkStreamError::IdExhausted)
        ));
        assert!(matches!(
            stream.replace_map(open()),
            Err(ChunkStreamError::IdExhausted)
        ));
        assert_eq!(stream.generation(), last.generation);
        assert_eq!(stream.pending(), Some(last));
    }

    #[test]
    fn publication_rejects_both_a_shift_and_a_different_size() {
        let mut reader = ChunkMap::open(Cursor::new(PACK)).unwrap();
        let mut stream = ChunkMap::open(Cursor::new(PACK)).unwrap().into_stream();
        let view = TiledRegion::new([-2, -1], [3, 1]);
        for wrong in [
            TiledRegion::new([-1, -1], view.size),
            TiledRegion::new(view.origin, [2, 1]),
        ] {
            let request = stream.request(view).unwrap();
            let frame = reader.load(wrong).unwrap();
            assert!(matches!(
                stream.deliver(request, frame),
                Err(ChunkStreamError::Read { .. })
            ));
            assert_eq!(stream.last_delivered(), None);
            assert_eq!(stream.stats().delivered, 0);
        }
    }
}
