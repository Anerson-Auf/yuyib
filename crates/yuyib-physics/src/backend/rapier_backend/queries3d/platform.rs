use super::{BodyId3d, RapierDynamicsWorld3d, Vec3, handle_from_body_id};
use rapier3d::prelude::{Pose, RigidBodyType, Rotation, Vector};
use std::fmt;

/// Мировая поза горизонтальной кинематической платформы.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KinematicPose {
    /// Центр тела в метрах.
    pub translation: Vec3,
    /// Угол вокруг вертикали Y в радианах. Положительный поворот ведёт +X к -Z.
    pub yaw_radians: f32,
}

/// Отклонённая цель не меняет ни текущую позу, ни предыдущую цель.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KinematicPoseError {
    /// Неконечный угол или непредставимый квадрат длины позиции.
    InvalidPose,
    /// Тело отсутствует или изменилось поколение идентификатора.
    UnknownBody(BodyId3d),
    /// Телом нельзя управлять через целевую позу.
    NotPositionBased(BodyId3d),
}

impl fmt::Display for KinematicPoseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPose => f.write_str("invalid kinematic target pose"),
            Self::UnknownBody(id) => write!(f, "unknown kinematic body {id:?}"),
            Self::NotPositionBased(id) => write!(f, "body {id:?} needs position-based kinematics"),
        }
    }
}

impl std::error::Error for KinematicPoseError {}

impl RapierDynamicsWorld3d {
    /// Задаёт абсолютные центр и поворот для следующего шага мира.
    /// До шага запросы видят прежнюю позу. Повторный вызов заменяет обе цели.
    ///
    /// # Errors
    ///
    /// Отклоняет неверную позу, отсутствующее тело и тела без управления позицией.
    pub fn set_next_kinematic_pose(
        &mut self,
        body: BodyId3d,
        pose: KinematicPose,
    ) -> Result<(), KinematicPoseError> {
        let t = pose.translation;
        if !t.length_squared().is_finite() || !pose.yaw_radians.is_finite() {
            return Err(KinematicPoseError::InvalidPose);
        }
        let rigid = handle_from_body_id(body)
            .and_then(|handle| self.bodies.get_mut(handle))
            .ok_or(KinematicPoseError::UnknownBody(body))?;
        if rigid.body_type() != RigidBodyType::KinematicPositionBased {
            return Err(KinematicPoseError::NotPositionBased(body));
        }
        rigid.set_next_kinematic_position(Pose::from_parts(
            Vector::new(t.x, t.y, t.z),
            Rotation::from_rotation_y(pose.yaw_radians % std::f32::consts::TAU),
        ));
        Ok(())
    }
}
