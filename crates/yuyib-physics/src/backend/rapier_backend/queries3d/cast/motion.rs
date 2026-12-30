use super::super::{
    BodyId3d, ContactImpulse, ImpulseError, KinematicTransform, MAX_CONTACT_BODIES,
    RapierDynamicsWorld3d, Stats, Vec3, check_bounds,
};
use super::{
    Aabb, Ball, Bvh, Capsule, Filter, Hit, InitialContact, Limits, Path, Pose, QueryError as Error,
    QueryResult, Ray, Shape, ShapeCastStatus, Target, Vector, Work, body_id_from_handle, query,
    vec3, vector,
};
use crate::DynamicsBackend3d;
use rapier3d::{
    parry::{partitioning::BvhBuildStrategy, query::NonlinearRigidMotion},
    prelude::ColliderHandle,
};

/// Отрезок пути центра вертикальной капсулы в пределах одного шага мира.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionSweep3d {
    /// Центр оси в начале отрезка.
    pub center: Vec3,
    /// Смещение за отрезок, включая нулевое.
    pub delta: Vec3,
    /// Полудлина оси. Ноль выбирает шар.
    pub half_height: f32,
    /// Радиус в метрах.
    pub radius: f32,
    /// Начальная доля шага от нуля до единицы.
    pub start: f32,
    /// Конечная доля шага, не меньше начальной.
    pub end: f32,
}

/// Контакт с поверхностью, перемещавшейся в течение тика.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionHit3d {
    /// Положение и нормаль поверхности в момент встречи.
    pub hit: Hit,
    /// Время встречи в долях всего шага мира.
    pub fraction: f32,
    /// Положение той же точки в конце шага для приложения импульса.
    pub end_position: Vec3,
    /// Нормаль той же поверхности в конце шага.
    pub end_normal: Vec3,
    /// Только динамическое тело принимает импульс.
    pub dynamic: bool,
}

/// Первый контакт и фактический расход бюджета запроса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionQuery3d {
    /// Пусто при свободном проходе.
    pub impact: Option<MotionHit3d>,
    /// Работа в дереве движения.
    pub stats: Stats,
}

struct Moving {
    id: ColliderHandle,
    path: NonlinearRigidMotion,
}

/// Один выполненный шаг. Пока кадр существует, повторный шаг мира
/// и телепортация исключены заимствованием. Геометрия остаётся в мире.
pub struct MotionFrame3d<'a> {
    world: &'a mut RapierDynamicsWorld3d,
    moving: Vec<Moving>,
    bvh: Bvh,
    dt: f32,
    pub(in super::super) substep: u8,
    limits: Limits,
}

impl RapierDynamicsWorld3d {
    /// Выполняет один шаг с общим для персонажей индексом движения.
    /// Учитывает динамические и кинематические тела. Фиксированный уровень
    /// доступен через обычный пакет запросов.
    ///
    /// # Errors
    ///
    /// Проверяет шаг, число объектов и исходные позы до симуляции.
    /// При непредставимых конечных координатах шаг уже выполнен.
    pub fn step_with_motion(
        &mut self,
        dt: Option<f32>,
        limits: Limits,
    ) -> Result<MotionFrame3d<'_>, Error> {
        let dt = dt.unwrap_or(self.default_dt);
        if !dt.is_finite() || dt <= 0. || !dt.recip().is_finite() {
            return Err(Error::InvalidTime);
        }
        let count = self.colliders.len();
        if count > limits.colliders {
            return Err(Error::ColliderLimit {
                count,
                limit: limits.colliders,
            });
        }
        let mut moving = Vec::new();
        for (id, c) in self.colliders.iter() {
            let b = &self.bodies[c.parent().ok_or(Error::InvalidBounds)?];
            if b.is_fixed() || !c.is_enabled() {
                continue;
            }
            check_bounds(c.compute_aabb())?;
            moving.push(Moving {
                id,
                path: NonlinearRigidMotion::constant_position(*c.position()),
            });
        }
        moving.sort_unstable_by_key(|m| m.id.into_raw_parts());
        self.step(Some(dt)).map_err(|_| Error::InvalidTime)?;
        let mut leaves = Vec::with_capacity(moving.len());
        for (i, m) in moving.iter_mut().enumerate() {
            let c = &self.colliders[m.id];
            let after = c.position();
            let start = m.path.start;
            let turn = after.rotation * start.rotation.inverse();
            let shortest = if turn.w < 0. { -turn } else { turn };
            m.path.linvel = after.translation - start.translation;
            m.path.angvel = if c.shape().as_ball().is_some() || after.rotation == start.rotation {
                Vector::ZERO
            } else {
                shortest.to_scaled_axis()
            };
            if !m.path.linvel.length_squared().is_finite() || !m.path.angvel.is_finite() {
                return Err(Error::InvalidBounds);
            }
            // Объединение двух AABB не покрывает угол вращающейся доски.
            let (lo, hi) = if m.path.angvel == Vector::ZERO {
                let a = c.shape().compute_aabb(&start);
                let b = c.compute_aabb();
                (a.mins.min(b.mins), a.maxs.max(b.maxs))
            } else {
                let a = c.shape().compute_local_aabb();
                let bound = Vector::splat(a.mins.abs().max(a.maxs.abs()).length());
                (
                    start.translation.min(after.translation) - bound,
                    start.translation.max(after.translation) + bound,
                )
            };
            let bounds = Aabb::new(lo, hi);
            check_bounds(bounds)?;
            leaves.push((i, bounds));
        }
        let bvh = Bvh::from_iter(BvhBuildStrategy::Binned, leaves);
        if !bvh.is_empty() {
            check_bounds(bvh.root_aabb())?;
        }
        Ok(MotionFrame3d {
            world: self,
            moving,
            bvh,
            dt,
            substep: 0,
            limits,
        })
    }
}

fn transform(p: Pose) -> KinematicTransform {
    KinematicTransform {
        translation: vec3(p.translation),
        rotation_xyzw: p.rotation.to_array(),
    }
}

impl MotionFrame3d<'_> {
    /// Мир после шага. Доступны текущие скорости и статические запросы.
    #[must_use]
    pub fn world(&self) -> &RapierDynamicsWorld3d {
        self.world
    }

    /// Пройденное время в секундах.
    #[must_use]
    pub fn seconds(&self) -> f32 {
        self.dt
    }

    /// Номер шага с нуля внутри общего тика.
    #[must_use]
    pub fn substep(&self) -> u8 {
        self.substep
    }

    /// Число подвижных коллайдеров в дереве движения.
    #[must_use]
    pub fn moving_colliders(&self) -> usize {
        self.moving.len()
    }

    /// Пакет запросов к конечным позам с учётом обоих бюджетов.
    ///
    /// # Errors
    ///
    /// Отклоняет превышение числа коллайдеров или ошибки границ мира.
    pub fn queries(&self, mut limits: Limits) -> Result<super::SceneQueries<'_>, Error> {
        limits.nodes = limits.nodes.min(self.limits.nodes);
        limits.tests = limits.tests.min(self.limits.tests);
        limits.colliders = limits.colliders.min(self.limits.colliders);
        self.world.queries(limits)
    }

    /// Применяет проверенный пакет к текущим положениям.
    ///
    /// # Errors
    ///
    /// Те же отказы, что у [`RapierDynamicsWorld3d::apply_contact_impulses`].
    pub fn apply_contact_impulses(
        &mut self,
        contacts: &[ContactImpulse],
    ) -> Result<(), ImpulseError> {
        self.world.apply_contact_impulses(contacts)
    }

    /// Начальная и конечная позы допустимой подвижной опоры.
    ///
    /// # Errors
    ///
    /// Неизвестный идентификатор или неверный фильтр.
    pub fn poses(
        &self,
        body: BodyId3d,
        filter: Filter,
    ) -> Result<Option<(KinematicTransform, KinematicTransform)>, Error> {
        let q = self.world.queries(self.limits)?;
        let pipe = q.pipeline(filter)?;
        let rigid = &pipe.bodies[q.body_handle(body)?];
        if !filter.bodies.allows_moving(body) {
            return Ok(None);
        }
        for &id in rigid.colliders() {
            let c = &pipe.colliders[id];
            if !c.is_enabled() || !pipe.filter.test(pipe.bodies, id, c) {
                continue;
            }
            if let Ok(i) = self
                .moving
                .binary_search_by_key(&id.into_raw_parts(), |m| m.id.into_raw_parts())
            {
                return Ok(Some((
                    transform(self.moving[i].path.start),
                    transform(*c.position()),
                )));
            }
        }
        Ok(None)
    }

    /// Проверяет движение относительно всех подвижных тел, включая случай,
    /// когда сама капсула стоит. Учитывает собственное исключение фильтра
    /// и ещё до четырёх контактов плюс одну опору.
    ///
    /// # Errors
    ///
    /// Отклоняет неверную форму, время, устаревшие идентификаторы, превышение
    /// лимитов и неопределённый результат непрерывного поиска.
    pub fn sweep_upright(
        &self,
        sweep: MotionSweep3d,
        filter: Filter,
        excluded: &[BodyId3d],
        limits: Limits,
    ) -> Result<MotionQuery3d, Error> {
        super::validate_radius(sweep.radius)?;
        if !sweep.half_height.is_finite() || sweep.half_height < 0. {
            return Err(Error::InvalidHalfHeight);
        }
        if !(0.0..=1.0).contains(&sweep.start) || !(sweep.start..=1.).contains(&sweep.end) {
            return Err(Error::InvalidTime);
        }
        if excluded.len() > MAX_CONTACT_BODIES + 1 {
            return Err(Error::ExclusionLimit(MAX_CONTACT_BODIES + 1));
        }
        let q = self.queries(limits)?;
        let limits = q.limits;
        for &body in excluded {
            q.body_handle(body)?;
        }
        let pipe = q.pipeline(filter)?;
        let delta = vector(sweep.delta);
        let len = delta.length();
        let extent = Vector::splat(sweep.radius) + Vector::Y * sweep.half_height;
        let center = vector(sweep.center);
        if !len.is_finite()
            || !(center.abs() + extent).length_squared().is_finite()
            || !((center + delta).abs() + extent)
                .length_squared()
                .is_finite()
        {
            return Err(Error::InvalidBounds);
        }
        let ray = Ray::new(center, delta.try_normalize().unwrap_or(Vector::Y));
        let ball = Ball::new(sweep.radius);
        let capsule = Capsule::new_y(sweep.half_height, sweep.radius);
        let shape: &dyn Shape = if sweep.half_height == 0. {
            &ball
        } else {
            &capsule
        };
        let mut work = Work {
            limits,
            result: QueryResult::default(),
        };
        let mut best: Option<MotionHit3d> = None;
        if !self.bvh.is_empty() {
            work.walk(&self.bvh, ray, extent, len, |w, i, _| {
                let m = &self.moving[i as usize];
                let c = &pipe.colliders[m.id];
                let parent = c.parent().ok_or(Error::InvalidBounds)?;
                let id = body_id_from_handle(parent);
                if excluded.contains(&id)
                    || !filter.bodies.allows_moving(id)
                    || !pipe.filter.test(pipe.bodies, m.id, c)
                {
                    return Ok(());
                }
                let stats = &mut w.result.stats;
                stats.colliders += 1;
                if stats.tests >= limits.tests {
                    return Err(Error::TestLimit(limits.tests));
                }
                stats.tests += 1;
                let target = Target {
                    body: id,
                    shape: c.shape(),
                    pose: c.position(),
                    triangle: None,
                    sensor: c.is_sensor(),
                };
                if let Some(impact) = m.intersect(
                    sweep,
                    shape,
                    target,
                    filter.initial,
                    pipe.bodies[parent].is_dynamic(),
                )? && best.is_none_or(|old| key(impact) < key(old))
                {
                    best = Some(impact);
                }
                Ok(())
            })?;
        }
        Ok(MotionQuery3d {
            impact: best,
            stats: work.result.stats,
        })
    }
}

fn key(h: MotionHit3d) -> (u32, u32, u32) {
    (
        h.fraction.abs().to_bits(),
        h.hit.body.index(),
        h.hit.body.generation(),
    )
}

impl Moving {
    fn rotating_hit(
        &self,
        sweep: MotionSweep3d,
        shape: &dyn Shape,
        target: Target<'_>,
        initial: InitialContact,
        start: Pose,
    ) -> Result<Option<(Hit, f32, Pose)>, Error> {
        let span = sweep.end - sweep.start;
        let center = vector(sweep.center);
        let delta = vector(sweep.delta);
        let goal = NonlinearRigidMotion::new(
            start,
            Vector::ZERO,
            self.path.linvel * span,
            self.path.angvel * span,
        );
        let player = NonlinearRigidMotion::new(
            Pose::from_translation(center),
            Vector::ZERO,
            delta,
            Vector::ZERO,
        );
        let Some(c) = query::cast_shapes_nonlinear(
            &goal,
            target.shape,
            &player,
            shape,
            0.,
            1.,
            initial == InitialContact::Report,
        )
        .map_err(|_| Error::UnsupportedShape)?
        else {
            return Ok(None);
        };
        if matches!(
            c.status,
            ShapeCastStatus::Failed | ShapeCastStatus::OutOfIterations
        ) || !(0.0..=1.0).contains(&c.time_of_impact)
        {
            return Err(Error::InvalidContact);
        }
        let t = c.time_of_impact;
        if t == 0. && initial == InitialContact::Ignore {
            return Ok(None);
        }
        let pose = goal.position_at_time(t);
        let mut hit = Hit {
            body: target.body,
            triangle: None,
            sensor: target.sensor,
            distance: 0.,
            position: vec3(pose.transform_point(c.witness1)),
            normal: vec3(
                (pose.rotation * c.normal1)
                    .try_normalize()
                    .ok_or(Error::InvalidContact)?,
            ),
            penetration: 0.,
        };
        if t == 0.
            && let Some(overlap) = super::initial_contact(
                Target {
                    pose: &pose,
                    ..target
                },
                &player.start,
                shape,
            )?
        {
            hit.penetration = (-overlap.dist).max(0.);
            hit.position = vec3(overlap.point1);
            hit.normal = vec3(overlap.normal1);
        }
        Ok(Some((hit, t, pose)))
    }

    fn intersect(
        &self,
        sweep: MotionSweep3d,
        shape: &dyn Shape,
        target: Target<'_>,
        initial: InitialContact,
        dynamic: bool,
    ) -> Result<Option<MotionHit3d>, Error> {
        let span = sweep.end - sweep.start;
        let start = self.path.position_at_time(sweep.start);
        let center = vector(sweep.center);
        let delta = vector(sweep.delta);
        let relative = delta - self.path.linvel * span;
        let distance = relative.length();
        if !distance.is_finite() {
            return Err(Error::InvalidBounds);
        }
        let path = Path {
            ray: Ray::new(center, relative.try_normalize().unwrap_or(Vector::Y)),
            distance,
            moving: Some(shape),
            initial,
        };
        let (mut hit, t, pose) = if self.path.angvel == Vector::ZERO || span == 0. {
            if distance == 0. && initial != InitialContact::Report {
                return Ok(None);
            }
            let Some(mut hit) = path.intersect(
                Target {
                    pose: &start,
                    ..target
                },
                true,
            )?
            else {
                return Ok(None);
            };
            let t = if distance > 0. {
                (hit.distance / distance).clamp(0., 1.)
            } else {
                0.
            };
            let shift = self.path.linvel * (t * span);
            hit.position = hit.position + vec3(shift);
            (
                hit,
                t,
                Pose::from_parts(start.translation + shift, start.rotation),
            )
        } else {
            let Some(contact) = self.rotating_hit(sweep, shape, target, initial, start)? else {
                return Ok(None);
            };
            contact
        };
        let fraction = sweep.start + t * span;
        hit.distance = t * delta.length();
        // Форма шара не меняется от собственного вращения. Его спин
        // учитывается в скорости контакта, а не в направлении выталкивания.
        let (end_position, end_normal) = if self.path.angvel == Vector::ZERO {
            (
                hit.position + vec3(target.pose.translation - pose.translation),
                hit.normal,
            )
        } else {
            let turn = target.pose.rotation * pose.rotation.inverse();
            let point = target
                .pose
                .transform_point(pose.inverse_transform_point(vector(hit.position)));
            (
                vec3(point),
                vec3(
                    (turn * vector(hit.normal))
                        .try_normalize()
                        .ok_or(Error::InvalidContact)?,
                ),
            )
        };
        if !end_position.length_squared().is_finite()
            || !end_normal.length_squared().is_finite()
            || !hit.position.length_squared().is_finite()
            || !hit.penetration.is_finite()
        {
            return Err(Error::InvalidContact);
        }
        Ok(Some(MotionHit3d {
            hit,
            fraction,
            end_position,
            end_normal,
            dynamic,
        }))
    }
}
