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

/// Поза наклонной платформы в мировых координатах.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KinematicTransform {
    /// Центр тела в метрах.
    pub translation: Vec3,
    /// Единичный кватернион в порядке X, Y, Z, W.
    pub rotation_xyzw: [f32; 4],
}

impl Default for KinematicTransform {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation_xyzw: [0., 0., 0., 1.],
        }
    }
}

/// Траектория точки при равномерном сдвиге центра и повороте по кратчайшей дуге.
#[derive(Clone, Copy, Debug)]
pub struct KinematicPointMotion {
    travel: Vector,
    radial: Vector,
    tangent: Vector,
    angle: f32,
}

impl KinematicPointMotion {
    /// Смещение от начального положения для доли тика от 0 до 1.
    #[must_use]
    pub fn displacement_at(self, fraction: f32) -> Vec3 {
        let (s, c) = (self.angle * fraction).sin_cos();
        let d = self.travel * fraction + self.radial * (c - 1.) + self.tangent * s;
        Vec3::new(d.x, d.y, d.z)
    }

    /// Верхняя граница отклонения от хорды в метрах.
    /// Для N равных отрезков делите результат на N².
    #[must_use]
    pub fn chord_error_bound(self) -> f32 {
        self.radial.length() * self.angle * self.angle * 0.125
    }
}

impl KinematicTransform {
    fn checked(self) -> Result<Pose, KinematicPoseError> {
        let t = self.translation;
        let q = Rotation::from_array(self.rotation_xyzw);
        if !t.length_squared().is_finite() || !q.is_normalized() {
            return Err(KinematicPoseError::InvalidPose);
        }
        Ok(Pose::from_parts(Vector::new(t.x, t.y, t.z), q.normalize()))
    }

    /// Строит траекторию мировой точки, закреплённой на текущей опоре.
    ///
    /// # Errors
    ///
    /// Отклоняет неверные позы или непредставимое смещение.
    pub fn point_motion(
        self,
        next: Self,
        point: Vec3,
    ) -> Result<KinematicPointMotion, KinematicPoseError> {
        let from = self.checked()?;
        let to = next.checked()?;
        let travel = to.translation - from.translation;
        let offset = Vector::new(point.x, point.y, point.z) - from.translation;
        if !offset.length_squared().is_finite() || !travel.length_squared().is_finite() {
            return Err(KinematicPoseError::InvalidPose);
        }
        let delta = to.rotation * from.rotation.inverse();
        let v = Vector::new(delta.x, delta.y, delta.z);
        let length = v.length();
        let (axis, angle) =
            if length == 0. || from.rotation == to.rotation || from.rotation == -to.rotation {
                (Vector::ZERO, 0.)
            } else {
                // На пол-оборота оба пути равны. Знак первого ненулевого
                // компонента выбирает одну и ту же дугу для q и -q.
                let sign = [delta.w, v.x, v.y, v.z]
                    .into_iter()
                    .find(|&x| x != 0.)
                    .unwrap_or(1.)
                    .signum();
                (v / length * sign, 2. * length.atan2(delta.w.abs()))
            };
        let tangent = axis.cross(offset);
        let radial = tangent.cross(axis);
        Ok(KinematicPointMotion {
            travel,
            radial,
            tangent,
            angle,
        })
    }
}

/// Отклонённая цель не меняет ни текущую позу, ни предыдущую цель.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KinematicPoseError {
    /// Некорректный угол, неединичный кватернион или непредставимая позиция.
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
        if !pose.yaw_radians.is_finite() {
            return Err(KinematicPoseError::InvalidPose);
        }
        self.set_next_kinematic_transform(
            body,
            KinematicTransform {
                translation: pose.translation,
                rotation_xyzw: Rotation::from_rotation_y(pose.yaw_radians % std::f32::consts::TAU)
                    .to_array(),
            },
        )
    }

    /// Задаёт центр и полное вращение позиционной платформы на следующий шаг.
    ///
    /// # Errors
    ///
    /// Ошибка позы, поколения или типа тела сохраняет прежнюю цель целиком.
    pub fn set_next_kinematic_transform(
        &mut self,
        body: BodyId3d,
        pose: KinematicTransform,
    ) -> Result<(), KinematicPoseError> {
        let target = pose.checked()?;
        let rigid = handle_from_body_id(body)
            .and_then(|handle| self.bodies.get_mut(handle))
            .ok_or(KinematicPoseError::UnknownBody(body))?;
        if rigid.body_type() != RigidBodyType::KinematicPositionBased {
            return Err(KinematicPoseError::NotPositionBased(body));
        }
        rigid.set_next_kinematic_position(target);
        Ok(())
    }
}
