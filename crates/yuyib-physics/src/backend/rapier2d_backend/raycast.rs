use rapier2d::parry::query::RayCast;
use rapier2d::prelude::{QueryFilter, QueryFilterFlags, QueryPipeline, Ray, Vector};

use crate::{Ray2d, Vec2};

use super::{
    BodyId2d, CollisionGroups2d, DynamicsBackendError2d, RapierDynamicsWorld2d,
    body_id_from_handle, convex::geometry_point, handle_from_body_id, require_positive_2d,
    to_interaction_groups,
};

impl RapierDynamicsWorld2d {
    pub(super) fn filtered_queries(
        &self,
        groups: CollisionGroups2d,
        ignored: Option<BodyId2d>,
        include_sensors: bool,
    ) -> Result<QueryPipeline<'_>, DynamicsBackendError2d> {
        let exclude_rigid_body = ignored
            .map(|id| {
                handle_from_body_id(id)
                    .filter(|&handle| self.bodies.contains(handle))
                    .ok_or(DynamicsBackendError2d::UnknownBody(id))
            })
            .transpose()?;
        let filter = QueryFilter {
            groups: Some(to_interaction_groups(groups)),
            exclude_rigid_body,
            flags: if include_sensors {
                QueryFilterFlags::empty()
            } else {
                QueryFilterFlags::EXCLUDE_SENSORS
            },
            ..QueryFilter::default()
        };
        Ok(self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &self.bodies,
            &self.colliders,
            filter,
        ))
    }

    /// Ближайшее пересечение с реальной формой Rapier. Возвращает тело, расстояние
    /// в единицах мира и внешнюю нормаль. Точку даёт [`Ray2d::point_at`].
    /// Для старта внутри расстояние равно нулю, нормаль направлена против луча.
    /// При равенстве расстояний побеждает меньшее значение `(index, generation)`.
    ///
    /// Учитывает вставки и [`Self::set_translation`] сразу, без шага симуляции.
    /// Группы проверяются в обе стороны. Односторонняя платформа видна с обеих сторон.
    /// Бюджет считает живые листья BVH до фильтров, включая датчики и `ignored`.
    ///
    /// # Errors
    ///
    /// Длина должна быть положительной и конечной, концы отрезка должны укладываться
    /// в [`Self::MAX_GEOMETRY_COORDINATE`]. Неизвестное тело даёт
    /// [`DynamicsBackendError2d::UnknownBody`]. При превышении бюджета возвращает
    /// [`DynamicsBackendError2d::RayCandidateLimit`] без частичного ответа.
    pub fn raycast(
        &self,
        ray: Ray2d,
        max_distance: f32,
        max_candidates: usize,
        groups: CollisionGroups2d,
        ignored: Option<BodyId2d>,
        include_sensors: bool,
    ) -> Result<Option<(BodyId2d, f32, Vec2)>, DynamicsBackendError2d> {
        let max_distance = require_positive_2d(max_distance)?;
        let origin = geometry_point([ray.origin().x, ray.origin().y])?;
        let end = ray.point_at(max_distance);
        geometry_point([end.x, end.y])?;
        let ray = Ray::new(origin, Vector::new(ray.direction().x, ray.direction().y));
        let queries = self.filtered_queries(groups, ignored, include_sensors)?;
        // intersect_ray отдаёт только попадания. Лимит должен учитывать и промахи
        // внутри AABB, поэтому обходим те же листья до точной проверки формы.
        let candidates = queries
            .bvh
            .leaves(|node| node.aabb().intersects_local_ray(&ray, max_distance))
            // Снятые до шага прямоугольники ещё имеют листья, но не коллайдеры.
            .filter_map(|leaf| self.colliders.get_unknown_gen(leaf));
        let mut nearest: Option<(BodyId2d, f32, Vec2)> = None;
        for (index, (collider, handle)) in candidates.enumerate() {
            if index >= max_candidates {
                return Err(DynamicsBackendError2d::RayCandidateLimit {
                    limit: max_candidates,
                });
            }
            if !queries.filter.test(&self.bodies, handle, collider) {
                continue;
            }
            let Some(parent) = collider.parent() else {
                continue;
            };
            let Some(hit) = collider.shape().cast_ray_and_get_normal(
                collider.position(),
                &ray,
                max_distance,
                true,
            ) else {
                continue;
            };
            let body = body_id_from_handle(parent);
            let distance = hit.time_of_impact;
            if nearest.is_none_or(|(prev, d, _)| {
                (distance, body.index(), body.generation()) < (d, prev.index(), prev.generation())
            }) {
                let normal = if distance == 0.0 {
                    -ray.dir
                } else {
                    hit.normal
                };
                nearest = Some((body, distance, Vec2::new(normal.x, normal.y)));
            }
        }
        Ok(nearest)
    }
}
