use rapier2d::prelude::{ActiveCollisionTypes, ColliderBuilder, RigidBodyBuilder, Vector};

use super::{BodyId2d, DynamicsBackendError2d, RapierDynamicsWorld2d, require_finite2};

const MIN_AREA_FACTOR: f32 = 1.0e-6;

impl RapierDynamicsWorld2d {
    /// Бюджет входа на одну оболочку до удаления повторов и внутренних точек.
    pub const MAX_CONVEX_POINTS: usize = 64;

    /// Максимальный модуль координаты для входа оболочки и концов отрезка луча.
    pub const MAX_GEOMETRY_COORDINATE: f32 = 1_048_576.0;

    /// Добавляет неподвижную выпуклую оболочку. `origin` задаёт начало локальных
    /// координат в мире. Точки можно передать в любом порядке. Впадины заполняются.
    ///
    /// # Errors
    ///
    /// До вставки проверяет число точек (3..=[`Self::MAX_CONVEX_POINTS`]),
    /// конечность, [`Self::MAX_GEOMETRY_COORDINATE`] и невырожденность оболочки.
    pub fn insert_fixed_convex_hull(
        &mut self,
        origin: [f32; 2],
        points: &[[f32; 2]],
    ) -> Result<BodyId2d, DynamicsBackendError2d> {
        let shape = convex_collider(origin, points)?;
        Ok(self.insert_body(origin, RigidBodyBuilder::fixed(), shape))
    }

    /// Добавляет динамическую оболочку с нулевой начальной скоростью.
    /// Rapier вычисляет центр масс и инерцию по форме. Начало координат сохраняется.
    ///
    /// # Errors
    ///
    /// Те же проверки до вставки, что у [`Self::insert_fixed_convex_hull`].
    pub fn insert_dynamic_convex_hull(
        &mut self,
        origin: [f32; 2],
        points: &[[f32; 2]],
    ) -> Result<BodyId2d, DynamicsBackendError2d> {
        let shape = convex_collider(origin, points)?;
        Ok(self.insert_body(origin, RigidBodyBuilder::dynamic(), shape))
    }

    /// Добавляет неподвижный датчик для динамических и кинематических тел.
    /// Пересечения доступны через [`Self::collect_trigger_overlaps`] после шага.
    ///
    /// # Errors
    ///
    /// Те же проверки до вставки, что у [`Self::insert_fixed_convex_hull`].
    pub fn insert_trigger_convex_hull(
        &mut self,
        origin: [f32; 2],
        points: &[[f32; 2]],
    ) -> Result<BodyId2d, DynamicsBackendError2d> {
        let shape = convex_collider(origin, points)?
            .sensor(true)
            .active_collision_types(
                ActiveCollisionTypes::default() | ActiveCollisionTypes::KINEMATIC_FIXED,
            );
        Ok(self.insert_body(origin, RigidBodyBuilder::fixed(), shape))
    }
}

pub(super) fn geometry_point(point: [f32; 2]) -> Result<Vector, DynamicsBackendError2d> {
    let v = Vector::from_array(require_finite2(point)?);
    if v.abs().max_element() > RapierDynamicsWorld2d::MAX_GEOMETRY_COORDINATE {
        return Err(DynamicsBackendError2d::GeometryOutOfRange);
    }
    Ok(v)
}

fn convex_collider(
    origin: [f32; 2],
    points: &[[f32; 2]],
) -> Result<ColliderBuilder, DynamicsBackendError2d> {
    let max = RapierDynamicsWorld2d::MAX_CONVEX_POINTS;
    if !(3..=max).contains(&points.len()) {
        return Err(DynamicsBackendError2d::ConvexPointCount {
            count: points.len(),
            max,
        });
    }
    let origin = geometry_point(origin)?;
    let mut local = Vec::with_capacity(points.len());
    for &point in points {
        let v = geometry_point(point)?;
        geometry_point((origin + v).to_array())?;
        local.push(v);
    }

    // Стабильный выбор крайних точек при любом обходе. Parry требует разные опоры.
    local.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    local.dedup();
    if local.len() < 3 || local[local.len() - 1].x - local[0].x < MIN_AREA_FACTOR {
        return Err(DynamicsBackendError2d::ConvexHullFailed);
    }
    let shape =
        ColliderBuilder::convex_hull(&local).ok_or(DynamicsBackendError2d::ConvexHullFailed)?;
    let polygon = shape
        .shape
        .as_convex_polygon()
        .ok_or(DynamicsBackendError2d::ConvexHullFailed)?;
    if !valid_hull(polygon.points(), Vector::ZERO) || !valid_hull(polygon.points(), origin) {
        return Err(DynamicsBackendError2d::ConvexHullFailed);
    }
    Ok(shape)
}

// После переноса в мир округление f32 может схлопнуть ребро или изменить обход.
// Площадь считаем относительно первой вершины, чтобы не вычитать большие произведения.
fn valid_hull(points: &[Vector], offset: Vector) -> bool {
    let first = points[0] + offset;
    let mut twice_area = 0.0;
    let mut min = first;
    let mut max = first;
    for i in 0..points.len() {
        let a = points[i] + offset;
        let b = points[(i + 1) % points.len()] + offset;
        let c = points[(i + 2) % points.len()] + offset;
        if (b - a).perp_dot(c - b) <= 0.0 {
            return false;
        }
        min = min.min(a);
        max = max.max(a);
        twice_area += (a - first).perp_dot(b - first);
    }
    let span = (max - min).max_element().max(1.0);
    twice_area >= 2.0 * MIN_AREA_FACTOR * span * span
}
