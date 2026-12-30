use super::super::body_id_from_handle;
use super::{
    BodyId3d, Limits, MotionFrame3d, QueryError as Error, RapierDynamicsWorld3d, Vec3,
    handle_from_body_id,
};
use rapier3d::prelude::{
    CCDSolver, PhysicsPipeline, Pose, RigidBodyHandle, RigidBodyType, Rotation, Vector,
};
use std::collections::BTreeMap;

/// Один равномерный отрезок движения позиционной платформы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KinematicLeg3d {
    /// Конечное положение центра в мировых координатах.
    pub translation: Vec3,
    /// Мировая ось, умноженная на угол в радианах. Обороты сохраняются.
    pub turn: Vec3,
}

/// Путь тела за один фиксированный тик. Все отрезки длятся одинаковое время.
#[derive(Clone, Copy, Debug)]
pub struct KinematicTrack3d<'a> {
    /// Позиционное кинематическое тело.
    pub body: BodyId3d,
    /// Непустой набор целей. Он заменяет цель следующей позы этого тела.
    pub legs: &'a [KinematicLeg3d],
}

/// Общая сетка времени мира и всех персонажей.
#[derive(Clone, Copy, Debug)]
pub struct MotionTick3d<'a> {
    /// Число шагов Rapier от 1 до 64. Должно делиться на число отрезков каждого пути.
    pub substeps: u8,
    /// Явные траектории. Для остальных платформ действует кратчайший поворот к цели.
    pub tracks: &'a [KinematicTrack3d<'a>],
    /// Пределы мира и одного запроса на каждом шаге.
    pub limits: Limits,
}

impl Default for MotionTick3d<'_> {
    fn default() -> Self {
        Self {
            substeps: 8,
            tracks: &[],
            limits: Limits::default(),
        }
    }
}

struct Route<'a> {
    handle: RigidBodyHandle,
    start: Pose,
    goal: Pose,
    legs: &'a [KinematicLeg3d],
    stride: u8,
}

fn vector(v: Vec3) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

impl Route<'_> {
    fn target(&mut self, step: u8) -> Pose {
        let index = usize::from(step / self.stride);
        let phase = step % self.stride + 1;
        let t = f32::from(phase) / f32::from(self.stride);
        if self.legs.is_empty() {
            if phase == self.stride {
                return self.goal;
            }
            return Pose::from_parts(
                self.start.translation.lerp(self.goal.translation, t),
                self.start.rotation.slerp(self.goal.rotation, t).normalize(),
            );
        }
        let leg = self.legs[index];
        let rotation = Rotation::from_scaled_axis(vector(leg.turn) * t) * self.start.rotation;
        let target = Pose::from_parts(
            self.start.translation.lerp(vector(leg.translation), t),
            rotation.normalize(),
        );
        if phase == self.stride {
            self.start = target;
        }
        target
    }
}

impl RapierDynamicsWorld3d {
    fn routes<'a>(&self, tick: MotionTick3d<'a>) -> Result<Vec<Route<'a>>, Error> {
        let count = self.colliders.len();
        if count > tick.limits.colliders {
            return Err(Error::ColliderLimit {
                count,
                limit: tick.limits.colliders,
            });
        }
        if !(1..=64).contains(&tick.substeps) || tick.tracks.len() > count {
            return Err(Error::InvalidSubsteps);
        }
        let mut specified = BTreeMap::new();
        for track in tick.tracks {
            let body = track.body;
            let h = handle_from_body_id(body)
                .filter(|id| self.bodies.contains(*id))
                .ok_or(Error::UnknownBody(body))?;
            if self.bodies[h].body_type() != RigidBodyType::KinematicPositionBased
                || specified.insert(h.into_raw_parts(), track.legs).is_some()
            {
                return Err(Error::InvalidTrack(body));
            }
        }
        let mut routes = Vec::new();
        for (h, b) in self.bodies.iter() {
            if b.body_type() != RigidBodyType::KinematicPositionBased {
                continue;
            }
            let goal = *b.next_position();
            let start = *b.position();
            let body = body_id_from_handle(h);
            let mut stride = tick.substeps;
            let legs = if let Some(legs) = specified.get(&h.into_raw_parts()) {
                let n = u8::try_from(legs.len()).map_err(|_| Error::InvalidTrack(body))?;
                if n == 0 || !stride.is_multiple_of(n) {
                    return Err(Error::InvalidTrack(body));
                }
                stride /= n;
                for leg in *legs {
                    if !leg.translation.length_squared().is_finite()
                        || !leg.turn.length_squared().is_finite()
                    {
                        return Err(Error::InvalidTrack(body));
                    }
                    if vector(leg.turn).length() > std::f32::consts::FRAC_PI_2 * f32::from(stride) {
                        return Err(Error::TurnLimit(body));
                    }
                }
                *legs
            } else {
                if start == goal {
                    continue;
                }
                if stride == 1
                    && start.rotation.angle_between(goal.rotation) > std::f32::consts::FRAC_PI_2
                {
                    return Err(Error::TurnLimit(body));
                }
                &[][..]
            };
            routes.push(Route {
                handle: h,
                start,
                goal,
                legs,
                stride,
            });
        }
        Ok(routes)
    }

    // Деревья, острова, контакты и очереди изменений нужны для точного
    // повтора. Временная память вычислительных конвейеров создаётся заново.
    fn trial_world(&self) -> Self {
        Self {
            gravity: self.gravity,
            default_dt: self.default_dt,
            pipeline: PhysicsPipeline::new(),
            integration_parameters: self.integration_parameters,
            islands: self.islands.clone(),
            broad_phase: self.broad_phase.clone(),
            indexed_colliders: self.indexed_colliders,
            narrow_phase: self.narrow_phase.clone(),
            bodies: self.bodies.clone(),
            colliders: self.colliders.clone(),
            impulse_joints: self.impulse_joints.clone(),
            multibody_joints: self.multibody_joints.clone(),
            ccd_solver: CCDSolver::new(),
        }
    }

    /// Выполняет один тик на пробной копии. Обработчик получает номер
    /// шага с нуля и общий кадр движения. После ошибки мир остаётся прежним.
    /// Накапливайте внешние изменения в локальном состоянии до успеха.
    ///
    /// # Errors
    ///
    /// Отклоняет неверные траектории, слишком большой поворот за шаг,
    /// превышение бюджета и ошибки обработчика.
    pub fn step_motion_tick<E: From<Error>>(
        &mut self,
        seconds: f32,
        tick: MotionTick3d<'_>,
        mut visit: impl FnMut(u8, &mut MotionFrame3d<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut routes = self.routes(tick)?;
        let dt = seconds / f32::from(tick.substeps);
        if !dt.is_finite() || dt <= 0. || !dt.recip().is_finite() {
            return Err(Error::InvalidTime.into());
        }
        let mut trial = self.trial_world();
        for i in 0..tick.substeps {
            for route in &mut routes {
                trial.bodies[route.handle].set_next_kinematic_position(route.target(i));
            }
            for (id, b) in trial.bodies.iter() {
                if !b.is_fixed()
                    && b.body_type() != RigidBodyType::KinematicPositionBased
                    && b.angvel().length() * dt > std::f32::consts::FRAC_PI_2
                    && b.colliders()
                        .iter()
                        .any(|c| trial.colliders[*c].shape().as_ball().is_none())
                {
                    return Err(Error::TurnLimit(body_id_from_handle(id)).into());
                }
            }
            let mut frame = trial.step_with_motion(Some(dt), tick.limits)?;
            frame.substep = i;
            visit(i, &mut frame)?;
        }
        *self = trial;
        Ok(())
    }
}
