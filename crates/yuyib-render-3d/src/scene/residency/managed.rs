//! Добровольное освобождение мест при смене видимого набора.

#[cfg(test)]
mod tests;

use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fmt,
};

use yuyib_assets::Assets;
use yuyib_model::{Model, ModelHandle};
use yuyib_render::RenderFrame;

use super::{
    Game3dScene, Game3dSceneError, Game3dShading, ModelPrefetchZone3d, Publication,
    SceneSnapshot3d, SnapshotUploadBudget3d, SnapshotUploadError3d, ZoneUploadReport3d,
    plan::{self, Request},
    zones::{ZonePlan, ranked_zones},
};

/// Пределы освобождения мест за кадр. Применяются только к управляемой подготовке.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModelReclaimPolicy3d {
    /// Сколько мест оставить для будущих камер при предзагрузке зон.
    pub reserve_models: usize,
    /// Общий предел для отмен и выгрузок. Ноль запрещает обе операции.
    pub maximum_releases: usize,
    /// Сумма уже переданных байтов геометрии и уникальных текстур удаляемых моделей.
    /// Жёсткая граница без исключения для первой модели.
    pub maximum_release_bytes: u64,
}

impl Default for ModelReclaimPolicy3d {
    fn default() -> Self {
        Self {
            reserve_models: 0,
            maximum_releases: 1,
            maximum_release_bytes: SnapshotUploadBudget3d::default().target_upload_bytes,
        }
    }
}

/// Одна освобождённая запись кэша текущего режима освещения.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReclaimedModel3d {
    /// Для повторного показа текстурированной модели снова подготовьте её текстуры.
    pub model: ModelHandle,
    /// Сумма переданных исходных байтов за все кадры подготовки этой записи.
    pub bytes: u64,
    /// Готовая модель была выгружена. Значение `false` означает отмену загрузки.
    pub was_ready: bool,
}

/// Результат подготовки с отдельным учётом освобождённых мест.
#[derive(Debug)]
#[must_use]
pub struct ManagedUploadReport3d {
    /// Готовность камер и фактическая публикация в этом кадре.
    pub upload: ZoneUploadReport3d,
    /// Отмены и выгрузки в порядке выполнения.
    pub released: Vec<ReclaimedModel3d>,
    /// Сколько мест ещё нужно освободить перед загрузкой снимков.
    pub remaining_releases: usize,
}

/// Нехватка места до начала кадра либо ошибка подготовки.
#[derive(Debug)]
pub enum ManagedUploadError3d {
    /// Без изменения лимитов или набора моделей прогресс невозможен.
    /// Ничего не освобождено. Можно повторить запрос в этом же кадре.
    Pressure {
        /// Вместимость кэша текущего режима.
        maximum: usize,
        /// Занятые места вместе с новыми моделями всех камер.
        required: usize,
        /// Сколько управляемых моделей вышло из всех снимков и активных зон.
        reclaimable: usize,
        /// Наименьший предел байтов за кадр для освобождения мест за один
        /// или несколько кадров. `None` означает нехватку подходящих моделей.
        minimum_release_bytes: Option<u64>,
        /// Запуск новых моделей или освобождение мест приостановлены лимитами.
        paused: bool,
    },
    /// Ошибка проверки или загрузки. Успешные освобождения перечислены даже
    /// при последующем отказе публикации.
    Scene {
        /// Исходная ошибка сцены.
        source: Box<Game3dSceneError>,
        /// Выполненные до ошибки отмены и выгрузки.
        released: Vec<ReclaimedModel3d>,
    },
}

impl From<Game3dSceneError> for ManagedUploadError3d {
    fn from(error: Game3dSceneError) -> Self {
        Self::Scene {
            source: Box::new(error),
            released: Vec::new(),
        }
    }
}

impl From<SnapshotUploadError3d> for ManagedUploadError3d {
    fn from(error: SnapshotUploadError3d) -> Self {
        Game3dSceneError::from(error).into()
    }
}

impl fmt::Display for ManagedUploadError3d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pressure {
                maximum,
                required,
                reclaimable,
                minimum_release_bytes,
                paused,
            } => write!(
                f,
                "model residency needs {required} slots, maximum {maximum}, reclaimable {reclaimable}, minimum release bytes {minimum_release_bytes:?}, paused {paused}"
            ),
            Self::Scene { source, .. } => source.fmt(f),
        }
    }
}

impl Error for ManagedUploadError3d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Pressure { .. } => None,
            Self::Scene { source, .. } => Some(source.as_ref()),
        }
    }
}

#[derive(Clone, Copy)]
struct Entry {
    start: (u64, usize),
    release: ReclaimedModel3d,
}

#[derive(Default)]
pub(super) struct Owners {
    lambert: HashMap<ModelHandle, Entry>,
    pbr: HashMap<ModelHandle, Entry>,
}

impl Owners {
    fn cache(&mut self, shading: Game3dShading) -> Option<&mut HashMap<ModelHandle, Entry>> {
        match shading {
            Game3dShading::Lambert => Some(&mut self.lambert),
            Game3dShading::Pbr => Some(&mut self.pbr),
            Game3dShading::Unlit => None,
        }
    }
}

impl Publication {
    pub(in crate::scene) fn forget_model(&mut self, model: ModelHandle) {
        self.owners.lambert.remove(&model);
        self.owners.pbr.remove(&model);
    }

    pub(in crate::scene) fn forget_models(&mut self) {
        self.owners = Owners::default();
    }
}

impl Game3dScene {
    pub(in crate::scene) fn pin_upload(&mut self, id: ModelHandle) {
        if let Some(cache) = self.publication.owners.cache(self.shading()) {
            cache.remove(&id);
        }
    }

    pub(super) fn track_upload(
        &mut self,
        request: &Request,
        start: (u64, usize),
        bytes: u64,
        ready: bool,
    ) {
        let model = request.model;
        let Some(cache) = self.publication.owners.cache(self.shading()) else {
            return;
        };
        if !self.publication.managed {
            cache.remove(&model);
        } else if request.fresh {
            cache.insert(
                model,
                Entry {
                    start,
                    release: ReclaimedModel3d {
                        model,
                        bytes,
                        was_ready: ready,
                    },
                },
            );
        } else if let Some(entry) = cache.get_mut(&model) {
            // Продолжение чужой частичной загрузки не передаёт право её отменить.
            entry.release.bytes = entry.release.bytes.saturating_add(bytes);
            entry.release.was_ready = ready;
        }
    }

    /// Готовит снимки и зоны, при нехватке мест освобождает только свои
    /// устаревшие записи текущего режима освещения.
    ///
    /// # Errors
    ///
    /// При [нехватке мест](ManagedUploadError3d::Pressure) запрос можно повторить
    /// в этом же кадре. После начала публикации повтор возможен в следующем.
    #[doc = include_str!("managed.md")]
    pub fn prepare_managed_snapshots_for_frame(
        &mut self,
        frame: &RenderFrame<'_>,
        models: &Assets<Model>,
        views: &[SceneSnapshot3d],
        zones: &[ModelPrefetchZone3d<'_>],
        mut budget: SnapshotUploadBudget3d,
        policy: ModelReclaimPolicy3d,
    ) -> Result<ManagedUploadReport3d, ManagedUploadError3d> {
        let serial = frame.frame_serial();
        self.publication.check(serial)?;
        if self.publication.drawn == Some(serial) {
            return Err(SnapshotUploadError3d::FrameInUse(serial).into());
        }
        self.check_shading()?;
        // Ошибка проверки оставляет право на повтор, но не на загрузку в draw.
        self.publication.resident_only = true;
        let work = ZonePlan {
            visible: self.collect_plan(models, views, None)?,
            ranked: ranked_zones(views, zones)?,
        };
        if !work.visible.pending.is_empty() {
            work.visible.check_buffers(
                models,
                self.shading(),
                frame.device().limits().max_buffer_size,
            )?;
            for request in &work.visible.pending {
                self.check_bindings(request.model, plan::source(models, request.model)?, false)?;
            }
        }
        let maximum = budget.maximum_resident_models.min(plan::MAX_MODELS);
        let shortage = work.visible.demand.saturating_sub(maximum);
        let released = if shortage == 0 {
            Vec::new()
        } else {
            self.select_releases(&work, zones, budget, policy, maximum)?
        };

        self.publication.begin(serial)?;
        self.publication.managed = true;
        for entry in &released {
            let removed = self.release_gpu_model(entry.model);
            debug_assert!(removed);
        }
        let remaining_releases = shortage - released.len();
        if remaining_releases != 0 {
            // Ещё один кадр освобождения. Считаем готовность без новых загрузок.
            budget.maximum_models = 0;
        }
        match self.publish_zones(frame, models, zones, work, budget, policy.reserve_models) {
            Ok(upload) => Ok(ManagedUploadReport3d {
                upload,
                released,
                remaining_releases,
            }),
            Err(source) => Err(ManagedUploadError3d::Scene {
                source: Box::new(source),
                released,
            }),
        }
    }

    fn select_releases(
        &mut self,
        work: &ZonePlan,
        zones: &[ModelPrefetchZone3d<'_>],
        budget: SnapshotUploadBudget3d,
        policy: ModelReclaimPolicy3d,
        maximum: usize,
    ) -> Result<Vec<ReclaimedModel3d>, ManagedUploadError3d> {
        let active: HashSet<_> = work
            .ranked
            .iter()
            .flat_map(|&index| zones[index].models.iter().copied())
            .collect();
        let mut candidates: Vec<_> = self
            .publication
            .owners
            .cache(self.shading())
            .into_iter()
            .flat_map(|entries| entries.values())
            .filter(|entry| {
                let id = entry.release.model;
                !work.visible.required.contains(&id) && !active.contains(&id)
            })
            .copied()
            .collect();
        let paused = budget.maximum_models == 0
            || budget.target_upload_bytes == 0
            || !work.visible.pending.iter().any(|r| {
                r.fresh
                    && if r.slots_left == 0 {
                        budget.upload.maximum_primitives > 0
                            && budget.upload.target_geometry_bytes > 0
                    } else {
                        budget.upload.maximum_texture_slots > 0
                            && budget.upload.target_texture_bytes > 0
                    }
            });
        choose(
            &mut candidates,
            maximum,
            work.visible.demand,
            paused,
            policy,
        )
    }
}

fn choose(
    candidates: &mut [Entry],
    maximum: usize,
    required: usize,
    paused: bool,
    policy: ModelReclaimPolicy3d,
) -> Result<Vec<ReclaimedModel3d>, ManagedUploadError3d> {
    let count = required - maximum;
    let paused = paused || policy.maximum_releases == 0 || policy.maximum_release_bytes == 0;
    let affordable = candidates
        .iter()
        .filter(|e| e.release.bytes <= policy.maximum_release_bytes)
        .count();
    if paused || affordable < count {
        let minimum_release_bytes = if candidates.len() >= count {
            let (_, entry, _) =
                candidates.select_nth_unstable_by_key(count - 1, |e| e.release.bytes);
            Some(entry.release.bytes)
        } else {
            None
        };
        return Err(ManagedUploadError3d::Pressure {
            maximum,
            required,
            reclaimable: candidates.len(),
            minimum_release_bytes,
            paused,
        });
    }
    // Для одной отмены достаточно линейного поиска без полной сортировки.
    let limit = count.min(policy.maximum_releases);
    let priority = |e: &Entry| (e.release.was_ready, e.release.bytes, e.start);
    if limit == 1 {
        return Ok(candidates
            .iter()
            .filter(|e| e.release.bytes <= policy.maximum_release_bytes)
            .min_by_key(|e| priority(e))
            .map(|e| e.release)
            .into_iter()
            .collect());
    }
    candidates.sort_unstable_by_key(priority);
    let mut left = policy.maximum_release_bytes;
    Ok(candidates
        .iter()
        .map(|e| e.release)
        .filter(|e| {
            if e.bytes > left {
                return false;
            }
            left -= e.bytes;
            true
        })
        .take(limit)
        .collect())
}
