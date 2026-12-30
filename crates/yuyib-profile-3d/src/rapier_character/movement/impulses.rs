use super::{
    Bodies, CharacterInput3d, Fault, Filter, Hit, InitialContact, Limits, Probe, RapierCharacter3d,
    RapierCharacterStep3d, RapierDynamicsWorld3d, Resolution, Vec3,
};
use yuyib_physics::queries3d::{ContactImpulse, MAX_CONTACT_BODIES};

pub(super) mod contacts;

/// Параметры нескольких контактов за фиксированный тик.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RapierContactConfig3d {
    /// Масса, восстановление, суммарный предел импульса и пределы запросов.
    pub impulse: RapierImpulseConfig3d,
    /// Неотрицательный коэффициент трения Кулона. Ноль отключает трение.
    pub friction: f32,
    /// Число различных тел от 1 до [`MAX_CONTACT_BODIES`].
    pub max_contacts: usize,
}

impl Default for RapierContactConfig3d {
    fn default() -> Self {
        Self {
            impulse: RapierImpulseConfig3d::default(),
            friction: 0.5,
            max_contacts: MAX_CONTACT_BODIES,
        }
    }
}

impl RapierContactConfig3d {
    pub(super) fn validate(self) -> Result<(), Fault> {
        self.impulse.validate()?;
        if !self.friction.is_finite() || self.friction < 0. {
            return Err(Fault::InvalidConfig("friction"));
        }
        if !(1..=MAX_CONTACT_BODIES).contains(&self.max_contacts) {
            return Err(Fault::InvalidConfig("max_contacts"));
        }
        Ok(())
    }
}

/// Один успешный тик с общей проверкой всех импульсов.
#[derive(Clone, Debug, PartialEq)]
pub struct RapierContactStep3d {
    /// Состояние движения и суммарные счётчики запросов.
    pub motion: RapierCharacterStep3d,
    /// Контакты по ходу движения, одновременные упорядочены по идентификатору.
    pub exchanges: Vec<ContactImpulse>,
}

impl RapierContactStep3d {
    /// Сумма длин переданных импульсов в Н с без взаимного вычитания.
    #[must_use]
    pub fn total_impulse(&self) -> f32 {
        contacts::spent(&self.exchanges)
    }
}

/// Явное включение обмена импульсами с одним динамическим телом за тик.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RapierImpulseConfig3d {
    /// Масса персонажа в кг, строго больше нуля.
    pub mass: f32,
    /// Доля скорости расхождения от скорости сближения, от 0 до 1.
    pub restitution: f32,
    /// Максимальный импульс в Н с. Более сильный удар отклоняет весь тик.
    pub max_impulse: f32,
    /// Допустимая глубина контакта в начале движения в метрах без отступа.
    pub max_penetration: f32,
    /// Ограничения подготовки индекса и каждого запроса.
    pub limits: Limits,
}

impl Default for RapierImpulseConfig3d {
    fn default() -> Self {
        Self {
            mass: 75.,
            restitution: 0.,
            max_impulse: 150.,
            max_penetration: 0.1,
            limits: Limits::default(),
        }
    }
}

impl RapierImpulseConfig3d {
    fn validate(self) -> Result<(), Fault> {
        if !self.mass.is_finite() || self.mass <= 0. || !self.mass.recip().is_finite() {
            return Err(Fault::InvalidConfig("mass"));
        }
        if !(0.0..=1.0).contains(&self.restitution) {
            return Err(Fault::InvalidConfig("restitution"));
        }
        if !self.max_impulse.is_finite() || self.max_impulse < 0. {
            return Err(Fault::InvalidConfig("max_impulse"));
        }
        if !self.max_penetration.is_finite() || self.max_penetration < 0. {
            return Err(Fault::InvalidConfig("max_penetration"));
        }
        Ok(())
    }
}

/// Результат зафиксированного тика с реакцией динамического тела.
#[derive(Clone, Debug, PartialEq)]
pub struct RapierImpulseStep3d {
    /// Движение и общие счётчики запросов.
    pub motion: RapierCharacterStep3d,
    /// Контакт и фактически переданный импульс. При раздвижении возможен ноль.
    pub exchange: Option<ContactImpulse>,
}

impl RapierCharacter3d {
    /// Выполняет один фиксированный тик с передачей импульса в точке контакта.
    /// Мир не продвигается. Реакция меняет скорость тела до следующего шага мира.
    /// Несколько персонажей обрабатывайте в постоянном порядке.
    ///
    /// # Errors
    ///
    /// При отказе проверки движения, контакта или бюджета обе стороны сохраняют
    /// исходное состояние. Для повтора используйте тот же снимок мира.
    pub fn step_with_impulses(
        &mut self,
        input: CharacterInput3d,
        world: &mut RapierDynamicsWorld3d,
        options: RapierImpulseConfig3d,
    ) -> Result<RapierImpulseStep3d, Fault> {
        let result = self
            .step_with_contacts(
                input,
                world,
                RapierContactConfig3d {
                    impulse: options,
                    friction: 0.,
                    max_contacts: 1,
                },
            )
            .map_err(|error| match error {
                Fault::ContactLimit { next, .. } => Fault::ReactionBlocked(next),
                other => other,
            })?;
        Ok(RapierImpulseStep3d {
            motion: result.motion,
            exchange: result.exchanges.into_iter().next(),
        })
    }

    /// Обрабатывает одновременные и последовательные контакты с трением.
    /// Положение тел остаётся снимком одного шага мира.
    ///
    /// # Errors
    ///
    /// Неверные параметры, исчерпание бюджета, блокировка или ошибка расчёта
    /// оставляют контроллер и скорости всех тел без изменений.
    pub fn step_with_contacts(
        &mut self,
        input: CharacterInput3d,
        world: &mut RapierDynamicsWorld3d,
        options: RapierContactConfig3d,
    ) -> Result<RapierContactStep3d, Fault> {
        options.validate()?;
        let mut next = self.clone();
        let result = next
            .simulate(
                input,
                &world.queries(options.impulse.limits)?,
                Some(options),
                None,
            )?
            .result;
        world
            .apply_contact_impulses(&result.exchanges)
            .map_err(Fault::Impulse)?;
        *self = next;
        Ok(result)
    }
}

// Только принятые участки пути. Пробы подъёма или поиска пола не толкают тела.
// Три контакта в полёте, до двух поворотов на земле и конечная точка.
#[derive(Default)]
pub(super) struct Path {
    pub(super) points: [Vec3; 6],
    pub(super) len: usize,
}

pub(super) fn dot(a: Vec3, b: Vec3) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

impl Probe<'_, '_> {
    pub(super) fn waypoint(&mut self, to: Vec3) -> Result<(), Fault> {
        if let Some(path) = self.path.as_mut() {
            let slot = path.points.get_mut(path.len).ok_or(Fault::InvalidMotion)?;
            *slot = to;
            path.len += 1;
        }
        Ok(())
    }

    pub(super) fn react(
        &mut self,
        base: Vec3,
        wanted: Vec3,
        resolved: Resolution,
        dt: f32,
        options: RapierContactConfig3d,
    ) -> Result<(Resolution, Vec<ContactImpulse>), Fault> {
        self.waypoint(resolved.position)?;
        if self.frame.is_some() {
            return self.continuous(base, wanted, resolved, options);
        }
        let path = self.path.take().ok_or(Fault::InvalidMotion)?;
        let dynamic = Filter {
            bodies: Bodies::Dynamic,
            initial: InitialContact::Report,
            ..self.filter
        };
        let mut at = base;
        let mut left = dt;
        let desired = (wanted - base) * dt.recip();
        let mut moved = false;
        for (i, &to) in path.points[..path.len].iter().enumerate() {
            let delta = to - at;
            if delta == Vec3::ZERO && (moved || i + 1 < path.len) {
                continue;
            }
            moved = true;
            // Коррекции отступа и спуска на пол не создают энергию удара.
            let direction = delta.normalized_or_zero();
            let speed = dot(desired, direction).max(0.);
            let velocity = direction * speed;
            let mut skip = Vec::new();
            while let Some(hit) =
                self.sweep_excluding(&skip, at, delta, self.radius + self.config.skin, dynamic)?
            {
                // Проверяем скорость самой поверхности и при неподвижном персонаже.
                if hit.penetration <= self.config.skin && dot(direction, hit.normal) >= 0. {
                    let c = self
                        .queries
                        .contact_impulse(
                            hit,
                            velocity,
                            options.impulse.mass,
                            options.impulse.restitution,
                        )
                        .map_err(Fault::Impulse)?;
                    if c.body_impulse == Vec3::ZERO {
                        if skip.len() == MAX_CONTACT_BODIES {
                            return Err(Fault::ContactLimit {
                                limit: MAX_CONTACT_BODIES,
                                next: hit,
                            });
                        }
                        skip.push(hit.body);
                        continue;
                    }
                }
                let start = at + direction * hit.distance;
                if speed > 0. {
                    left = (left - hit.distance / speed).max(0.);
                }
                let motion = contacts::Travel {
                    at: start,
                    velocity,
                    left,
                    grounded: resolved.grounded,
                };
                let (end, exchanges) = self.contacts(hit, motion, options, dynamic)?;
                if speed == 0. && delta != Vec3::ZERO && contacts::spent(&exchanges) == 0. {
                    return Err(Fault::ReactionBlocked(hit));
                }
                self.report.climb = self.report.climb.min((end.position.y - base.y).max(0.));
                return Ok((end, exchanges));
            }
            if speed > 0. {
                left = (left - delta.length_squared().sqrt() / speed).max(0.);
            }
            at = to;
        }
        Ok((resolved, Vec::new()))
    }
}
