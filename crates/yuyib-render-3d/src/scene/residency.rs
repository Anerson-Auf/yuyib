//! Публикация моделей всех камер одного кадра.

mod budget;
mod managed;
mod plan;
mod zones;

pub use managed::{
    ManagedUploadError3d, ManagedUploadReport3d, ModelReclaimPolicy3d, ReclaimedModel3d,
};
pub use zones::{ModelPrefetchZone3d, ZoneUploadReport3d};

#[cfg(test)]
mod tests;

use std::{error::Error, fmt};

use yuyib_assets::{AssetState, Assets};
use yuyib_model::{Model, ModelHandle};
use yuyib_render::RenderFrame;

use super::{Game3dScene, Game3dSceneError, Game3dShading, SceneSnapshot3d};
use crate::{ModelUploadBudget3d, ModelUploadProgress3d};

/// Общие пределы всех снимков за один кадр. Ноль приостанавливает указанную работу.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnapshotUploadBudget3d {
    /// Максимум разных моделей с новыми слотами или примитивами за кадр.
    pub maximum_models: usize,
    /// Вместимость текущего кэша, включая частично опубликованные модели.
    /// Очередь на CPU не занимает место до начала публикации.
    pub maximum_resident_models: usize,
    /// Сумма уникальных байт RGBA и исходных потоков геометрии за кадр.
    /// Только первая неделимая операция может превысить цель.
    pub target_upload_bytes: u64,
    /// Слоты, примитивы и отдельные цели по байтам на весь набор камер.
    pub upload: ModelUploadBudget3d,
}

impl From<ModelUploadBudget3d> for SnapshotUploadBudget3d {
    fn from(upload: ModelUploadBudget3d) -> Self {
        Self {
            maximum_models: 8,
            maximum_resident_models: plan::MAX_MODELS,
            target_upload_bytes: upload
                .target_texture_bytes
                .saturating_add(upload.target_geometry_bytes),
            upload,
        }
    }
}

impl Default for SnapshotUploadBudget3d {
    fn default() -> Self {
        ModelUploadBudget3d::default().into()
    }
}

/// Результат одного кадра. Счётчики загрузки отражают только новую работу.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[must_use]
pub struct SnapshotUploadReport3d {
    /// Записи всех слоёв снимков с учётом повторов и раскрытых мешей.
    pub draw_records: usize,
    /// Уникальные модели, необходимые для всех переданных снимков.
    pub required_models: usize,
    /// Сколько из них были готовы до вызова.
    pub already_resident: usize,
    /// Модели с новыми слотами или примитивами в этом кадре.
    pub touched_models: usize,
    /// Сколько моделей стали доступны для отрисовки в этом кадре.
    pub published_models: usize,
    /// Число занятых мест в текущем кэше с учётом прошлых видов и частичной загрузки.
    pub occupied_models: usize,
    /// Первая незавершённая модель в порядке приоритета.
    pub first_pending: Option<ModelHandle>,
    /// Разрешённые слоты с учётом повторных ссылок на одну текстуру.
    pub uploaded_texture_slots: usize,
    /// Уникальные байты RGBA со всеми уровнями детализации текстур.
    pub uploaded_texture_bytes: u64,
    /// Число целиком загруженных примитивов.
    pub uploaded_primitives: usize,
    /// Байты исходных потоков вершин и индексов.
    pub uploaded_geometry_bytes: u64,
    /// Владелец единственной крупной текстуры при превышении цели.
    pub oversized_texture: Option<ModelHandle>,
    /// Владелец единственного крупного примитива при превышении цели.
    pub oversized_primitive: Option<ModelHandle>,
}

impl SnapshotUploadReport3d {
    /// Все модели снимков готовы, в том числе для наложений и теней.
    #[must_use]
    pub const fn ready(&self) -> bool {
        self.first_pending.is_none()
    }

    /// Суммарный расход обеих стадий публикации в байтах.
    #[must_use]
    pub const fn uploaded_bytes(&self) -> u64 {
        self.uploaded_texture_bytes
            .saturating_add(self.uploaded_geometry_bytes)
    }
}

/// Отказ до загрузки ресурсов или до записи команд отрисовки.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotUploadError3d {
    /// Кадр уже занят ручной подготовкой, обычной отрисовкой или общим вызовом.
    FrameInUse(u64),
    /// Превышено число снимков.
    TooManyViews(usize),
    /// Превышено число зон, включая дальние.
    TooManyZones(usize),
    /// Превышено общее число ссылок на модели во всех зонах.
    TooManyZoneEntries(usize),
    /// Превышена сумма записей мира, наложений и источников тени.
    TooManyDraws(usize),
    /// Превышена сумма примитивов запрошенных моделей и слотов в работе.
    TooManyResources(usize),
    /// Превышен предел примитивов при создании кэша одной модели.
    TooManyPrimitives {
        /// Запрошенная модель.
        model: ModelHandle,
        /// Число примитивов.
        actual: usize,
    },
    /// Буфер индексов или вершин не поместится на устройстве.
    BufferLimit {
        /// Запрошенная модель.
        model: ModelHandle,
        /// Исходный меш с нуля.
        mesh: usize,
        /// Исходный примитив с нуля.
        primitive: usize,
        /// Максимум байт в одном буфере на данном устройстве.
        maximum: u64,
        /// Размер наибольшего буфера примитива в байтах.
        required: u64,
    },
    /// Кэш не вместит требуемые модели вместе с сохранёнными ранее.
    ResidencyLimit {
        /// Действующий предел.
        maximum: usize,
        /// Минимальная вместимость для этого набора.
        required: usize,
    },
    /// Дескриптор устарел, загрузка продолжается либо завершилась ошибкой.
    Unavailable {
        /// Модель из снимка.
        model: ModelHandle,
        /// `None` означает неизвестный индекс или устаревшее поколение.
        state: Option<AssetState>,
    },
    /// Выбран отсутствующий меш модели.
    MissingMesh {
        /// Модель из снимка.
        model: ModelHandle,
        /// Индекс меша с нуля.
        mesh: usize,
    },
    /// Текстуры модели не поставлены в очередь после декодирования.
    MissingPreparation(ModelHandle),
    /// В очередь переданы уже загруженные слоты или их больше, чем в модели.
    InvalidPreparation(ModelHandle),
    /// Отрисовка потребовала ещё не опубликованную модель.
    NotResident(ModelHandle),
}

impl fmt::Display for SnapshotUploadError3d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrameInUse(serial) => {
                write!(f, "frame {serial} already has a model publication path")
            }
            Self::TooManyViews(n) => write!(f, "{n} snapshots exceed {}", plan::MAX_VIEWS),
            Self::TooManyZones(n) => write!(f, "{n} zones exceed {}", zones::MAX_ZONES),
            Self::TooManyZoneEntries(n) => {
                write!(f, "{n} zone entries exceed {}", zones::MAX_ENTRIES)
            }
            Self::TooManyDraws(n) => write!(f, "{n} draw records exceed {}", plan::MAX_DRAWS),
            Self::TooManyResources(n) => {
                write!(f, "{n} model resources exceed {}", plan::MAX_RESOURCES)
            }
            Self::TooManyPrimitives { model, actual } => write!(
                f,
                "model {model:?} has {actual} primitives, maximum {}",
                plan::MAX_MODEL_PRIMITIVES
            ),
            Self::BufferLimit {
                model,
                mesh,
                primitive,
                maximum,
                required,
            } => write!(
                f,
                "model {model:?} mesh {mesh} primitive {primitive} needs a {required} byte buffer, device maximum {maximum}"
            ),
            Self::ResidencyLimit { maximum, required } => write!(
                f,
                "model residency needs {required} slots, maximum {maximum}"
            ),
            Self::Unavailable { model, state } => {
                write!(f, "unavailable model {model:?} ({state:?})")
            }
            Self::MissingMesh { model, mesh } => write!(f, "model {model:?} has no mesh {mesh}"),
            Self::MissingPreparation(model) => write!(
                f,
                "queue decoded textures for model {model:?} before publication"
            ),
            Self::InvalidPreparation(model) => {
                write!(f, "invalid prepared texture slots for model {model:?}")
            }
            Self::NotResident(model) => write!(f, "model {model:?} is not resident for this view"),
        }
    }
}

impl Error for SnapshotUploadError3d {}

impl From<SnapshotUploadError3d> for Game3dSceneError {
    fn from(error: SnapshotUploadError3d) -> Self {
        Self::SnapshotUpload(error)
    }
}

#[derive(Default)]
pub(super) struct Publication {
    scheduled: Option<u64>,
    manual: Option<u64>,
    drawn: Option<u64>,
    resident_only: bool,
    managed: bool,
    owners: managed::Owners,
}

impl Publication {
    pub(super) fn manual(&mut self, serial: u64) -> Result<(), SnapshotUploadError3d> {
        if self.scheduled == Some(serial) {
            return Err(SnapshotUploadError3d::FrameInUse(serial));
        }
        self.manual = Some(serial);
        Ok(())
    }

    fn check(&self, serial: u64) -> Result<(), SnapshotUploadError3d> {
        if self.manual == Some(serial) || self.scheduled == Some(serial) {
            return Err(SnapshotUploadError3d::FrameInUse(serial));
        }
        Ok(())
    }

    fn begin(&mut self, serial: u64) -> Result<(), SnapshotUploadError3d> {
        self.check(serial)?;
        self.scheduled = Some(serial);
        self.resident_only = true;
        self.managed = false;
        Ok(())
    }
}

impl Game3dScene {
    /// Готовит объединение снимков Lambert или PBR одним вызовом до отрисовки.
    /// Сначала учитывает мир всех камер, затем наложения и источники теней.
    /// Каждый этап сохраняет порядок камер и групп. Уже готовые модели бесплатны.
    ///
    /// С этого вызова обычная отрисовка требует готовых моделей даже в следующих
    /// кадрах. Для возврата используйте [`Self::resume_eager_model_uploads`].
    /// Размер конкретного вида проверяется при отрисовке в его viewport.
    ///
    /// # Errors
    ///
    /// Ошибки снимков, вместимости и очереди возвращаются до публикации.
    /// После отказа GPU уже завершённые модели остаются в кэше. Следующая
    /// попытка возможна в новом кадре. Ограничения описаны ниже.
    #[doc = include_str!("residency/guide.md")]
    pub fn prepare_snapshots_for_frame(
        &mut self,
        frame: &RenderFrame<'_>,
        models: &Assets<Model>,
        snapshots: &[SceneSnapshot3d],
        budget: SnapshotUploadBudget3d,
    ) -> Result<SnapshotUploadReport3d, Game3dSceneError> {
        let plan = self.frame_plan(frame, models, snapshots, budget)?;
        self.publish_plan(frame, models, &plan, budget)
    }

    fn frame_plan(
        &mut self,
        frame: &RenderFrame<'_>,
        models: &Assets<Model>,
        snapshots: &[SceneSnapshot3d],
        budget: SnapshotUploadBudget3d,
    ) -> Result<plan::Plan, Game3dSceneError> {
        self.publication.begin(frame.frame_serial())?;
        let plan = self.plan_snapshots(models, snapshots, budget.maximum_resident_models)?;
        if !plan.pending.is_empty() {
            plan.check_buffers(
                models,
                self.shading(),
                frame.device().limits().max_buffer_size,
            )?;
        }
        Ok(plan)
    }

    /// Разрешает автоматическую загрузку при отрисовке со следующего кадра.
    /// Не удаляет модели и не возвращает бюджет уже начатого кадра.
    pub fn resume_eager_model_uploads(&mut self) {
        self.publication.forget_models();
        self.publication.resident_only = false;
    }

    /// Проверяет поколение дескриптора и полную готовность модели в текущем
    /// кэше Lambert или PBR. Скрытой подготовки и декодирования нет.
    #[must_use]
    pub fn is_model_resident(&self, models: &Assets<Model>, model: ModelHandle) -> bool {
        models.get(model).is_some() && self.cached(model)
    }

    /// Освобождает только готовую модель и её GPU-текстуры в текущем режиме.
    /// Сохраняет границы, очередь на CPU и незавершённую публикацию.
    /// Перед повторным использованием текстур их нужно снова поставить в очередь.
    pub fn evict_resident_model(&mut self, model: ModelHandle) -> bool {
        self.cached(model) && self.release_gpu_model(model)
    }

    fn release_gpu_model(&mut self, model: ModelHandle) -> bool {
        self.pin_upload(model);
        match self.shading() {
            Game3dShading::Lambert => self
                .lambert
                .as_mut()
                .is_some_and(|r| r.invalidate_model(model)),
            Game3dShading::Pbr => self.pbr.as_mut().is_some_and(|r| r.invalidate_model(model)),
            Game3dShading::Unlit => false,
        }
    }

    fn cached(&self, model: ModelHandle) -> bool {
        match self.shading() {
            Game3dShading::Lambert => self
                .lambert
                .as_ref()
                .is_some_and(|r| r.cached_models.contains_key(&model)),
            Game3dShading::Pbr => self
                .pbr
                .as_ref()
                .is_some_and(|r| r.models.contains_key(&model)),
            Game3dShading::Unlit => false,
        }
    }

    fn occupied_models(&self) -> usize {
        match self.shading() {
            Game3dShading::Lambert => self.lambert.as_ref().map_or(0, |r| {
                r.cached_models.len() + r.prepared_models.len() + r.preparing_models.len()
            }),
            Game3dShading::Pbr => self.pbr.as_ref().map_or(0, |r| {
                r.models.len() + r.prepared_models.len() + r.preparing_models.len()
            }),
            Game3dShading::Unlit => 0,
        }
    }

    pub(super) fn accepts_snapshot(&self, snapshot: &SceneSnapshot3d) -> bool {
        self.config.with_camera(snapshot.camera())
            == snapshot.config.with_instancing(self.config.instancing)
            && self.shadow_policy() == snapshot.casters.as_ref().map(|(policy, _)| *policy)
    }

    pub(super) fn check_draw_residency(
        &mut self,
        serial: u64,
        models: &Assets<Model>,
        snapshot: &SceneSnapshot3d,
    ) -> Result<(), Game3dSceneError> {
        if !self.publication.resident_only && self.publication.scheduled != Some(serial) {
            self.publication.manual(serial)?;
            return Ok(());
        }
        self.check_shading()?;
        for group in plan::groups(std::slice::from_ref(snapshot)) {
            for batch in group.batches() {
                let model = batch.model();
                plan::source(models, model)?;
                if !self.cached(model) {
                    return Err(SnapshotUploadError3d::NotResident(model).into());
                }
            }
        }
        self.publication.drawn = Some(serial);
        Ok(())
    }

    fn check_shading(&self) -> Result<(), Game3dSceneError> {
        match self.shading() {
            Game3dShading::Lambert | Game3dShading::Pbr => Ok(()),
            shading @ Game3dShading::Unlit => {
                Err(Game3dSceneError::PreparedShadingUnsupported { shading })
            }
        }
    }
}
