//! Кинематическое движение в плоскости без гравитации и понятия пола.

pub(super) mod polygon;
mod relocate;
#[cfg(test)]
mod tests;

use std::{error::Error, fmt};

use rapier2d::prelude::{
    Collider, ColliderBuilder, ColliderHandle, Ray, RigidBody, RigidBodyBuilder, RigidBodyType,
    Shape, Vector,
};

use crate::{BodyId2d, CollisionGroups2d, DynamicsBackendError2d, RapierDynamicsWorld2d};

use super::super::{handle_from_body_id, require_finite2, require_positive_2d};
use super::{
    CastShape2d, ShapeCastError2d, ShapeCastHit2d, ShapeCastOptions2d, ShapeCastResult2d, Sweep,
    geometry_point,
};

/// Политика и общий бюджет одного перемещения, включая все скольжения.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TopDownMoveOptions2d {
    /// После контакта проверить оставшееся смещение вдоль стены. Иначе остановиться.
    pub slide: bool,
    /// Считать датчики препятствиями. По умолчанию выключено.
    pub include_sensors: bool,
    /// Число непрерывных запросов формы. Первый запрос тоже считается.
    pub max_iterations: usize,
    /// Число посещённых узлов BVH, включая отсечённые ветви.
    pub max_nodes: usize,
    /// Число живых кандидатов до фильтров, включая само тело.
    pub max_candidates: usize,
}

impl TopDownMoveOptions2d {
    /// Верхняя граница числа отрезков и записей контакта за вызов.
    pub const MAX_ITERATIONS: usize = 16;

    fn cast_options(
        self,
        groups: CollisionGroups2d,
        ignored: Option<BodyId2d>,
    ) -> ShapeCastOptions2d {
        ShapeCastOptions2d {
            groups,
            ignored,
            include_sensors: self.include_sensors,
            max_nodes: self.max_nodes,
            max_candidates: self.max_candidates,
        }
    }
}

impl Default for TopDownMoveOptions2d {
    fn default() -> Self {
        let limits = ShapeCastOptions2d::default();
        Self {
            slide: true,
            include_sensors: false,
            max_iterations: 8,
            max_nodes: limits.max_nodes,
            max_candidates: limits.max_candidates,
        }
    }
}

/// Причина окончания полностью проверенного перемещения.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TopDownMoveStatus2d {
    /// Нулевое смещение. Запрос геометрии не выполнялся.
    Idle,
    /// Весь прямой отрезок свободен для движения.
    Free,
    /// После контакта пройден остаток вдоль стены.
    Slid,
    /// Остановка у препятствия, в углу или по политике без скольжения.
    Stopped,
    /// В исходной позиции уже есть проникновение. Позиция сохранена.
    InitialOverlap,
}

/// Доступное движение центра в мировых единицах и суммарная стоимость запроса.
#[derive(Clone, Debug, PartialEq)]
#[must_use]
pub struct TopDownMove2d {
    /// Конечная позиция центра.
    pub position: [f32; 2],
    /// Разность конечной и исходной позиций.
    pub translation: [f32; 2],
    /// Как закончился запрос.
    pub status: TopDownMoveStatus2d,
    /// Контакты в порядке движения. Расстояние отсчитывается от начала своего отрезка.
    pub hits: Vec<ShapeCastHit2d>,
    /// Число отрезков, включая свободный последний.
    pub iterations: usize,
    /// Узлы BVH за все отрезки.
    pub visited_nodes: usize,
    /// Живые кандидаты до фильтров за все отрезки.
    pub candidates: usize,
    /// Число точных тестов после фильтрации.
    pub tested: usize,
}

/// Движение не применено. Непроверенный остаток и частичный результат не выдаются.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum TopDownMoveError2d {
    /// Ошибка входа, проверки формы или общего бюджета узлов и кандидатов.
    Cast(ShapeCastError2d),
    /// Нужна позиционная кинематика с одним кругом или вертикальной капсулой.
    UnsupportedBody(BodyId2d),
    /// Целевая позиция занята с учётом новых групп столкновений.
    DestinationBlocked {
        /// Препятствие с наименьшим идентификатором среди пересечений.
        body: BodyId2d,
        /// Датчик при включённом `include_sensors`.
        is_sensor: bool,
    },
    /// Для проверки остатка нужен ещё один отрезок.
    IterationLimit {
        /// Эффективный предел с учётом жёсткой границы.
        limit: usize,
    },
}

impl From<ShapeCastError2d> for TopDownMoveError2d {
    fn from(error: ShapeCastError2d) -> Self {
        Self::Cast(error)
    }
}

impl From<DynamicsBackendError2d> for TopDownMoveError2d {
    fn from(error: DynamicsBackendError2d) -> Self {
        Self::Cast(error.into())
    }
}

impl fmt::Display for TopDownMoveError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cast(error) => error.fmt(f),
            Self::UnsupportedBody(body) => write!(f, "unsupported 2d kinematic body {body:?}"),
            Self::DestinationBlocked { body, is_sensor } => {
                write!(
                    f,
                    "2d destination blocked by {body:?} (sensor = {is_sensor})"
                )
            }
            Self::IterationLimit { limit } => write!(f, "2d motion exceeded {limit} sweeps"),
        }
    }
}

impl Error for TopDownMoveError2d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Cast(error) => Some(error),
            _ => None,
        }
    }
}

impl Sweep {
    // У касательной небольшая погрешность времени удара даёт ложный наклон
    // нормали. Сравниваем проекции фигур поперёк пути до нормализации смещения.
    pub(super) fn outside_path(
        &self,
        delta: Vector,
        probe: &dyn Shape,
        collider: &Collider,
    ) -> bool {
        let pose = collider.position();
        let side = delta.as_dvec2().perp();
        let length = side.length();
        let offset = self.ray.origin.as_dvec2() - pose.translation.as_dvec2();
        let half = probe
            .as_capsule()
            .map_or(0.0, |c| f64::from(c.half_height()));
        let reach = f64::from(self.extent.x) * length + half * side.y.abs();
        let obstacle = collider.shape();
        let project = |p: Vector| (pose.rotation * p).as_dvec2().dot(side);
        let center = offset.dot(side);
        let width = if let Some(ball) = obstacle.as_ball() {
            f64::from(ball.radius) * length
        } else if let Some(capsule) = obstacle.as_capsule() {
            project(capsule.segment.a).abs() + f64::from(capsule.radius) * length
        } else if let Some(tile) = obstacle.as_cuboid() {
            project(Vector::X).abs() * f64::from(tile.half_extents.x)
                + project(Vector::Y).abs() * f64::from(tile.half_extents.y)
        } else if let Some(polygon) = obstacle.as_convex_polygon() {
            return polygon
                .points()
                .iter()
                .all(|&p| project(p) >= center + reach)
                || polygon
                    .points()
                    .iter()
                    .all(|&p| project(p) <= center - reach);
        } else {
            return false;
        };
        center.abs() >= reach + width
    }

    fn movement(
        center: Vector,
        shape: CastShape2d,
        delta: Vector,
    ) -> Result<Self, ShapeCastError2d> {
        let distance = delta.x.hypot(delta.y);
        if !distance.is_finite() {
            return Err(DynamicsBackendError2d::GeometryOutOfRange.into());
        }
        let dir = if distance > 0.0 {
            delta / distance
        } else {
            Vector::X
        };
        Self::checked(Ray::new(center, dir), shape, distance, Some(delta))
    }

    fn skin(&self) -> f32 {
        self.extent.x * 1.0e-5
    }

    fn advance(&self, hit: ShapeCastHit2d) -> Vector {
        // Отступ задаём по нормали. При пологом входе одинаковый отступ по
        // траектории теряется в округлении и следующий запрос стартует в стене.
        let normal = Vector::new(hit.normal.x, hit.normal.y);
        let approach = -normal.dot(self.ray.dir);
        let travel = (hit.distance - self.skin() / approach).next_down().max(0.0);
        self.ray.dir.mul_add(Vector::splat(travel), self.ray.origin)
    }
}

impl RapierDynamicsWorld2d {
    /// Добавляет позиционное кинематическое тело с круглым коллайдером.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку для неконечного центра или неположительного либо
    /// неконечного радиуса, как у [`Self::insert_kinematic_position_capsule`].
    pub fn insert_kinematic_position_ball(
        &mut self,
        center: [f32; 2],
        radius: f32,
    ) -> Result<BodyId2d, DynamicsBackendError2d> {
        let center = require_finite2(center)?;
        let radius = require_positive_2d(radius)?;
        Ok(self.insert_body(
            center,
            RigidBodyBuilder::kinematic_position_based().lock_rotations(),
            ColliderBuilder::ball(radius).friction(0.0),
        ))
    }

    /// Проверяет движение без создания или перемещения тела. Все размеры и
    /// смещения заданы в мировых единицах. Группы проверяются в обе стороны.
    ///
    /// # Errors
    ///
    /// [`TopDownMoveError2d`] при неверном входе, недостоверном контакте
    /// или нехватке бюджета на весь путь.
    pub fn resolve_top_down_motion(
        &self,
        center: [f32; 2],
        shape: CastShape2d,
        translation: [f32; 2],
        groups: CollisionGroups2d,
        ignored: Option<BodyId2d>,
        options: TopDownMoveOptions2d,
    ) -> Result<TopDownMove2d, TopDownMoveError2d> {
        use TopDownMoveStatus2d::{Free, Idle, InitialOverlap, Slid, Stopped};

        let origin = geometry_point(center)?;
        let mut delta = Vector::from_array(require_finite2(translation)?);
        let mut position = origin;
        let mut work = ShapeCastResult2d::default();
        let mut hits = Vec::new();
        let mut iterations = 0;
        let limit = options
            .max_iterations
            .min(TopDownMoveOptions2d::MAX_ITERATIONS);
        let filter = options.cast_options(groups, ignored);
        let mut previous: Option<Vector> = None;
        let status = loop {
            let sweep = Sweep::movement(position, shape, delta)?;
            if sweep.distance == 0.0 {
                self.filtered_queries(groups, ignored, options.include_sensors)?;
                break Idle;
            }
            if iterations == limit {
                return Err(TopDownMoveError2d::IterationLimit { limit });
            }
            iterations += 1;
            let inside = self.cast_sweep(&sweep, shape, filter, &mut work)?;
            let target = position + delta;
            let Some(hit) = work.hit else {
                position = target;
                break if hits.is_empty() { Free } else { Slid };
            };
            hits.push(hit);
            if inside {
                if iterations > 1 {
                    return Err(ShapeCastError2d::InvalidContact(hit.body).into());
                }
                break InitialOverlap;
            }
            let next = sweep.advance(hit);
            let stationary = next.abs_diff_eq(position, sweep.skin());
            position = next;
            if !options.slide || hit.distance >= sweep.distance {
                break Stopped;
            }
            let normal = Vector::new(hit.normal.x, hit.normal.y);
            let tangent = normal.perp();
            delta = tangent * tangent.dot(target - position);
            // В тесном углу вторая проекция может снова вести в первую стену.
            // Считаем продвижение в пределах отступа округлением у вершины.
            if position + delta == position
                || (stationary && previous.is_some_and(|plane| plane.dot(delta) < 0.0))
            {
                break Stopped;
            }
            previous = Some(normal);
        };
        Ok(TopDownMove2d {
            position: position.to_array(),
            translation: (position - origin).to_array(),
            status,
            hits,
            iterations,
            visited_nodes: work.visited_nodes,
            candidates: work.candidates,
            tested: work.tested,
        })
    }

    fn top_down_actor(
        &self,
        body: BodyId2d,
    ) -> Result<(&RigidBody, ColliderHandle, CastShape2d), TopDownMoveError2d> {
        let actor = handle_from_body_id(body)
            .and_then(|id| self.bodies.get(id))
            .ok_or(DynamicsBackendError2d::UnknownBody(body))?;
        let invalid = TopDownMoveError2d::UnsupportedBody(body);
        let [handle] = actor.colliders() else {
            return Err(invalid);
        };
        let collider = self.colliders.get(*handle).ok_or(invalid)?;
        if actor.body_type() != RigidBodyType::KinematicPositionBased || collider.is_sensor() {
            return Err(invalid);
        }
        let shape = if let Some(ball) = collider.shape().as_ball() {
            CastShape2d::Circle {
                radius: ball.radius,
            }
        } else if let Some(capsule) = collider.shape().as_capsule() {
            CastShape2d::CapsuleY {
                half_height: capsule.half_height(),
                radius: capsule.radius,
            }
        } else {
            return Err(invalid);
        };
        Ok((actor, *handle, shape))
    }

    /// Возвращает текущий центр, форму и группы без запроса движения и шага мира.
    ///
    /// # Errors
    ///
    /// Неизвестное тело или неподдерживаемая форма кинематического актёра.
    pub fn top_down_state(
        &self,
        body: BodyId2d,
    ) -> Result<([f32; 2], CastShape2d, CollisionGroups2d), TopDownMoveError2d> {
        let (actor, handle, shape) = self.top_down_actor(body)?;
        let layers = self.colliders[handle].collision_groups();
        let groups = CollisionGroups2d::new(layers.memberships.bits(), layers.filter.bits());
        Ok((actor.translation().to_array(), shape, groups))
    }

    /// Проверяет и сразу применяет движение сверху. Берёт форму, центр и группы
    /// самого тела. Не вызывает шаг мира и не меняет скорости других тел.
    ///
    /// # Errors
    ///
    /// [`TopDownMoveError2d`] для неизвестного или неподдерживаемого тела и при
    /// ошибках [`Self::resolve_top_down_motion`]. До успеха мир не меняется.
    ///
    #[doc = include_str!("motion.md")]
    pub fn move_kinematic_top_down(
        &mut self,
        body: BodyId2d,
        translation: [f32; 2],
        options: TopDownMoveOptions2d,
    ) -> Result<TopDownMove2d, TopDownMoveError2d> {
        let (center, shape, groups) = self.top_down_state(body)?;
        let motion =
            self.resolve_top_down_motion(center, shape, translation, groups, Some(body), options)?;
        if Vector::from_array(motion.translation) != Vector::ZERO {
            self.set_translation(body, motion.position)?;
        }
        Ok(motion)
    }
}
