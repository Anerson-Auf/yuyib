use super::{
    ContactImpulse, Fault, Filter, Hit, Probe, RapierContactConfig3d, Resolution, Vec3, dot,
};
use yuyib_physics::{BodyId3d, queries3d::MAX_CONTACT_BODIES};

pub(in super::super) fn spent(contacts: &[ContactImpulse]) -> f32 {
    contacts
        .iter()
        .map(|c| c.body_impulse.length_squared().sqrt())
        .sum()
}

pub(in super::super) struct Travel {
    pub at: Vec3,
    pub velocity: Vec3,
    pub left: f32,
    pub grounded: bool,
}

struct Boundary {
    hit: Hit,
    point: Vec3,
}

#[derive(Default)]
pub(in super::super) struct Plan {
    pub(in super::super) excluded: Vec<BodyId3d>,
    boundaries: Vec<Boundary>,
    pub(in super::super) exchanges: Vec<ContactImpulse>,
}

impl Plan {
    fn include(
        &mut self,
        hit: Hit,
        at: Vec3,
        skin: f32,
        options: RapierContactConfig3d,
    ) -> Result<Hit, Fault> {
        self.include_at(hit, at + hit.normal * hit.penetration, skin, options)
    }

    pub(in super::super) fn include_at(
        &mut self,
        mut hit: Hit,
        point: Vec3,
        skin: f32,
        options: RapierContactConfig3d,
    ) -> Result<Hit, Fault> {
        if self.excluded.len() >= options.max_contacts {
            return Err(Fault::ContactLimit {
                limit: options.max_contacts,
                next: hit,
            });
        }
        hit.penetration = (hit.penetration - skin).max(0.);
        if hit.penetration > options.impulse.max_penetration {
            return Err(Fault::InitialPenetration(hit));
        }
        self.excluded.push(hit.body);
        self.boundaries.push(Boundary { hit, point });
        Ok(hit)
    }

    // До следующего шага мира тела остаются на месте. После каждого удара
    // ограничиваем путь всеми уже пройденными плоскостями контакта.
    fn project(&self, travel: &Travel, floor: Option<Hit>, skin: f32) -> Result<Vec3, Fault> {
        // Выход из начального пересечения не расходует время отскока.
        let correction = self.constrain(travel, Vec3::ZERO, floor, skin)?;
        self.constrain(
            travel,
            correction + travel.velocity * travel.left,
            floor,
            skin,
        )
    }

    pub(in super::super) fn constrain(
        &self,
        travel: &Travel,
        mut delta: Vec3,
        floor: Option<Hit>,
        skin: f32,
    ) -> Result<Vec3, Fault> {
        let tolerance = (skin * 0.01).min(1.0e-5);
        // Вычитаем прошлую коррекцию каждой грани при повторной проекции,
        // иначе пара симметричных препятствий сдвигает капсулу вбок.
        let mut correction = [0_f32; MAX_CONTACT_BODIES + 1];
        for _ in 0..64 {
            let mut largest = 0.0_f32;
            let planes = self
                .boundaries
                .iter()
                .map(|b| (b.point - travel.at, b.hit.normal))
                .chain(floor.map(|h| (Vec3::ZERO, h.normal)));
            for (offset, (point, normal)) in correction.iter_mut().zip(planes) {
                let projected = (*offset + dot(point - delta, normal)).max(0.);
                let change = projected - *offset;
                largest = largest.max(change.abs());
                delta = delta + normal * change;
                *offset = projected;
            }
            if !delta.length_squared().is_finite()
                || !(travel.at + delta).length_squared().is_finite()
            {
                return Err(Fault::InvalidMotion);
            }
            if largest <= tolerance {
                return Ok(delta);
            }
        }
        Err(Fault::ReactionBlocked(self.boundaries[0].hit))
    }
}

impl Probe<'_, '_> {
    pub(super) fn contacts(
        &mut self,
        first: Hit,
        mut travel: Travel,
        options: RapierContactConfig3d,
        dynamic: Filter,
    ) -> Result<(Resolution, Vec<ContactImpulse>), Fault> {
        let mut plan = Plan::default();
        let mut pending = first;
        let skin = self.config.skin;
        let radius = self.radius + skin;
        self.report.blocked = None;
        self.report.ceiling = None;
        loop {
            let mut group = vec![plan.include(pending, travel.at, skin, options)?];
            // Нулевая длина собирает контакты в одной точке пути до расчёта
            // импульсов. Малый допуск компенсирует округление времени входа.
            let tolerance = (skin * 0.01).min(1e-5);
            while let Some(mut other) = self.sweep_excluding(
                &plan.excluded,
                travel.at,
                Vec3::ZERO,
                radius + tolerance,
                dynamic,
            )? {
                other.penetration = (other.penetration - tolerance).max(0.);
                group.push(plan.include(other, travel.at, skin, options)?);
            }
            for hit in &group {
                if hit.normal.y < -0.001 && travel.velocity.y > 0. {
                    self.report.ceiling = Some(hit.body);
                }
                if hit.normal.y.abs() < self.min_up {
                    self.report.blocked = Some(hit.body);
                }
            }
            let cfg = options.impulse;
            let response = self
                .queries
                .contact_impulses(
                    &group,
                    travel.velocity,
                    cfg.mass,
                    cfg.restitution,
                    options.friction,
                )
                .map_err(Fault::Impulse)?;
            travel.velocity = response.last().ok_or(Fault::InvalidMotion)?.velocity_after;
            plan.exchanges.extend(response);
            let required = spent(&plan.exchanges);
            if required > cfg.max_impulse {
                return Err(Fault::ImpulseLimit {
                    required,
                    limit: cfg.max_impulse,
                });
            }

            let grounded = travel.grounded && travel.velocity.y <= 0.;
            let mut floor = None;
            let (delta, next, fraction) = loop {
                let delta = plan.project(&travel, floor, skin)?;
                if delta == Vec3::ZERO {
                    break (delta, None, 1.);
                }
                let next =
                    self.sweep_excluding(&plan.excluded, travel.at, delta, radius, dynamic)?;
                let fraction = match next {
                    Some(h) => (h.distance / delta.length_squared().sqrt()).clamp(0., 1.),
                    _ => 1.,
                };
                if let Some(block) = self.cast(travel.at, delta * fraction)? {
                    if floor.is_some() || !grounded || block.normal.y < self.min_up || delta.y >= 0.
                    {
                        return Err(Fault::ReactionBlocked(block));
                    }
                    floor = Some(block);
                    continue;
                }
                break (delta, next, fraction);
            };
            travel.at = travel.at + delta * fraction;
            travel.left *= 1. - fraction;
            if let Some(hit) = next {
                pending = hit;
                continue;
            }
            let count = plan.exchanges.len();
            let end = if grounded {
                let result = self.land(travel.at, skin * 2., count)?;
                if result.position != travel.at
                    && let Some(other) = self.sweep(
                        None,
                        travel.at,
                        result.position - travel.at,
                        self.radius,
                        dynamic,
                    )?
                {
                    return Err(Fault::ReactionBlocked(other));
                }
                result
            } else {
                self.finish(travel.at, None, count)
            };
            return Ok((end, plan.exchanges));
        }
    }
}
