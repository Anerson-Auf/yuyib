#[cfg(test)]
#[path = "relocate_tests.rs"]
mod tests;

use rapier2d::parry::query::intersection_test;
use rapier2d::prelude::{Collider, Pose, Rotation, Shape, Vector};

use crate::backend::rapier2d_backend::to_interaction_groups;

use super::{
    BodyId2d, CollisionGroups2d, RapierDynamicsWorld2d, ShapeCastError2d, ShapeCastResult2d, Sweep,
    TopDownMoveError2d, TopDownMoveOptions2d, geometry_point,
};

impl Sweep {
    // GJK может пропустить точное касание грани или двух параллельных капсул.
    // Берём рёбра выпуклой стены либо ось второй капсулы и сумму радиусов.
    fn touches_edges(&self, points: &[Vector], pose: &Pose, half: f64, extra_radius: f32) -> bool {
        let origin = self.ray.origin.as_dvec2() - pose.translation.as_dvec2();
        let vertex = |p: Vector| (pose.rotation * p).as_dvec2() - origin;
        let radius_sq = (f64::from(self.extent.x) + f64::from(extra_radius)).powi(2);
        let mut a = vertex(points[points.len() - 1]);
        let mut inside = points.len() >= 3;
        for &p in points {
            let b = vertex(p);
            let edge = b - a;
            let cross = a.perp_dot(b);
            inside &= cross >= 0.0;
            if edge.x != 0.0 && a.x * b.x <= 0.0 && cross.abs() <= half * edge.x.abs() {
                return true;
            }
            // У непересекающихся отрезков хотя бы одна ближайшая точка
            // совпадает с концом ребра или оси.
            let dy = (a.y.abs() - half).max(0.0);
            if a.x * a.x + dy * dy <= radius_sq {
                return true;
            }
            let length_sq = edge.length_squared();
            for y in [-half, half] {
                let along = (y - a.y) * edge.y - a.x * edge.x;
                if length_sq > 0.0
                    && (0.0..=length_sq).contains(&along)
                    && (cross + y * edge.x).powi(2) <= radius_sq * length_sq
                {
                    return true;
                }
            }
            a = b;
        }
        inside
    }

    fn overlaps_at_origin(
        &self,
        probe: &dyn Shape,
        collider: &Collider,
        body: BodyId2d,
    ) -> Result<bool, ShapeCastError2d> {
        let obstacle = collider.shape();
        let fixed = collider.position();
        let half = probe
            .as_capsule()
            .map_or(0.0, |c| f64::from(c.half_height()));
        if let Some(polygon) = obstacle.as_convex_polygon() {
            return Ok(self.touches_edges(polygon.points(), fixed, half, 0.0));
        }
        if let Some(capsule) = obstacle.as_capsule() {
            let segment = capsule.segment;
            return Ok(self.touches_edges(&[segment.a, segment.b], fixed, half, capsule.radius));
        }
        if let Some(tile) = obstacle.as_cuboid() {
            if fixed.rotation != Rotation::IDENTITY {
                let h = tile.half_extents;
                let p = Vector::new(-h.x, h.y);
                return Ok(self.touches_edges(&[h, p, -h, -p], fixed, half, 0.0));
            }
            let offset = (self.ray.origin.as_dvec2() - fixed.translation.as_dvec2()).abs();
            let gap = offset - tile.half_extents.as_dvec2();
            let radius = f64::from(self.extent.x);
            let dx = gap.x.max(0.0);
            let dy = (gap.y - half).max(0.0);
            return Ok(dx * dx + dy * dy <= radius * radius);
        }
        intersection_test(
            &Pose::from_translation(self.ray.origin),
            probe,
            fixed,
            obstacle,
        )
        .map_err(|_| ShapeCastError2d::Unsupported(body))
    }
}

impl RapierDynamicsWorld2d {
    /// Переносит круг или вертикальную капсулу в свободную точку и меняет группы.
    /// Путь до неё не проверяется. Учитываются текущие положения других тел
    /// и обе маски новых групп. Касание блокирует перенос. Датчики участвуют
    /// при `include_sensors`. Запрос расходует одну итерацию, `slide` не влияет.
    ///
    /// Новая позиция сразу видна запросам и заменяет отложенную цель.
    /// Шаг мира не выполняется.
    ///
    /// # Errors
    ///
    /// Возвращает [`TopDownMoveError2d::DestinationBlocked`] при занятой точке.
    /// Неизвестное или неподходящее тело, недопустимая геометрия и исчерпание
    /// бюджета также оставляют позицию, цель и группы без изменений.
    pub fn relocate_kinematic_top_down(
        &mut self,
        body: BodyId2d,
        destination: [f32; 2],
        groups: CollisionGroups2d,
        options: TopDownMoveOptions2d,
    ) -> Result<(), TopDownMoveError2d> {
        let (_, handle, shape) = self.top_down_actor(body)?;
        let center = geometry_point(destination)?;
        let sweep = Sweep::movement(center, shape, Vector::ZERO)?;
        if options.max_iterations == 0 {
            return Err(TopDownMoveError2d::IterationLimit { limit: 0 });
        }

        let mut blocked = None;
        let key = |id: BodyId2d| (id.index(), id.generation());
        self.visit_shape_candidates(
            &sweep,
            shape,
            options.cast_options(groups, Some(body)),
            &mut ShapeCastResult2d::default(),
            |probe, collider, other, _, _| {
                if sweep.overlaps_at_origin(probe, collider, other)?
                    && blocked.is_none_or(|(old, _)| key(other) < key(old))
                {
                    blocked = Some((other, collider.is_sensor()));
                }
                Ok(())
            },
        )?;
        if let Some((body, is_sensor)) = blocked {
            return Err(TopDownMoveError2d::DestinationBlocked { body, is_sensor });
        }

        self.set_translation(body, destination)?;
        self.colliders[handle].set_collision_groups(to_interaction_groups(groups));
        Ok(())
    }
}
