//! Запрос зазора в текущем состоянии Rapier, без шага и перемещения тел.

mod motion;

pub use motion::{TopDownMove2d, TopDownMoveError2d, TopDownMoveOptions2d, TopDownMoveStatus2d};

use std::{error::Error, fmt};

use rapier2d::parry::{
    partitioning::TraversalAction,
    query::{
        ClosestPoints, RayCast, ShapeCastOptions, ShapeCastStatus, cast_shapes, closest_points,
        contact,
    },
    shape::Shape,
};
use rapier2d::prelude::{Aabb, Ball, Capsule, Collider, Cuboid, Pose, Ray, Rotation, Vector};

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
    motion: Option<Vector>,
}

struct Impact {
    hit: ShapeCastHit2d,
    overlap: bool,
}

impl Sweep {
    fn new(path: Ray2d, shape: CastShape2d, distance: f32) -> Result<Self, ShapeCastError2d> {
        let distance = require_positive_2d(distance)?;
        let origin = geometry_point([path.origin().x, path.origin().y])?;
        let dir = Vector::new(path.direction().x, path.direction().y);
        Self::checked(Ray::new(origin, dir), shape, distance, None)
    }

    fn checked(
        ray: Ray,
        shape: CastShape2d,
        distance: f32,
        motion: Option<Vector>,
    ) -> Result<Self, ShapeCastError2d> {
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
            let start = f64::from(ray.origin[axis]);
            let end = start
                + motion.map_or_else(
                    || f64::from(ray.dir[axis]) * f64::from(distance),
                    |delta| f64::from(delta[axis]),
                );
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
            ray,
            distance,
            extent: Vector::new(radius, radius + half),
            motion,
        })
    }

    fn entry(&self, bounds: Aabb) -> Option<f32> {
        if self.distance == 0.0 {
            let center = self.ray.origin;
            return (bounds.mins.cmple(center + self.extent).all()
                && bounds.maxs.cmpge(center - self.extent).all())
            .then_some(0.0);
        }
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
    ) -> Result<Option<Impact>, ShapeCastError2d> {
        let Some(delta) = self.motion else {
            return self.against_pair(shape, collider.shape(), collider, body, entry);
        };
        if self.outside_path(delta, shape, collider) {
            return Ok(None);
        }
        // На стыке тайлов касание угла по касательной может выглядеть для GJK
        // как чуть более ранний удар. Опорная грань отделяет весь путь.
        if collider.position().rotation == Rotation::IDENTITY
            && let Some(tile) = collider.shape().as_cuboid()
        {
            let offset = self.ray.origin.as_dvec2() - collider.position().translation.as_dvec2();
            let reach = tile.half_extents.as_dvec2() + self.extent.as_dvec2();
            if (0..2).any(|axis| {
                offset[axis].abs() >= reach[axis]
                    && offset[axis] * f64::from(self.ray.dir[axis]) >= 0.0
            }) {
                return Ok(None);
            }
        }
        if let Some(polygon) = collider.shape().as_convex_polygon() {
            use motion::polygon::PolygonCast;
            match self.cast_polygon(shape, polygon, collider.position(), body)? {
                PolygonCast::Clear => return Ok(None),
                PolygonCast::Face {
                    distance,
                    point,
                    normal,
                } => {
                    return self.impact(collider, body, distance, point, normal, false);
                }
                PolygonCast::CheckShape => {}
            }
        }
        if let Some(capsule) = shape.as_capsule()
            && collider.position().rotation == Rotation::IDENTITY
        {
            return self.against_aligned(capsule, collider, body, entry);
        }
        self.against_pair(shape, collider.shape(), collider, body, entry)
    }

    // У параллельных сторон GJK иногда меняет нормаль между шагами.
    // Перенос осевого отрезка на препятствие даёт эквивалентный запрос
    // Rapier для круга с одной ближайшей точкой.
    fn against_aligned(
        &self,
        probe: &Capsule,
        collider: &Collider,
        body: BodyId2d,
        entry: f32,
    ) -> Result<Option<Impact>, ShapeCastError2d> {
        let tile;
        let round;
        let obstacle = collider.shape();
        let extra = probe.half_height();
        let (extended, half, radius): (&dyn Shape, _, _) = if let Some(rect) = obstacle.as_cuboid()
        {
            let h = rect.half_extents;
            tile = Cuboid::new(Vector::new(h.x, h.y + extra));
            (&tile, h.y, 0.0)
        } else if let Some(capsule) = obstacle.as_capsule() {
            let h = capsule.half_height();
            round = Capsule::new_y(h + extra, capsule.radius);
            (&round, h, capsule.radius)
        } else if let Some(ball) = obstacle.as_ball() {
            round = Capsule::new_y(extra, ball.radius);
            (&round, 0.0, ball.radius)
        } else {
            return self.against_pair(probe, obstacle, collider, body, entry);
        };
        let ball = Ball::new(probe.radius);
        let mut impact = self.against_pair(&ball, extended, collider, body, entry)?;
        if let Some(contact) = &mut impact {
            // Возвращаем точку на исходной стене или на её закруглении.
            let y = collider.position().translation.y;
            let end = contact.hit.normal.y * radius;
            contact.hit.point.y = (contact.hit.point.y - end).clamp(y - half, y + half) + end;
        }
        Ok(impact)
    }

    fn impact(
        &self,
        collider: &Collider,
        body: BodyId2d,
        distance: f32,
        point: Vector,
        normal: Vector,
        overlap: bool,
    ) -> Result<Option<Impact>, ShapeCastError2d> {
        let point = point + collider.position().translation;
        let normal = normal
            .try_normalize()
            .ok_or(ShapeCastError2d::InvalidContact(body))?;
        if !point.is_finite() || !(0.0..=self.distance).contains(&distance) {
            return Err(ShapeCastError2d::InvalidContact(body));
        }
        // Опорная прямая выпуклой формы отделяет её от всего отрезка
        // при выходе или скольжении. Другие коллайдеры тела остаются в запросе.
        if self.motion.is_some() && !overlap && normal.dot(self.ray.dir) >= 0.0 {
            return Ok(None);
        }
        Ok(Some(Impact {
            hit: ShapeCastHit2d {
                body,
                distance,
                point: Vec2::new(point.x, point.y),
                normal: Vec2::new(normal.x, normal.y),
                is_sensor: collider.is_sensor(),
            },
            overlap: self.motion.is_some() && overlap,
        }))
    }

    fn against_pair(
        &self,
        shape: &dyn Shape,
        obstacle: &dyn Shape,
        collider: &Collider,
        body: BodyId2d,
        entry: f32,
    ) -> Result<Option<Impact>, ShapeCastError2d> {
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
        // При начальном пересечении witness прямого cast двух кругов может лежать
        // внутри препятствия. Контакт даёт точку именно на его поверхности.
        if skip == 0.0
            && let Some(hit) = contact(&fixed, obstacle, &moving, shape, 0.0)
                .map_err(|_| ShapeCastError2d::Unsupported(body))?
            && (self.motion.is_none() || hit.dist <= 0.0)
        {
            return self.impact(collider, body, 0.0, hit.point1, hit.normal1, hit.dist < 0.0);
        }
        let Some(hit) = cast_shapes(
            &fixed,
            Vector::ZERO,
            obstacle,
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
                obstacle,
                shape,
                moving.translation + self.ray.dir * time,
            )
        };
        let mut time = hit.time_of_impact;
        let (mut point, mut delta) = project(time)?;
        // Около касательной малый зазор даёт заметную ошибку пути.
        // Опорная плоскость даёт нижнюю границу шага до контакта.
        let refinements = if self.motion.is_some() { 12 } else { 3 };
        for _ in 0..refinements {
            let length = f64::from(delta.x).hypot(f64::from(delta.y));
            let gap = length - f64::from(self.extent.x);
            let approach = -delta.dot(self.ray.dir);
            if (self.motion.is_none() && gap <= 0.0) || approach <= 0.0 {
                break;
            }
            let next = time + (gap * length / f64::from(approach)) as f32;
            // Если GJK остановился за поверхностью, для перемещения нужна
            // поправка и назад. Начальная позиция уже проверена отдельно.
            let next = next.max(0.0);
            if next == time {
                break;
            }
            if next > self.distance - skip {
                return Ok(None);
            }
            time = next;
            (point, delta) = project(time)?;
        }
        self.impact(collider, body, skip + time, point, delta, false)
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
        let mut result = ShapeCastResult2d::default();
        self.cast_sweep(&sweep, shape, options, &mut result)?;
        Ok(result)
    }

    // Сбрасываем только попадание. Узлы и кандидаты оплачиваются один раз
    // из общего бюджета на все последовательные участки движения.
    fn cast_sweep(
        &self,
        sweep: &Sweep,
        shape: CastShape2d,
        options: ShapeCastOptions2d,
        result: &mut ShapeCastResult2d,
    ) -> Result<bool, ShapeCastError2d> {
        let mut nearest = None;
        let mut best = None;
        let mut starts_inside = false;
        self.visit_shape_candidates(
            sweep,
            shape,
            options,
            result,
            |probe, collider, body, entry, leaf| {
                if let Some(Impact { hit, overlap }) =
                    sweep.against(probe, collider, body, entry)?
                {
                    let key = (
                        !overlap,
                        hit.distance,
                        body.index(),
                        body.generation(),
                        leaf,
                    );
                    if nearest.is_none_or(|old| key < old) {
                        nearest = Some(key);
                        starts_inside = overlap;
                        best = Some(hit);
                    }
                }
                Ok(())
            },
        )?;
        result.hit = best;
        Ok(starts_inside)
    }

    fn visit_shape_candidates(
        &self,
        sweep: &Sweep,
        shape: CastShape2d,
        options: ShapeCastOptions2d,
        result: &mut ShapeCastResult2d,
        mut visit: impl FnMut(&dyn Shape, &Collider, BodyId2d, f32, u32) -> Result<(), ShapeCastError2d>,
    ) -> Result<(), ShapeCastError2d> {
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
            if let Err(err) = visit(probe, collider, body, entry, leaf) {
                error = Some(err);
                return TraversalAction::EarlyExit;
            }
            TraversalAction::Prune
        });
        error.map_or(Ok(()), Err)
    }
}
