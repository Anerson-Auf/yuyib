#![doc = include_str!("stream/README.md")]
mod autosave;
mod catalog;
mod edits;
mod error;
mod floor;
mod worker;

pub use autosave::{AutosaveError, LdtkAutosave, Recovery};
pub use catalog::{LdtkAtlasInfo, LdtkWorldReader};
pub use edits::{LdtkWorldEdits, LevelEdit, WorldEditError, WorldEditLimits};
pub use error::WorldStreamError;
pub use yuyib_assets::AssetLoadSubmitError;

use std::{
    io::{Read, Seek},
    sync::{Arc, Mutex, Weak, mpsc::TryRecvError},
};

use super::{
    LoadedLdtkLevels2d, MAX_LOADED_LEVELS, MAX_LOADED_MAP_BYTES, WorldError, check_name, limit,
};
use crate::LdtkWorld2d;
use crate::cook::chunks::edits::ChunkEdits;
use catalog::Catalog;
use worker::{Flight, Worker};
use yuyib_2d::{Texture, TextureHandle};
use yuyib_assets::Assets;

type Result<T> = std::result::Result<T, WorldStreamError>;

/// Одна задача пула хоста. Чтение одной записи, выгрузка или сохранение снимка.
pub type WorldJob = Box<dyn FnOnce() + Send + 'static>;

/// Номер запроса в пределах одного потока.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WorldRequest(pub u64);

/// Верхний предел учтённых байтов независимо от настроек хоста.
pub const MAX_STREAM_BYTES: usize = 256 * 1024 * 1024;

/// Ограничения на данные перехода. Бюджет каталога задаёт формат пакета.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorldStreamLimits {
    /// Старые и новые этажи вместе, буферы привязки и PNG с резервом RGBA8.
    pub max_bytes: usize,
    /// Часть общего бюджета для PNG вне выбранных этажей. Ноль отключает хранение
    /// неиспользуемых изображений после выгрузки.
    pub max_idle_atlas_bytes: usize,
}

impl Default for WorldStreamLimits {
    fn default() -> Self {
        Self {
            max_bytes: 128 * 1024 * 1024,
            max_idle_atlas_bytes: 8 * 1024 * 1024,
        }
    }
}

/// Состояние после последней завершённой задачи, включая ещё не выгруженные этажи.
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub struct WorldStreamStats {
    /// Заголовок, индекс, раскладка и IHDR, прочитанные при открытии.
    pub opening_bytes: usize,
    /// Суммарная длина полностью прочитанных и сверенных по хешу записей после открытия.
    pub read_bytes: u64,
    /// Число чтений YMAP.
    pub level_reads: u64,
    /// Число повторных выдач уже привязанных этажей.
    pub level_hits: u64,
    /// Число освобождённых этажей, включая отменённые.
    pub level_unloads: u64,
    /// Число чтений PNG.
    pub atlas_reads: u64,
    /// Попадания по уникальным PNG. Одна ссылка на набор этажей считается один раз.
    pub atlas_hits: u64,
    /// Число вытесненных PNG.
    pub atlas_evictions: u64,
    /// Текущий расход общего бюджета.
    pub resident_bytes: usize,
    /// Наибольший объём одновременно зарезервированных данных.
    pub peak_bytes: usize,
    /// Число этажей, в том числе подготовленных к выдаче.
    pub resident_levels: usize,
    cached: u64,
}

impl WorldStreamStats {
    /// Хранится ли PNG в кэше. Номер соответствует [`LdtkWorldReader::atlases`].
    #[must_use]
    pub fn is_cached(&self, slot: usize) -> bool {
        slot < u64::BITS as usize && self.cached & (1_u64 << slot) != 0
    }

    /// Общее число занятых слотов PNG, включая простаивающие.
    #[must_use]
    pub const fn cached_atlases(&self) -> u32 {
        self.cached.count_ones()
    }
}

/// Сжатые данные, общие для всех ссылок на один PNG в текущем наборе этажей.
pub struct ResidentAtlas {
    /// Индекс в таблице [`LdtkWorldReader::atlases`].
    pub slot: usize,
    /// Дескриптор, уже привязанный к картам.
    pub handle: TextureHandle,
    /// Проверенные байты записи. Декодирование пикселей и загрузку на GPU выполняет хост.
    pub png: Vec<u8>,
}

struct Floor {
    index: usize,
    revision: Option<Weak<ChunkEdits>>,
    loaded: LoadedLdtkLevels2d,
    binding_items: usize,
    bytes: usize,
}

impl Floor {
    fn matches(&self, index: usize, edits: Option<&Arc<ChunkEdits>>) -> bool {
        self.index == index
            && match (&self.revision, edits) {
                (None, None) => true,
                (Some(revision), Some(rows)) => revision.as_ptr() == Arc::as_ptr(rows),
                _ => false,
            }
    }
}

#[derive(Default, Clone)]
struct Snapshot {
    floors: Vec<Arc<Floor>>,
    images: Vec<Arc<ResidentAtlas>>,
}

#[derive(Clone)]
struct Selection {
    ticket: WorldRequest,
    levels: Vec<usize>,
    edits: Vec<Option<Arc<ChunkEdits>>>,
    slots: Vec<usize>,
    partial: Snapshot,
}

impl Selection {
    fn same_edits(&self, edits: &[Option<Arc<ChunkEdits>>]) -> bool {
        self.edits.iter().zip(edits).all(|(a, b)| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        })
    }

    fn complete(&self, snapshot: &Snapshot) -> bool {
        snapshot.floors.len() == self.levels.len()
            && snapshot
                .floors
                .iter()
                .enumerate()
                .all(|(i, floor)| floor.matches(self.levels[i], self.edits[i].as_ref()))
            && snapshot
                .images
                .iter()
                .map(|image| image.slot)
                .eq(self.slots.iter().copied())
    }
}

/// Один читатель, одна задача в полёте и один актуальный выбор этажей.
/// Очередь и рабочие потоки принадлежат хосту.
pub struct LdtkWorldStream<R> {
    catalog: Arc<Catalog>,
    worker: Option<Arc<Mutex<Worker<R>>>>,
    flight: Option<Flight>,
    sequence: u64,
    pending: Option<Selection>,
    front: Snapshot,
    reclaim: bool,
    stats: WorldStreamStats,
    max_bytes: usize,
}

impl<R: Read + Seek + Send + 'static> LdtkWorldReader<R> {
    /// Привязывает слоты к дескрипторам хоста. Регистрировать можно только
    /// размеры. Байтам каждого PNG соответствует [`ResidentAtlas::handle`].
    ///
    /// # Errors
    /// Недопустимый масштаб, повторные, отсутствующие или несовместимые текстуры.
    pub fn into_stream(
        self,
        textures: &Assets<Texture>,
        handles: &[TextureHandle],
        units_per_pixel: [f32; 2],
        mut limits: WorldStreamLimits,
    ) -> Result<LdtkWorldStream<R>> {
        if !units_per_pixel.iter().all(|v| v.is_finite() && *v > 0.) {
            return Err(WorldError::Invalid("invalid pixel scale").into());
        }
        if handles.len() != self.catalog.images.len() {
            return Err(WorldError::Invalid("expected one handle per unique world PNG").into());
        }
        for (slot, &handle) in handles.iter().enumerate() {
            if handles[..slot].contains(&handle) {
                return Err(
                    WorldError::Invalid("one texture handle for distinct world PNGs").into(),
                );
            }
            self.catalog.images[slot].check_handle(textures, handle)?;
        }
        limits.max_bytes = limits.max_bytes.min(MAX_STREAM_BYTES);
        let catalog = self.catalog;
        let stats = WorldStreamStats {
            opening_bytes: catalog.opening_bytes,
            ..Default::default()
        };
        let worker = Worker::new(
            self.reader,
            Arc::clone(&catalog),
            handles,
            units_per_pixel,
            limits,
            stats,
        );
        Ok(LdtkWorldStream {
            catalog,
            worker: Some(Arc::new(Mutex::new(worker))),
            flight: None,
            sequence: 0,
            pending: None,
            front: Snapshot::default(),
            reclaim: false,
            stats,
            max_bytes: limits.max_bytes,
        })
    }
}

impl LdtkAtlasInfo {
    fn check_handle(&self, textures: &Assets<Texture>, handle: TextureHandle) -> Result<()> {
        let error = |why| WorldError::Texture(self.image_uri.clone(), why);
        let size = textures
            .get(handle)
            .ok_or_else(|| error("stale or unavailable handle"))?
            .size();
        if [size.width(), size.height()] != self.image_pixel_size {
            return Err(error("texture dimensions differ").into());
        }
        Ok(())
    }
}

impl<R: Read + Seek + Send + 'static> LdtkWorldStream<R> {
    /// Выбирает первый этаж и держит остальные наготове. Пустой срез выгружает
    /// все этажи и атласы. Последний запрос заменяет предыдущий без ожидания.
    ///
    /// # Errors
    /// Ошибка выбора или превышение известного заранее бюджета сохраняет предыдущий запрос.
    pub fn request(&mut self, iids: &[&str]) -> Result<WorldRequest> {
        self.select(iids, None)
    }

    fn select(&mut self, iids: &[&str], changes: Option<&LdtkWorldEdits>) -> Result<WorldRequest> {
        if self.worker.is_none() {
            return Err(WorldStreamError::Closed);
        }
        limit("loaded levels", iids.len(), MAX_LOADED_LEVELS)?;
        let mut levels = Vec::with_capacity(iids.len());
        let mut slots = Vec::new();
        let mut bytes = 0;
        for &iid in iids {
            check_name(iid)?;
            let index = self
                .index(iid)
                .ok_or_else(|| WorldError::UnknownIid(iid.to_owned()))?;
            if levels.contains(&index) {
                return Err(WorldError::DuplicateIid(iid.to_owned()).into());
            }
            levels.push(index);
            let record = &self.catalog.levels[index];
            bytes += record.span.len;
            for &(_, slot) in &record.bindings {
                if !slots.contains(&slot) {
                    slots.push(slot);
                }
            }
        }
        limit("loaded map bytes", bytes, MAX_LOADED_MAP_BYTES)?;
        slots.sort_unstable();
        bytes += slots
            .iter()
            .map(|&i| self.catalog.images[i].bytes())
            .sum::<usize>();
        limit("world stream bytes", bytes, self.max_bytes)?;
        let edits: Vec<_> = levels
            .iter()
            .map(|&index| changes.and_then(|set| set.floors[index].clone()))
            .collect();
        if let Some(pending) = &self.pending
            && pending.levels == levels
            && pending.same_edits(&edits)
        {
            return Ok(pending.ticket);
        }
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or(WorldStreamError::IdExhausted)?;
        let ticket = WorldRequest(self.sequence);
        self.cancel();
        self.pending = Some(Selection {
            ticket,
            levels,
            edits,
            slots,
            partial: Snapshot::default(),
        });
        Ok(ticket)
    }

    /// Опрос из кадра без ожидания. Принимает не более одного результата и передаёт
    /// в пул не более одной задачи. `submit` должен неблокирующе принять задачу
    /// или отклонить её без запуска. После выдачи продолжайте опрос до [`Self::is_idle`].
    ///
    /// # Errors
    /// При отказе очереди опрос можно повторить. Ошибки чтения, проверки данных
    /// или исчезновение текстур оставляют предыдущий набор активным.
    pub fn poll(
        &mut self,
        textures: &Assets<Texture>,
        submit: impl FnOnce(WorldJob) -> std::result::Result<(), AssetLoadSubmitError>,
    ) -> Result<Option<WorldRequest>> {
        let worker = self.worker.as_ref().ok_or(WorldStreamError::Closed)?;
        if worker.is_poisoned() {
            self.pending = None;
            self.flight = None;
            self.reclaim = false;
            return Err(WorldStreamError::WorkerPanicked);
        }
        if let Some(flight) = &self.flight {
            let ticket = flight.ticket;
            let response = match flight.receiver.try_recv() {
                Ok(response) => Some(response),
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => None,
            };
            self.flight = None;
            if let Some(response) = &response {
                self.stats = response.stats;
            }
            if ticket == self.pending() {
                let Some(response) = response else {
                    self.pending = None;
                    if worker.is_poisoned() {
                        self.reclaim = false;
                        return Err(WorldStreamError::WorkerPanicked);
                    }
                    self.reclaim = true;
                    return Err(WorldStreamError::TaskDropped(ticket));
                };
                if let Some(request) = self.pending.take() {
                    self.reclaim = true;
                    let snapshot = response.result?;
                    if request.complete(&snapshot) {
                        for image in &snapshot.images {
                            self.catalog.images[image.slot].check_handle(textures, image.handle)?;
                        }
                        self.reclaim = self.front.floors.iter().any(|floor| {
                            !snapshot.floors.iter().any(|new| Arc::ptr_eq(new, floor))
                        }) || request.levels.is_empty();
                        self.front = snapshot;
                        return Ok(Some(request.ticket));
                    }
                    self.pending = Some(Selection {
                        partial: snapshot,
                        ..request
                    });
                }
            } else {
                self.reclaim = true;
            }
        }
        if self.pending.is_some() || self.reclaim {
            let (flight, job) =
                Worker::job(worker, self.pending.clone(), self.front.floors.is_empty());
            submit(job).map_err(WorldStreamError::Submit)?;
            self.flight = Some(flight);
            self.reclaim = false;
        }
        Ok(None)
    }

    /// Раскладка с именами, постоянными ID и соседями.
    #[must_use]
    pub fn layout(&self) -> &LdtkWorld2d {
        &self.catalog.directory.layout
    }

    fn index(&self, iid: &str) -> Option<usize> {
        self.layout()
            .levels
            .iter()
            .position(|level| level.iid == iid)
    }

    /// Начало этажа в пикселях с учётом линейной раскладки, без чтения карты.
    #[must_use]
    pub fn origin_px(&self, iid: &str) -> Option<[i32; 2]> {
        self.index(iid).map(|i| self.catalog.levels[i].origin)
    }

    /// Значение `worldDepth` из каталога, в том числе для выгруженного этажа.
    #[must_use]
    pub fn depth(&self, iid: &str) -> Option<i32> {
        self.index(iid).map(|i| self.catalog.directory.depths[i])
    }

    /// Последний полностью проверенный активный этаж.
    #[must_use]
    pub fn active(&self) -> Option<&LoadedLdtkLevels2d> {
        self.front.floors.first().map(|floor| &floor.loaded)
    }

    /// Активный или заранее загруженный этаж.
    #[must_use]
    pub fn level(&self, iid: &str) -> Option<&LoadedLdtkLevels2d> {
        self.front
            .floors
            .iter()
            .find(|f| self.layout().levels[f.index].iid == iid)
            .map(|f| &f.loaded)
    }

    /// PNG активного и заранее загруженных этажей без повторов, в порядке слотов.
    pub fn images(&self) -> impl ExactSizeIterator<Item = &ResidentAtlas> {
        self.front.images.iter().map(AsRef::as_ref)
    }

    /// Номер текущего запроса до выдачи или отмены.
    #[must_use]
    pub fn pending(&self) -> Option<WorldRequest> {
        self.pending.as_ref().map(|selection| selection.ticket)
    }

    /// Нет заявок, фоновой работы или отложенной выгрузки.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.pending.is_none() && self.flight.is_none() && !self.reclaim
    }

    /// Счётчики с момента открытия.
    #[must_use]
    pub fn stats(&self) -> WorldStreamStats {
        self.stats
    }

    /// Отменяет выбор без ожидания текущего чтения. Сохраняет показанный этаж.
    pub fn cancel(&mut self) {
        if let Some(request) = self.pending.take() {
            if let Some(flight) = &self.flight
                && flight.ticket.is_some()
            {
                flight.cancel();
                self.reclaim = true;
            }
            self.reclaim |= !request.partial.floors.is_empty();
        }
    }

    /// Прекращает приём запросов без ожидания пула. Для фонового освобождения
    /// данных перед закрытием проведите пустой запрос до [`Self::is_idle`].
    pub fn close(&mut self) {
        self.cancel();
        self.flight = None;
        self.worker = None;
        self.front = Snapshot::default();
        self.reclaim = false;
        self.stats.resident_bytes = 0;
        self.stats.resident_levels = 0;
        self.stats.cached = 0;
    }
}
