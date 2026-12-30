use super::cast::{vec3, vector};
use super::{BodyId3d, Hit, RapierDynamicsWorld3d, SceneQueries, Vec3, handle_from_body_id};
use rapier3d::prelude::{RigidBody, RigidBodyHandle};
use std::fmt;

mod batch;

/// Предел различных динамических тел в одной операции.
pub const MAX_CONTACT_BODIES: usize = 4;

/// Мгновенное состояние динамического тела в мировых осях.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynamicMotion {
    /// Масса в кг.
    pub mass: f32,
    /// Скорость центра масс в м/с.
    pub linear_velocity: Vec3,
    /// Угловая скорость в рад/с.
    pub angular_velocity: Vec3,
}

/// Полный импульс одного контакта, включая касательную составляющую.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactImpulse {
    /// Точка на поверхности динамического тела и нормаль от него.
    pub hit: Hit,
    /// Импульс на тело в Н с. Персонаж получает противоположный.
    pub body_impulse: Vec3,
    /// Скорость персонажа в м/с перед контактом.
    pub velocity_before: Vec3,
    /// Скорость персонажа после удара, до коррекции другими препятствиями.
    pub velocity_after: Vec3,
}

impl ContactImpulse {
    /// Модуль нормальной составляющей в Н с.
    #[must_use]
    pub fn normal_impulse(self) -> f32 {
        (-vector(self.body_impulse).dot(vector(self.hit.normal))).max(0.)
    }

    /// Касательная составляющая импульса на тело в мировых осях.
    #[must_use]
    pub fn friction_impulse(self) -> Vec3 {
        self.body_impulse + self.hit.normal * self.normal_impulse()
    }
}

/// Причина отказа до изменения скоростей в мире.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImpulseError {
    /// Тело с таким поколением отсутствует.
    UnknownBody(BodyId3d),
    /// Передавать импульс можно только динамическому телу.
    NotDynamic(BodyId3d),
    /// Масса должна быть конечной, положительной и обратимой.
    InvalidMass,
    /// Коэффициент восстановления вне интервала от нуля до единицы.
    InvalidRestitution,
    /// Коэффициент трения отрицателен или не является конечным числом.
    InvalidFriction,
    /// Превышен предел числа контактов.
    ContactLimit,
    /// Тело указано повторно в одной операции.
    DuplicateBody(BodyId3d),
    /// За отведённое число итераций скорости не стабилизировались.
    UnresolvedContacts,
    /// Датчик, неверная нормаль или нечисловая точка.
    InvalidContact,
    /// Скорость, импульс или результат не представимы.
    InvalidMotion,
}

impl fmt::Display for ImpulseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownBody(id) => write!(f, "unknown impulse body {id:?}"),
            Self::NotDynamic(id) => write!(f, "body {id:?} is not dynamic"),
            Self::InvalidMass => f.write_str("impulse requires positive finite masses"),
            Self::InvalidRestitution => f.write_str("restitution must be in [0, 1]"),
            Self::InvalidFriction => f.write_str("friction must be finite and non-negative"),
            Self::ContactLimit => write!(f, "at most {MAX_CONTACT_BODIES} contact bodies"),
            Self::DuplicateBody(id) => write!(f, "repeated contact body {id:?}"),
            Self::UnresolvedContacts => f.write_str("contact impulses did not converge"),
            Self::InvalidContact => f.write_str("expected a solid contact with a unit normal"),
            Self::InvalidMotion => f.write_str("impulse or velocity cannot be represented"),
        }
    }
}

impl std::error::Error for ImpulseError {}

impl RapierDynamicsWorld3d {
    fn dynamic_body(&self, body: BodyId3d) -> Result<(RigidBodyHandle, &RigidBody), ImpulseError> {
        let handle = handle_from_body_id(body).ok_or(ImpulseError::UnknownBody(body))?;
        let rigid = self
            .bodies
            .get(handle)
            .ok_or(ImpulseError::UnknownBody(body))?;
        if !rigid.is_dynamic() {
            return Err(ImpulseError::NotDynamic(body));
        }
        check_mass(rigid.mass())?;
        if !rigid.linvel().length_squared().is_finite()
            || !rigid.angvel().length_squared().is_finite()
        {
            return Err(ImpulseError::InvalidMotion);
        }
        Ok((handle, rigid))
    }

    /// Читает массу и скорости без шага симуляции.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку для отсутствующего, нединамического тела или неверного состояния.
    pub fn dynamic_motion(&self, body: BodyId3d) -> Result<DynamicMotion, ImpulseError> {
        let (_, rigid) = self.dynamic_body(body)?;
        Ok(DynamicMotion {
            mass: rigid.mass(),
            linear_velocity: vec3(rigid.linvel()),
            angular_velocity: vec3(rigid.angvel()),
        })
    }

    /// Прикладывает импульс в мировой точке. Ненулевой импульс будит тело.
    /// Положение изменится при следующем шаге симуляции.
    ///
    /// # Errors
    ///
    /// Проверяет обе итоговые скорости до изменения состояния тела.
    pub fn apply_impulse_at_point(
        &mut self,
        body: BodyId3d,
        impulse: Vec3,
        point: Vec3,
    ) -> Result<(), ImpulseError> {
        let handle = self.validate_impulse(body, impulse, point)?;
        if impulse != Vec3::ZERO {
            self.bodies[handle].apply_impulse_at_point(vector(impulse), vector(point), true);
        }
        Ok(())
    }

    fn validate_impulse(
        &self,
        body: BodyId3d,
        impulse: Vec3,
        point: Vec3,
    ) -> Result<RigidBodyHandle, ImpulseError> {
        let (handle, rigid) = self.dynamic_body(body)?;
        if !point.length_squared().is_finite() {
            return Err(ImpulseError::InvalidContact);
        }
        let impulse = vector(impulse);
        let point = vector(point);
        let props = rigid.mass_properties();
        let torque = (point - rigid.center_of_mass()).cross(impulse);
        let linear = rigid.linvel() + impulse * props.effective_inv_mass;
        let angular = rigid.angvel() + props.effective_world_inv_inertia * torque;
        if !impulse.length_squared().is_finite()
            || !linear.length_squared().is_finite()
            || !angular.length_squared().is_finite()
        {
            return Err(ImpulseError::InvalidMotion);
        }
        Ok(handle)
    }
}

fn check_mass(mass: f32) -> Result<(), ImpulseError> {
    if mass > 0. && mass.is_finite() && mass.recip().is_finite() {
        Ok(())
    } else {
        Err(ImpulseError::InvalidMass)
    }
}

impl SceneQueries<'_> {
    /// Вычисляет обмен с телом из текущего запроса. Для расходящихся тел
    /// возвращает нулевой импульс. Применение остаётся за вызывающей стороной.
    ///
    /// # Errors
    ///
    /// Отклоняет неверный контакт, массу, скорость или коэффициент восстановления.
    pub fn contact_impulse(
        &self,
        hit: Hit,
        velocity: Vec3,
        mass: f32,
        restitution: f32,
    ) -> Result<ContactImpulse, ImpulseError> {
        check_mass(mass)?;
        if !(0.0..=1.0).contains(&restitution) {
            return Err(ImpulseError::InvalidRestitution);
        }
        let n = vector(hit.normal);
        if hit.sensor || !n.is_normalized() || !hit.position.length_squared().is_finite() {
            return Err(ImpulseError::InvalidContact);
        }
        let (_, rigid) = self.world.dynamic_body(hit.body)?;
        let point = vector(hit.position);
        let relative = rigid.velocity_at_point(point) - vector(velocity);
        if !velocity.length_squared().is_finite() || !relative.length_squared().is_finite() {
            return Err(ImpulseError::InvalidMotion);
        }
        // Вне центра масс часть импульса уходит во вращение тела.
        let axis = (point - rigid.center_of_mass()).cross(n);
        let props = rigid.mass_properties();
        let inverse = mass.recip()
            + n.dot(props.effective_inv_mass * n)
            + axis.dot(props.effective_world_inv_inertia * axis);
        if inverse <= 0. || !inverse.is_finite() {
            return Err(ImpulseError::InvalidMass);
        }
        let magnitude = (1. + restitution) * n.dot(relative).max(0.) / inverse;
        let body_impulse = hit.normal * -magnitude;
        let velocity_after = velocity - body_impulse * mass.recip();
        if !body_impulse.length_squared().is_finite()
            || !velocity_after.length_squared().is_finite()
        {
            return Err(ImpulseError::InvalidMotion);
        }
        Ok(ContactImpulse {
            hit,
            body_impulse,
            velocity_before: velocity,
            velocity_after,
        })
    }
}
