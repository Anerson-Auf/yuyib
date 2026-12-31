//! Пакет точных запросов к текущим коллайдерам Rapier 3D.
//! Использует существующие формы и деревья треугольников без копирования мешей.
//!
#![doc = include_str!("queries3d/guide.md")]

use rapier3d::{
    parry::{
        bounding_volume::Aabb,
        partitioning::{Bvh, BvhBuildStrategy},
    },
    prelude::{QueryFilter, QueryPipeline},
};
use std::fmt;

use super::{
    BodyId3d, CollisionGroups3d, RapierDynamicsWorld3d, handle_from_body_id, to_interaction_groups,
};
use crate::Vec3;

mod cast;
mod impulse;
mod platform;
mod tick;
pub use cast::motion::{MotionFrame3d, MotionHit3d, MotionQuery3d, MotionSweep3d};
pub use impulse::{ContactImpulse, DynamicMotion, ImpulseError, MAX_CONTACT_BODIES};
pub use platform::{KinematicPointMotion, KinematicPose, KinematicPoseError, KinematicTransform};
pub use tick::{KinematicLeg3d, KinematicTrack3d, MotionTick3d};
#[cfg(test)]
mod tests;

/// Классы тел, которые участвуют в запросе.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bodies {
    /// Все классы.
    #[default]
    All,
    /// Только неподвижная геометрия.
    Fixed,
    /// Уровень и движущиеся кинематические опоры.
    FixedAndKinematic,
    /// Уровень и одна опора в её конечной позе.
    FixedAndSupport(BodyId3d),
    /// Уровень и динамические тела без кинематических платформ.
    FixedAndDynamic,
    /// Только кинематические тела.
    Kinematic,
    /// Только динамические тела.
    Dynamic,
}

impl Bodies {
    fn allows_moving(self, body: BodyId3d) -> bool {
        !matches!(self, Self::FixedAndSupport(only) if only!=body)
    }
}

/// Обработка контакта в начальной точке.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InitialContact {
    /// Вернуть контакт с нулевой дистанцией, включая касание.
    #[default]
    Report,
    /// Пропустить начальный контакт, если движение направлено наружу или по касательной.
    IgnoreSeparating,
    /// Пропустить начальную грань или выпуклое тело в любом направлении.
    Ignore,
}

/// Условия выбора. По умолчанию учитываются твёрдые тела всех классов.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Классы тел.
    pub bodies: Bodies,
    /// Взаимная проверка слоя запроса и слоя коллайдера.
    pub groups: CollisionGroups3d,
    /// Тело самого персонажа или другое исключение.
    pub exclude: Option<BodyId3d>,
    /// Учитывать также датчики.
    pub include_sensors: bool,
    /// Правило для начальной точки.
    pub initial: InitialContact,
}

/// Ограничения на размер мира и работу одного запроса. Ноль запрещает соответствующую работу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Число коллайдеров мира до фильтрации, включая датчики.
    pub colliders: usize,
    /// Сумма посещённых узлов деревьев мира и мешей.
    pub nodes: usize,
    /// Число точных проверок отдельных треугольников и выпуклых форм.
    pub tests: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            colliders: 65_536,
            nodes: 131_072,
            tests: 16_384,
        }
    }
}

/// Счётчики одного запроса, включая промахи.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Посещённые узлы обоих уровней.
    pub nodes: usize,
    /// Коллайдеры, прошедшие отсев по границам и фильтру.
    pub colliders: usize,
    /// Точные проверки геометрии.
    pub tests: usize,
    /// Сколько из них пришлось на треугольники.
    pub triangles: usize,
}

/// Ближайшее столкновение. Координаты и нормаль заданы в мировом пространстве.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Тело в текущем мире.
    pub body: BodyId3d,
    /// Номер грани в коллайдере после очистки меша. Для выпуклой формы отсутствует.
    pub triangle: Option<u32>,
    /// Путь центра формы или начала луча в метрах.
    pub distance: f32,
    /// Точка на поверхности неподвижной в момент запроса цели.
    pub position: Vec3,
    /// Единичная нормаль от поверхности к движущейся форме.
    pub normal: Vec3,
    /// Глубина исходного пересечения. При касании и последующем ударе равна нулю.
    pub penetration: f32,
    /// Цель является датчиком.
    pub sensor: bool,
}

/// Промах представлен отсутствием контакта. При исчерпании бюджета результата нет.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct QueryResult {
    /// Ближайшая поверхность.
    pub hit: Option<Hit>,
    /// Работа, выполненная при поиске.
    pub stats: Stats,
}

/// Отказ подготовки или запроса. Частичный результат никогда не выдаётся за ближайший.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryError {
    /// Шаг мира или интервал внутри него выходит за допустимые границы.
    InvalidTime,
    /// Недопустимое число внутренних шагов или путей.
    InvalidSubsteps,
    /// Повтор тела, неверный тип или некорректные цели.
    InvalidTrack(BodyId3d),
    /// За один внутренний шаг тело поворачивается больше чем на 90 градусов.
    TurnLimit(BodyId3d),
    /// Отрицательная или нечисловая длина.
    InvalidDistance,
    /// Радиус должен быть положительным и конечным.
    InvalidRadius,
    /// Полудлина цилиндра должна быть положительной и конечной.
    InvalidHalfHeight,
    /// Траектория или геометрия не представима в конечных координатах.
    InvalidBounds,
    /// Запрошенного или исключаемого тела нет в этом мире.
    UnknownBody(BodyId3d),
    /// В мире больше коллайдеров, чем разрешено.
    ColliderLimit {
        /// Количество коллайдеров мира.
        count: usize,
        /// Разрешённое количество.
        limit: usize,
    },
    /// Исчерпан лимит узлов.
    NodeLimit(usize),
    /// Исчерпан лимит точных проверок.
    TestLimit(usize),
    /// Исключаемых тел больше, чем допускает один пакет контактов.
    ExclusionLimit(usize),
    /// Для пары форм нет алгоритма узкой фазы.
    UnsupportedShape,
    /// Узкая фаза не смогла вернуть конечную геометрию контакта.
    InvalidContact,
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTime => f.write_str("invalid physics time step or sweep interval"),
            Self::InvalidSubsteps => {
                f.write_str("expected 1..=64 substeps and at most one track per collider")
            }
            Self::InvalidTrack(body) => write!(f, "invalid kinematic track for {body:?}"),
            Self::TurnLimit(body) => write!(
                f,
                "rotation exceeds a quarter turn per substep for {body:?}"
            ),
            Self::InvalidDistance => f.write_str("query distance must be finite and non-negative"),
            Self::InvalidRadius => f.write_str("query radius must be finite and positive"),
            Self::InvalidHalfHeight => {
                f.write_str("capsule half-height must be finite and positive")
            }
            Self::InvalidBounds => f.write_str("query bounds cannot be represented"),
            Self::UnknownBody(id) => {
                write!(f, "unknown query body {}/{}", id.index(), id.generation())
            }
            Self::ColliderLimit { count, limit } => {
                write!(f, "{count} colliders exceed query limit {limit}")
            }
            Self::NodeLimit(limit) => write!(f, "query exceeded {limit} BVH nodes"),
            Self::TestLimit(limit) => write!(f, "query exceeded {limit} narrow-phase tests"),
            Self::ExclusionLimit(limit) => write!(f, "query excludes more than {limit} bodies"),
            Self::UnsupportedShape => f.write_str("unsupported shape pair"),
            Self::InvalidContact => f.write_str("invalid contact geometry"),
        }
    }
}

impl std::error::Error for QueryError {}

/// Неизменяемый вид мира. Одним пакетом можно обслужить много лучей и перемещений.
pub struct SceneQueries<'a> {
    world: &'a RapierDynamicsWorld3d,
    pending: Option<Bvh>,
    limits: Limits,
}

fn check_bounds(bounds: Aabb) -> Result<(), QueryError> {
    if bounds.mins.length_squared().is_finite()
        && bounds.maxs.length_squared().is_finite()
        && bounds.extents().length_squared().is_finite()
    {
        Ok(())
    } else {
        Err(QueryError::InvalidBounds)
    }
}

impl RapierDynamicsWorld3d {
    /// Подготавливает запросы без шага симуляции. До первого шага, после вставки
    /// или телепортации строит временный индекс границ на весь пакет.
    ///
    /// # Errors
    ///
    /// Отклоняет превышение [`Limits::colliders`] до выделения памяти и
    /// непредставимые границы коллайдеров или дерева.
    pub fn queries(&self, limits: Limits) -> Result<SceneQueries<'_>, QueryError> {
        let count = self.colliders.len();
        if count > limits.colliders {
            return Err(QueryError::ColliderLimit {
                count,
                limit: limits.colliders,
            });
        }
        let pending = if self.indexed_colliders == Some(count) {
            None
        } else {
            // Обновление дерева симуляции здесь поглотило бы события новых пар.
            let mut leaves = Vec::with_capacity(count);
            for (handle, collider) in self.colliders.iter() {
                let bounds = collider.compute_aabb();
                check_bounds(bounds)?;
                leaves.push((handle.into_raw_parts().0 as usize, bounds));
            }
            Some(Bvh::from_iter(BvhBuildStrategy::Binned, leaves))
        };
        let queries = SceneQueries {
            world: self,
            pending,
            limits,
        };
        let index = queries.pipeline(Filter::default())?.bvh;
        if !index.is_empty() {
            check_bounds(index.root_aabb())?;
        }
        Ok(queries)
    }
}

impl SceneQueries<'_> {
    /// Положение кинематической опоры в момент запроса. Для других типов тел
    /// и опор, которые больше не проходят фильтр, возвращает `None`.
    ///
    /// # Errors
    ///
    /// Возвращает [`QueryError::UnknownBody`] для отсутствующего тела или исключения.
    pub fn kinematic_translation(
        &self,
        body: BodyId3d,
        filter: Filter,
    ) -> Result<Option<Vec3>, QueryError> {
        Ok(self
            .kinematic_pose(body, filter)?
            .map(|pose| pose.translation))
    }

    /// Текущие центр и составляющая вращения вокруг Y для кинематической опоры.
    /// Для наклонной поверхности используйте [`Self::kinematic_transform`].
    /// Отложенная цель видна только после шага мира. Исключённые фильтром
    /// и некинематические тела возвращают `None`.
    ///
    /// # Errors
    ///
    /// Возвращает [`QueryError::UnknownBody`] для отсутствующего тела или исключения.
    pub fn kinematic_pose(
        &self,
        body: BodyId3d,
        filter: Filter,
    ) -> Result<Option<KinematicPose>, QueryError> {
        Ok(self.kinematic_transform(body, filter)?.map(|pose| {
            let [_, y, _, w] = pose.rotation_xyzw;
            KinematicPose {
                translation: pose.translation,
                yaw_radians: 2. * y.atan2(w),
            }
        }))
    }

    /// Текущая поза опоры с полным вращением. Цель следующего тика не учитывается.
    /// Для некинематического тела или исключённой опоры возвращает `None`.
    ///
    /// # Errors
    ///
    /// Возвращает [`QueryError::UnknownBody`] для отсутствующего тела или исключения.
    pub fn kinematic_transform(
        &self,
        body: BodyId3d,
        filter: Filter,
    ) -> Result<Option<KinematicTransform>, QueryError> {
        let pipe = self.pipeline(filter)?;
        let rigid = handle_from_body_id(body)
            .and_then(|handle| pipe.bodies.get(handle))
            .ok_or(QueryError::UnknownBody(body))?;
        if !rigid.is_kinematic()
            || !filter.bodies.allows_moving(body)
            || !rigid.colliders().iter().any(|&handle| {
                let collider = &pipe.colliders[handle];
                collider.is_enabled() && pipe.filter.test(pipe.bodies, handle, collider)
            })
        {
            return Ok(None);
        }
        let t = rigid.translation();
        Ok(Some(KinematicTransform {
            translation: Vec3::new(t.x, t.y, t.z),
            rotation_xyzw: rigid.rotation().to_array(),
        }))
    }

    /// Истинно, когда пакет использует готовое дерево последнего шага Rapier.
    #[must_use]
    pub fn uses_simulation_index(&self) -> bool {
        self.pending.is_none()
    }

    fn body_handle(
        &self,
        body: BodyId3d,
    ) -> Result<rapier3d::prelude::RigidBodyHandle, QueryError> {
        handle_from_body_id(body)
            .filter(|handle| self.world.bodies.contains(*handle))
            .ok_or(QueryError::UnknownBody(body))
    }

    fn pipeline(&self, filter: Filter) -> Result<QueryPipeline<'_>, QueryError> {
        let world = self.world;
        let mut query = match filter.bodies {
            Bodies::All => QueryFilter::default(),
            Bodies::Fixed => QueryFilter::only_fixed(),
            Bodies::FixedAndKinematic => QueryFilter::exclude_dynamic(),
            Bodies::FixedAndSupport(id) => {
                self.body_handle(id)?;
                QueryFilter::default()
            }
            Bodies::FixedAndDynamic => QueryFilter::exclude_kinematic(),
            Bodies::Kinematic => QueryFilter::only_kinematic(),
            Bodies::Dynamic => QueryFilter::only_dynamic(),
        }
        .groups(to_interaction_groups(filter.groups));
        if !filter.include_sensors {
            query = query.exclude_sensors();
        }
        if let Some(body) = filter.exclude {
            query = query.exclude_rigid_body(self.body_handle(body)?);
        }
        let mut pipeline = world.broad_phase.as_query_pipeline(
            world.narrow_phase.query_dispatcher(),
            &world.bodies,
            &world.colliders,
            query,
        );
        if let Some(pending) = &self.pending {
            pipeline.bvh = pending;
        }
        Ok(pipeline)
    }
}
