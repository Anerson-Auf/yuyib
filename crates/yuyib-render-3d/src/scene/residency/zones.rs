//! Подготовка явно указанных групп моделей рядом с активными камерами.

#[cfg(test)]
mod tests;

use std::collections::HashSet;

use yuyib_assets::Assets;
use yuyib_ecs::ViewMask;
use yuyib_game_3d::{ExtractedModels, LocalAabb3d, LocalBounds3dError};
use yuyib_model::{Model, ModelHandle};
use yuyib_render::RenderFrame;

use super::{
    Game3dScene, Game3dSceneError, SceneSnapshot3d, SnapshotUploadBudget3d,
    SnapshotUploadError3d as Fault, SnapshotUploadReport3d, plan,
};

pub(super) const MAX_ZONES: usize = 256;
pub(super) const MAX_ENTRIES: usize = 65_536;

pub(super) struct ZonePlan {
    pub visible: plan::Plan,
    pub ranked: Vec<usize>,
}

/// Группа моделей для предзагрузки по положению и маске камеры.
/// Границы и расстояние заданы в мировых координатах. Список принадлежит приложению.
#[derive(Clone, Copy, Debug)]
pub struct ModelPrefetchZone3d<'a> {
    bounds: LocalAabb3d,
    distance: f32,
    mask: ViewMask,
    pub(super) models: &'a [ModelHandle],
}

impl<'a> ModelPrefetchZone3d<'a> {
    /// Расстояние задаёт радиус сферы вокруг камеры. При нуле активны только
    /// зоны, содержащие саму камеру или касающиеся её положения.
    /// По умолчанию учитываются все камеры с непустой маской.
    ///
    /// # Errors
    ///
    /// Отклоняет нечисловые координаты, перевёрнутые оси и отрицательное расстояние.
    pub fn new(
        minimum: [f32; 3],
        maximum: [f32; 3],
        distance: f32,
        models: &'a [ModelHandle],
    ) -> Result<Self, LocalBounds3dError> {
        let bounds = LocalAabb3d::new(minimum, maximum)?;
        if !distance.is_finite() {
            return Err(LocalBounds3dError::NonFinite);
        }
        if distance < 0.0 {
            return Err(LocalBounds3dError::NegativeRadius);
        }
        Ok(Self {
            bounds,
            distance,
            mask: ViewMask::ALL,
            models,
        })
    }

    /// Ограничивает предзагрузку камерами, у которых есть общий бит с зоной.
    #[must_use]
    pub const fn with_view_mask(mut self, mask: ViewMask) -> Self {
        self.mask = mask;
        self
    }

    fn distance_squared(self, position: [f32; 3]) -> f64 {
        // Разность конечных крайних координат и её квадрат могут не поместиться в f32.
        let min = self.bounds.minimum();
        let max = self.bounds.maximum();
        position
            .into_iter()
            .enumerate()
            .map(|(axis, value)| {
                let p = f64::from(value);
                let d = p - p.clamp(f64::from(min[axis]), f64::from(max[axis]));
                d * d
            })
            .sum()
    }
}

/// Отчёт по камерам и необязательной предзагрузке. Для отрисовки достаточно
/// [`Self::visible_ready`]. Полное завершение показывает `total.ready()`.
#[derive(Debug)]
#[must_use]
pub struct ZoneUploadReport3d {
    /// Общий расход кадра. Модели активных зон входят в число требуемых один раз.
    pub total: SnapshotUploadReport3d,
    /// Число зон в пределах дальности с подходящей маской.
    pub active_zones: usize,
    /// Число разных моделей всех слоёв снимков до добавления зон.
    pub visible_models: usize,
    /// Первая модель, которой пока не хватает для отрисовки снимков.
    pub first_visible_pending: Option<ModelHandle>,
    /// Сколько дополнительных моделей не прошли проверку до публикации.
    pub blocked_models: usize,
    /// Первая причина отказа при проверке дополнительных моделей.
    pub first_blocked: Option<(ModelHandle, Box<Game3dSceneError>)>,
}

impl ZoneUploadReport3d {
    /// Можно рисовать текущие снимки, даже если соседняя зона ещё загружается.
    #[must_use]
    pub const fn visible_ready(&self) -> bool {
        self.first_visible_pending.is_none()
    }
}

pub(super) fn ranked_zones(
    views: &[SceneSnapshot3d],
    zones: &[ModelPrefetchZone3d<'_>],
) -> Result<Vec<usize>, Fault> {
    if zones.len() > MAX_ZONES {
        return Err(Fault::TooManyZones(zones.len()));
    }
    let entries = zones
        .iter()
        .fold(0_usize, |n, zone| n.saturating_add(zone.models.len()));
    if entries > MAX_ENTRIES {
        return Err(Fault::TooManyZoneEntries(entries));
    }
    let mut ranked = Vec::new();
    for (index, zone) in zones.iter().enumerate() {
        let nearest = views
            .iter()
            .filter(|view| view.mask.sees(Some(&zone.mask)))
            .map(|view| zone.distance_squared(view.camera().position))
            .min_by(f64::total_cmp);
        if let Some(distance) = nearest
            && distance <= f64::from(zone.distance).powi(2)
        {
            ranked.push((distance, index));
        }
    }
    ranked.sort_unstable_by(|(da, a), (db, b)| da.total_cmp(db).then(a.cmp(b)));
    Ok(ranked.into_iter().map(|(_, index)| index).collect())
}

impl Game3dScene {
    /// После всех камер использует остаток бюджета для ближайших зон.
    /// `reserve_models` мест в кэше остаются недоступными для новых фоновых задач.
    /// Снимки и начатые ранее задачи могут использовать эти места.
    ///
    /// # Errors
    ///
    /// Возвращает ошибки обязательного набора, лимитов входа и публикации на GPU.
    /// Отказ проверки отдельной модели зоны отражается в `first_blocked`.
    #[doc = include_str!("zones.md")]
    pub fn prepare_snapshots_with_zones_for_frame(
        &mut self,
        frame: &RenderFrame<'_>,
        models: &Assets<Model>,
        views: &[SceneSnapshot3d],
        zones: &[ModelPrefetchZone3d<'_>],
        budget: SnapshotUploadBudget3d,
        reserve_models: usize,
    ) -> Result<ZoneUploadReport3d, Game3dSceneError> {
        let work = ZonePlan {
            visible: self.frame_plan(frame, models, views, budget)?,
            ranked: ranked_zones(views, zones)?,
        };
        self.publish_zones(frame, models, zones, work, budget, reserve_models)
    }

    pub(super) fn publish_zones(
        &mut self,
        frame: &RenderFrame<'_>,
        models: &Assets<Model>,
        zones: &[ModelPrefetchZone3d<'_>],
        work: ZonePlan,
        budget: SnapshotUploadBudget3d,
        reserve_models: usize,
    ) -> Result<ZoneUploadReport3d, Game3dSceneError> {
        let ZonePlan {
            visible: mut plan,
            ranked,
        } = work;
        let total = self.publish_plan(frame, models, &plan, budget)?;
        let mut report = ZoneUploadReport3d {
            active_zones: ranked.len(),
            visible_models: total.required_models,
            first_visible_pending: total.first_pending,
            total,
            blocked_models: 0,
            first_blocked: None,
        };
        let maximum = budget
            .maximum_resident_models
            .min(plan::MAX_MODELS)
            .saturating_sub(reserve_models);
        let max_buffer_size = frame.device().limits().max_buffer_size;
        for &model in ranked.into_iter().flat_map(|i| zones[i].models) {
            if !plan.required.insert(model) {
                continue;
            }
            report.total.required_models += 1;
            if self.is_model_resident(models, model) {
                report.total.already_resident += 1;
                continue;
            }
            if !report.visible_ready() || budget.exhausted(&report.total) {
                report.total.first_pending.get_or_insert(model);
                continue;
            }
            let request = match self.zone_request(
                models,
                model,
                &mut plan.resources,
                maximum,
                max_buffer_size,
            ) {
                Ok(request) => request,
                Err(error) => {
                    report.blocked_models += 1;
                    report
                        .first_blocked
                        .get_or_insert_with(|| (model, Box::new(error)));
                    report.total.first_pending.get_or_insert(model);
                    continue;
                }
            };
            if self.publish_request(frame, models, &request, budget, &mut report.total)? {
                report.total.published_models += 1;
            } else {
                report.total.first_pending.get_or_insert(model);
            }
        }
        report.total.occupied_models = self.occupied_models();
        Ok(report)
    }

    /// Освобождает до `maximum` готовых моделей из явно перечисленных неактивных зон.
    /// Вызовите между кадрами с полным набором актуальных камер и зон. Модели снимков,
    /// активных зон, частичные загрузки и очередь текстур защищены. Границы сохраняются.
    /// Возвращает число освобождённых моделей.
    ///
    /// # Errors
    ///
    /// Отклоняет несовместимые снимки и превышение лимитов до изменения кэша.
    pub fn release_inactive_zone_models(
        &mut self,
        views: &[SceneSnapshot3d],
        zones: &[ModelPrefetchZone3d<'_>],
        maximum: usize,
    ) -> Result<usize, Game3dSceneError> {
        self.check_views(views)?;
        let ranked = ranked_zones(views, zones)?;
        let mut protected = HashSet::new();
        let mut records = 0_usize;
        for batch in plan::groups(views).flat_map(ExtractedModels::batches) {
            records = records.saturating_add(batch.len());
            if records > plan::MAX_DRAWS {
                return Err(Fault::TooManyDraws(records).into());
            }
            protected.insert(batch.model());
        }
        for index in ranked {
            protected.extend(zones[index].models);
        }
        let mut released = 0;
        for &model in zones.iter().flat_map(|zone| zone.models) {
            if released == maximum {
                break;
            }
            if !protected.contains(&model) && self.evict_resident_model(model) {
                released += 1;
            }
        }
        Ok(released)
    }
}
