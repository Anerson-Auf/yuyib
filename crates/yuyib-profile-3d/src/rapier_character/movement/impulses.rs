use super::{
    Bodies, CharacterInput3d, Fault, Filter, Hit, InitialContact, Limits, Probe, RapierCharacter3d,
    RapierCharacterStep3d, RapierDynamicsWorld3d, Resolution, Vec3,
};
use yuyib_physics::queries3d::ContactImpulse;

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
        options.validate()?;
        let mut next = self.clone();
        let result = next.simulate(input, &world.queries(options.limits)?, Some(options))?;
        if let Some(contact) = result.exchange {
            world
                .apply_impulse_at_point(
                    contact.hit.body,
                    contact.body_impulse,
                    contact.hit.position,
                )
                .map_err(Fault::Impulse)?;
        }
        *self = next;
        Ok(result)
    }
}

// Только принятые участки пути. Пробы подъёма или поиска пола не толкают тела.
// Три контакта в полёте, до двух поворотов на земле и конечная точка.
#[derive(Default)]
pub(super) struct Path {
    points: [Vec3; 6],
    len: usize,
}

fn dot(a: Vec3, b: Vec3) -> f32 {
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
        options: RapierImpulseConfig3d,
    ) -> Result<(Resolution, Option<ContactImpulse>), Fault> {
        self.waypoint(resolved.position)?;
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
            let mut skip = None;
            while let Some(mut hit) =
                self.sweep(skip, at, delta, self.radius + self.config.skin, dynamic)?
            {
                let separation = hit.penetration;
                hit.penetration = (separation - self.config.skin).max(0.);
                if hit.penetration > options.max_penetration {
                    return Err(Fault::InitialPenetration(hit));
                }
                let contact = self
                    .queries
                    .contact_impulse(hit, velocity, options.mass, options.restitution)
                    .map_err(Fault::Impulse)?;
                let required = contact.body_impulse.length_squared().sqrt();
                if required > options.max_impulse {
                    return Err(Fault::ImpulseLimit {
                        required,
                        limit: options.max_impulse,
                    });
                }
                if required == 0. && hit.penetration == 0. && dot(direction, hit.normal) >= 0. {
                    if skip.is_some() {
                        return Err(Fault::ReactionBlocked(hit));
                    }
                    skip = Some(hit.body);
                    continue;
                }
                if speed == 0. && delta != Vec3::ZERO && required == 0. {
                    return Err(Fault::ReactionBlocked(hit));
                }
                let start = at + direction * hit.distance;
                if speed > 0. {
                    left = (left - hit.distance / speed).max(0.);
                }
                // Пока мир не сделал следующий шаг, движение внутрь тела запрещено.
                let v = contact.velocity_after;
                let free = v - hit.normal * dot(v, hit.normal).min(0.);
                let offset = hit.normal * separation + free * left;
                self.report.ceiling =
                    (hit.normal.y < -0.001 && velocity.y > 0.).then_some(hit.body);
                self.report.blocked = (hit.normal.y.abs() < self.min_up).then_some(hit.body);
                let end = self.response(
                    start,
                    offset,
                    hit,
                    separation,
                    resolved.grounded && v.y <= 0.,
                    dynamic,
                )?;
                self.report.climb = self.report.climb.min((end.position.y - base.y).max(0.));
                return Ok((end, Some(contact)));
            }
            if speed > 0. {
                left = (left - delta.length_squared().sqrt() / speed).max(0.);
            }
            at = to;
        }
        Ok((resolved, None))
    }

    fn response(
        &mut self,
        start: Vec3,
        mut delta: Vec3,
        hit: Hit,
        separation: f32,
        grounded: bool,
        dynamic: Filter,
    ) -> Result<Resolution, Fault> {
        if let Some(block) = self.cast(start, delta)? {
            if !grounded || block.normal.y < self.min_up || delta.y >= 0. {
                return Err(Fault::ReactionBlocked(block));
            }
            // Опора гасит направленную в пол часть реакции. После проекции
            // на пол сохраняем зазор до тела вдоль касательной к опоре.
            let n = block.normal;
            delta = delta - n * dot(delta, n).min(0.);
            let needed = separation - dot(delta, hit.normal);
            if needed > 0. {
                let side = hit.normal - n * dot(hit.normal, n);
                let width = side.length_squared();
                if width <= f32::EPSILON
                    || needed > (self.radius + delta.length_squared().sqrt()) * width.sqrt()
                {
                    return Err(Fault::ReactionBlocked(block));
                }
                delta = delta + side * (needed / width);
            }
            if let Some(other) = self.cast(start, delta)? {
                return Err(Fault::ReactionBlocked(other));
            }
        }
        let end = start + delta;
        if !end.length_squared().is_finite() {
            return Err(Fault::InvalidMotion);
        }
        if let Some(block) = self.sweep(Some(hit.body), start, delta, self.radius, dynamic)? {
            return Err(Fault::ReactionBlocked(block));
        }
        if grounded {
            let floor = self.land(end, 2. * self.config.skin, 1)?;
            if floor.position != end
                && let Some(other) =
                    self.sweep(None, end, floor.position - end, self.radius, dynamic)?
            {
                return Err(Fault::ReactionBlocked(other));
            }
            return Ok(floor);
        }
        Ok(self.finish(end, None, 1))
    }
}
