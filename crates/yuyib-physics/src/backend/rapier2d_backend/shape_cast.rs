//! Запрос зазора в текущем состоянии Rapier, без шага и перемещения тел.

use std::{error::Error, fmt};

use rapier2d::parry::{
    partitioning::TraversalAction,
    query::{
        ClosestPoints, RayCast, ShapeCastOptions, ShapeCastStatus, cast_shapes, closest_points,
        contact,
    },
    shape::Shape,
};
use rapier2d::prelude::{Aabb, Ball, Capsule, Collider, Pose, Ray, Vector};

use crate::{Ray2d, Vec2};

use super::{
    BodyId2d, CollisionGroups2d, DynamicsBackendError2d, RapierDynamicsWorld2d,
    body_id_from_handle, convex::geometry_point, require_positive_2d,
};

/// Фигура с центром на траектории. Размеры в единицах мира.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CastShape2d {
    /// Круг.
    Circle {
        /// Положительный радиус.
        radius: f32,
    },
    /// Капсула вдоль мировой оси Y, как у кинематического персонажа.
    CapsuleY {
        /// Половина расстояния между центрами закруглений, без радиуса.
        half_height: f32,
        /// Положительный радиус обоих закруглений.
        radius: f32,
    },
}

/// Фильтрация и ограничения одного вызова [`RapierDynamicsWorld2d::cast_shape`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShapeCastOptions2d {
    /// Взаимная проверка групп, по умолчанию все.
    pub groups: CollisionGroups2d,
    /// Пропустить все коллайдеры этого тела в текущем мире.
    pub ignored: Option<BodyId2d>,
    /// Учитывать датчики как препятствия. По умолчанию выключено.
    pub include_sensors: bool,
    /// Бюджет всех посещённых узлов BVH, включая отсечённые ветви.
    pub max_nodes: usize,
    /// Бюджет живых кандидатов до фильтров и точного теста.
    pub max_candidates: usize,
}

impl ShapeCastOptions2d {
    /// Жёсткий предел обхода дерева даже при большем `max_nodes`.
    pub const MAX_NODES: usize = 1_048_576;
    /// Жёсткий предел числа кандидатов даже при большем `max_candidates`.
    pub const MAX_CANDIDATES: usize = 65_536;
}

impl Default for ShapeCastOptions2d {
    fn default() -> Self {
        Self {
            groups: CollisionGroups2d::all(),
            ignored: None,
            include_sensors: false,
            max_nodes: 16_384,
            max_candidates: 256,
        }
    }
}

/// Первое касание. Все координаты и расстояния заданы в мире.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeCastHit2d {
    /// Тело препятствия.
    pub body: BodyId2d,
    /// Путь центра фигуры. Ноль при начальном касании или пересечении.
    pub distance: f32,
    /// Точка на поверхности препятствия. Центр даёт [`Ray2d::point_at`].
    pub point: Vec2,
    /// Единичная внешняя нормаль препятствия в точке контакта.
    pub normal: Vec2,
    /// Попадание в датчик.
    pub is_sensor: bool,
}

/// Результат полного запроса, включая стоимость свободного прохода.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[must_use]
pub struct ShapeCastResult2d {
    /// `None` означает свободную траекторию до указанной дистанции включительно.
    pub hit: Option<ShapeCastHit2d>,
    /// Узлы BVH, включая листья и отсечённые ветви.
    pub visited_nodes: usize,
    /// Живые коллайдеры в расширенных границах до фильтров.
    pub candidates: usize,
    /// Коллайдеры, прошедшие фильтры для точной проверки формы.
    pub tested: usize,
}

/// Запрос не дал полного ответа. Любое частичное попадание отброшено.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ShapeCastError2d {
    /// Неверные размеры, область запроса или идентификатор тела.
    Input(DynamicsBackendError2d),
    /// Границы фигуры сливаются в точности `f32`.
    UnrepresentableShape,
    /// Следующий узел превысил эффективный предел обхода.
    NodeLimit {
        /// Число уже проверенных узлов.
        limit: usize,
    },
    /// Следующий живой лист превысил эффективный предел кандидатов.
    CandidateLimit {
        /// Число уже проверенных кандидатов.
        limit: usize,
    },
    /// Rapier не поддерживает эту пару форм.
    Unsupported(BodyId2d),
    /// Точный тест не сошёлся или не дал конечной геометрии контакта.
    InvalidContact(BodyId2d),
}

impl From<DynamicsBackendError2d> for ShapeCastError2d {
    fn from(error: DynamicsBackendError2d) -> Self {
        Self::Input(error)
    }
}

impl fmt::Display for ShapeCastError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(error) => error.fmt(f),
            Self::UnrepresentableShape => f.write_str("2d cast shape collapses at this position"),
            Self::NodeLimit { limit } => write!(f, "2d shape cast exceeded {limit} BVH nodes"),
            Self::CandidateLimit { limit } => {
                write!(f, "2d shape cast exceeded {limit} candidates")
            }
            Self::Unsupported(body) => write!(f, "unsupported 2d shape cast against {body:?}"),
            Self::InvalidContact(body) => write!(f, "invalid 2d cast contact with {body:?}"),
        }
    }
}

impl Error for ShapeCastError2d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Input(error) => Some(error),
            _ => None,
        }
    }
}

// В момент удара центральная точка круга или осевой отрезок капсулы
// отстоят от препятствия на радиус. Берём обе точки в системе препятствия
// с мировыми осями, чтобы не вычитать большие координаты после округления.
fn surface_offset(
    body: BodyId2d,
    fixed: &Pose,
    obstacle: &dyn Shape,
    probe: &dyn Shape,
    center: Vector,
) -> Result<(Vector, Vector), ShapeCastError2d> {
    let (point, axis) = if let Some(capsule) = probe.as_capsule() {
        let pair = closest_points(
            fixed,
            obstacle,
            &Pose::from_translation(center),
            &capsule.segment,
            2.0 * capsule.radius,
        )
        .map_err(|_| ShapeCastError2d::Unsupported(body))?;
        let ClosestPoints::WithinMargin(a, b) = pair else {
            return Err(ShapeCastError2d::InvalidContact(body));
        };
        (a, b)
    } else {
        (obstacle.project_point(fixed, center, false).point, center)
    };
    Ok((point, axis - point))
}

struct Sweep {
    ray: Ray,
    distance: f32,
    extent: Vector,
}

impl Sweep {
    fn new(path: Ray2d, shape: CastShape2d, distance: f32) -> Result<Self, ShapeCastError2d> {
        let distance = require_positive_2d(distance)?;
        let origin = geometry_point([path.origin().x, path.origin().y])?;
        let dir = Vector::new(path.direction().x, path.direction().y);
        let (half, radius) = match shape {
            CastShape2d::Circle { radius } => (0.0, radius),
            CastShape2d::CapsuleY {
                half_height,
                radius,
            } => (require_positive_2d(half_height)?, radius),
        };
        let radius = require_positive_2d(radius)?;
        // Проверяем всю фигуру на обоих концах до округления координат в f32.
        for axis in 0..2 {
            let segment = if axis == 1 { half } else { 0.0 };
            let limit = f64::from(RapierDynamicsWorld2d::MAX_GEOMETRY_COORDINATE);
            let start = f64::from(origin[axis]);
            let end = start + f64::from(dir[axis]) * f64::from(distance);
            for center in [start, end] {
                if center.abs() + f64::from(segment) + f64::from(radius) > limit {
                    return Err(DynamicsBackendError2d::GeometryOutOfRange.into());
                }
                let c = center as f32;
                let lo = c - segment;
                let hi = c + segment;
                if lo - radius >= lo || hi + radius <= hi || (segment > 0.0 && lo == hi) {
                    return Err(ShapeCastError2d::UnrepresentableShape);
                }
            }
        }
        if radius * radius < f32::MIN_POSITIVE || (half > 0.0 && radius + half == radius) {
            return Err(ShapeCastError2d::UnrepresentableShape);
        }
        Ok(Self {
            ray: Ray::new(origin, dir),
            distance,
            extent: Vector::new(radius, radius + half),
        })
    }

    fn entry(&self, bounds: Aabb) -> Option<f32> {
        Aabb::new(bounds.mins - self.extent, bounds.maxs + self.extent).cast_local_ray(
            &self.ray,
            self.distance,
            true,
        )
    }

    fn against(
        &self,
        shape: &dyn Shape,
        collider: &Collider,
        body: BodyId2d,
        entry: f32,
    ) -> Result<Option<ShapeCastHit2d>, ShapeCastError2d> {
        let target = collider.position();
        let origin = self.ray.origin.as_dvec2() - target.translation.as_dvec2();
        let dir = self.ray.dir.as_dvec2();
        // В тесте двух кругов разность квадратов теряет малый радиус.
        // Подходим на удвоенную сумму радиусов, в том числе когда зазор
        // меньше запаса BVH. Эта часть пути заведомо свободна.
        let skip = if let Some(ball) = collider.shape().as_ball() {
            let reach = f64::from(ball.radius) + f64::from(self.extent.y);
            ((origin.length() - 2.0 * reach) / dir.length()).max(0.0) as f32
        } else {
            // Отступ покрывает погрешность входа в AABB на длинном пути.
            (entry - self.extent.x.max(4.0 * f32::EPSILON * entry)).max(0.0)
        };
        if skip > self.distance {
            return Ok(None);
        }
        let moving = Pose::from_translation((origin + dir * f64::from(skip)).as_vec2());
        let fixed = Pose {
            translation: Vector::ZERO,
            ..*target
        };
        let impact = |distance: f32, point: Vector, normal: Vector| {
            let point = point + target.translation;
            let normal = normal
                .try_normalize()
                .ok_or(ShapeCastError2d::InvalidContact(body))?;
            if !point.is_finite() || !(0.0..=self.distance).contains(&distance) {
                return Err(ShapeCastError2d::InvalidContact(body));
            }
            Ok(Some(ShapeCastHit2d {
                body,
                distance,
                point: Vec2::new(point.x, point.y),
                normal: Vec2::new(normal.x, normal.y),
                is_sensor: collider.is_sensor(),
            }))
        };
        // При начальном пересечении witness прямого cast двух кругов может лежать
        // внутри препятствия. Контакт даёт точку именно на его поверхности.
        if skip == 0.0
            && let Some(hit) = contact(&fixed, collider.shape(), &moving, shape, 0.0)
                .map_err(|_| ShapeCastError2d::Unsupported(body))?
        {
            return impact(0.0, hit.point1, hit.normal1);
        }
        let Some(hit) = cast_shapes(
            &fixed,
            Vector::ZERO,
            collider.shape(),
            &moving,
            self.ray.dir,
            shape,
            ShapeCastOptions::with_max_time_of_impact(self.distance - skip),
        )
        .map_err(|_| ShapeCastError2d::Unsupported(body))?
        else {
            return Ok(None);
        };
        if matches!(
            hit.status,
            ShapeCastStatus::Failed | ShapeCastStatus::OutOfIterations
        ) {
            return Err(ShapeCastError2d::InvalidContact(body));
        }
        // Точка GJK на длинном ребре может оказаться смещена вдоль скоса.
        let project = |time| {
            surface_offset(
                body,
                &fixed,
                collider.shape(),
                shape,
                moving.translation + self.ray.dir * time,
            )
        };
        let mut time = hit.time_of_impact;
        let (mut point, mut delta) = project(time)?;
        // Около касательной малый зазор даёт заметную ошибку пути.
        // Опорная плоскость даёт нижнюю границу шага до контакта.
        for _ in 0..3 {
            let length = f64::from(delta.x).hypot(f64::from(delta.y));
            let gap = length - f64::from(self.extent.x);
            let approach = -delta.dot(self.ray.dir);
            if gap <= 0.0 || approach <= 0.0 {
                break;
            }
            let next = time + (gap * length / f64::from(approach)) as f32;
            if next == time {
                break;
            }
            if next > self.distance - skip {
                return Ok(None);
            }
            time = next;
            (point, delta) = project(time)?;
        }
        impact(skip + time, point, delta)
    }
}

impl RapierDynamicsWorld2d {
    /// Проверяет перемещение круга или вертикальной капсулы по траектории центра.
    /// Направление нормализует [`Ray2d::new`]. Учитывает текущее положение
    /// коллайдеров, включая правки до шага. Начальное пересечение блокирует
    /// движение даже при выходе из препятствия.
    ///
    /// # Errors
    ///
    /// Возвращает [`ShapeCastError2d`] при неверном входе, превышении бюджета
    /// или недостоверной геометрии контакта.
    ///
    #[doc = include_str!("shape_cast.md")]
    pub fn cast_shape(
        &self,
        path: Ray2d,
        shape: CastShape2d,
        max_distance: f32,
        options: ShapeCastOptions2d,
    ) -> Result<ShapeCastResult2d, ShapeCastError2d> {
        let sweep = Sweep::new(path, shape, max_distance)?;
        let probe: &dyn Shape = match shape {
            CastShape2d::Circle { radius } => &Ball::new(radius),
            CastShape2d::CapsuleY {
                half_height,
                radius,
            } => &Capsule::new_y(half_height, radius),
        };
        let queries =
            self.filtered_queries(options.groups, options.ignored, options.include_sensors)?;
        let max_nodes = options.max_nodes.min(ShapeCastOptions2d::MAX_NODES);
        let max_candidates = options
            .max_candidates
            .min(ShapeCastOptions2d::MAX_CANDIDATES);
        let mut result = ShapeCastResult2d::default();
        let mut nearest = None;
        let mut error = None;
        queries.bvh.traverse(|node| {
            if result.visited_nodes == max_nodes {
                error = Some(ShapeCastError2d::NodeLimit { limit: max_nodes });
                return TraversalAction::EarlyExit;
            }
            result.visited_nodes += 1;
            let Some(entry) = sweep.entry(node.aabb()) else {
                return TraversalAction::Prune;
            };
            let Some(leaf) = node.leaf_data() else {
                return TraversalAction::Continue;
            };
            // Между снятием чанка и шагом Rapier лист может пережить коллайдер.
            let Some((collider, handle)) = self.colliders.get_unknown_gen(leaf) else {
                return TraversalAction::Prune;
            };
            if result.candidates == max_candidates {
                error = Some(ShapeCastError2d::CandidateLimit {
                    limit: max_candidates,
                });
                return TraversalAction::EarlyExit;
            }
            result.candidates += 1;
            if !queries.filter.test(&self.bodies, handle, collider) {
                return TraversalAction::Prune;
            }
            let Some(parent) = collider.parent() else {
                return TraversalAction::Prune;
            };
            let body = body_id_from_handle(parent);
            result.tested += 1;
            match sweep.against(probe, collider, body, entry) {
                Ok(Some(hit)) => {
                    let key = (hit.distance, body.index(), body.generation(), leaf);
                    if nearest.is_none_or(|old| key < old) {
                        nearest = Some(key);
                        result.hit = Some(hit);
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    error = Some(err);
                    return TraversalAction::EarlyExit;
                }
            }
            TraversalAction::Prune
        });
        error.map_or(Ok(result), Err)
    }
}
