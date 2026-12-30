use super::impulses::{
    contacts::{Plan, Travel, spent},
    dot,
};
use super::{
    Bodies, CharacterInput3d, Fault, Filter, InitialContact, MotionFrame3d, MotionHit3d, Probe,
    RapierCharacter3d, RapierContactConfig3d, RapierContactStep3d, Resolution, UP, Vec3,
};
use yuyib_physics::{
    BodyId3d,
    queries3d::{ContactImpulse, MAX_CONTACT_BODIES, MotionSweep3d, QueryResult},
};

/// Один фиксированный тик с непрерывной проверкой подвижных тел.
#[derive(Clone, Debug, PartialEq)]
pub struct RapierContinuousStep3d {
    /// Итог и импульсы в конечных позах тел.
    pub result: RapierContactStep3d,
    /// Контакты в момент встречи. Сюда входят и кинематические препятствия.
    pub impacts: Vec<MotionHit3d>,
}

impl RapierCharacter3d {
    /// Двигает персонажа после одного [`yuyib_physics::RapierDynamicsWorld3d::step_with_motion`].
    /// Вызывайте один раз на персонажа в том же фиксированном тике.
    ///
    /// # Errors
    ///
    /// Несовпадение шага, блокировка, неверные настройки и исчерпание
    /// бюджета сохраняют персонажа и скорости тел на момент вызова.
    pub fn step_continuous(
        &mut self,
        input: CharacterInput3d,
        frame: &mut MotionFrame3d<'_>,
        options: RapierContactConfig3d,
    ) -> Result<RapierContinuousStep3d, Fault> {
        options.validate()?;
        if self.controller.config().fixed_delta_seconds.to_bits() != frame.seconds().to_bits() {
            return Err(Fault::InvalidConfig("fixed_delta_seconds"));
        }
        let mut next = self.clone();
        let result = next.simulate(
            input,
            &frame.queries(options.impulse.limits)?,
            Some(options),
            Some(frame),
        )?;
        frame
            .apply_contact_impulses(&result.result.exchanges)
            .map_err(Fault::Impulse)?;
        *self = next;
        Ok(result)
    }
}

#[derive(Clone, Copy)]
struct Segment {
    from: Vec3,
    delta: Vec3,
    start: f32,
    end: f32,
}

impl Segment {
    fn at(self, t: f32) -> Vec3 {
        if self.end <= self.start {
            self.from
        } else {
            self.from + self.delta * ((t - self.start) / (self.end - self.start)).clamp(0., 1.)
        }
    }
}

impl Probe<'_, '_> {
    pub(super) fn moving_filter(&self) -> Filter {
        Filter {
            bodies: if self.config.include_kinematics {
                Bodies::All
            } else {
                Bodies::Dynamic
            },
            initial: InitialContact::Report,
            ..self.filter
        }
    }

    fn trace(
        &mut self,
        path: Segment,
        excluded: &[BodyId3d],
        padding: f32,
        options: RapierContactConfig3d,
    ) -> Result<Option<MotionHit3d>, Fault> {
        let frame = self.frame.ok_or(Fault::InvalidMotion)?;
        if frame.moving_colliders() <= excluded.len() + usize::from(self.ride.is_some()) {
            return Ok(None);
        }
        self.reserve_cast()?;
        let mut ids;
        let mut curve = 0.;
        let skip = if let Some((id, motion, _)) = self.ride {
            ids = [id; MAX_CONTACT_BODIES + 1];
            ids[..excluded.len()].copy_from_slice(excluded);
            if excluded.is_empty() {
                curve = motion.chord_error_bound() * (path.end - path.start).powi(2);
            }
            &ids[..=excluded.len()]
        } else {
            excluded
        };
        let sweep = MotionSweep3d {
            center: path.from + UP * self.config.half_height,
            delta: path.delta,
            half_height: self.config.half_height,
            radius: self.radius + self.config.skin + padding + curve,
            start: path.start,
            end: path.end,
        };
        let mut filter = self.moving_filter();
        if frame.substep() > 0 && excluded.is_empty() && path.end > path.start {
            filter.initial = InitialContact::IgnoreSeparating;
        }
        let res = frame.sweep_upright(sweep, filter, skip, options.impulse.limits)?;
        self.record(QueryResult {
            hit: None,
            stats: res.stats,
        });
        Ok(res.impact.map(|mut hit| {
            hit.hit.penetration = (hit.hit.penetration - curve).max(0.);
            hit
        }))
    }

    // Пробы ступени не входят в путь. Движение опоры распределено по
    // тому же интервалу времени, что и собственное движение персонажа.
    pub(super) fn continuous(
        &mut self,
        base: Vec3,
        wanted: Vec3,
        resolved: Resolution,
        options: RapierContactConfig3d,
    ) -> Result<(Resolution, Vec<ContactImpulse>), Fault> {
        let path = self.path.take().ok_or(Fault::InvalidMotion)?;
        let dt = self.frame.ok_or(Fault::InvalidMotion)?.seconds();
        let ride = self.ride;
        let offset = |t: f32| {
            ride.map_or(Vec3::ZERO, |(_, m, _)| {
                m.displacement_at(t) - m.displacement_at(1.)
            })
        };
        let parts = ride.map_or(1, |(_, _, parts)| parts);
        let mut start = 0.;
        let mut at = base;
        let desired = (wanted - base) * dt.recip();
        for &to in &path.points[..path.len] {
            let delta = to - at;
            if delta == Vec3::ZERO {
                continue;
            }
            let dir = delta.normalized_or_zero();
            let speed = dot(desired, dir).max(0.);
            let end = if speed > 0. {
                (start + delta.length_squared().sqrt() / (speed * dt)).min(1.)
            } else {
                start
            };
            let local = Segment {
                from: at,
                delta,
                start,
                end,
            };
            let mut t = start;
            for part in 1..=parts {
                let next = (f32::from(part) / f32::from(parts)).min(end);
                if next < t || (next <= t && end > start) {
                    continue;
                }
                let from = local.at(t) + offset(t);
                let dest = if end > start { local.at(next) } else { to } + offset(next);
                let path = Segment {
                    from,
                    delta: dest - from,
                    start: t,
                    end: next,
                };
                if let Some(hit) = self.trace(path, &[], 0., options)? {
                    let velocity = if next > t {
                        path.delta * ((next - t) * dt).recip()
                    } else {
                        Vec3::ZERO
                    };
                    return self.respond(path, hit, velocity, resolved.grounded, options);
                }
                t = next;
                if t >= end {
                    break;
                }
            }
            at = to;
            start = end;
        }
        // Даже после ранней остановки у стены цель продолжает движение.
        for part in 1..=parts {
            let end = f32::from(part) / f32::from(parts);
            if end <= start {
                continue;
            }
            let segment = Segment {
                from: at + offset(start),
                delta: offset(end) - offset(start),
                start,
                end,
            };
            if let Some(hit) = self.trace(segment, &[], 0., options)? {
                let velocity = segment.delta * ((end - start) * dt).recip();
                return self.respond(segment, hit, velocity, resolved.grounded, options);
            }
            start = end;
        }
        if !resolved.grounded && wanted.y <= base.y {
            let end =
                self.find_support(resolved.position, self.config.skin * 2., resolved.contacts)?;
            return Ok((end, Vec::new()));
        }
        Ok((resolved, Vec::new()))
    }

    fn find_support(&mut self, at: Vec3, down: f32, count: usize) -> Result<Resolution, Fault> {
        let before = self.filter;
        self.filter.bodies = if self.config.include_kinematics {
            Bodies::All
        } else {
            Bodies::FixedAndDynamic
        };
        let result = self.land(at, down, count);
        self.filter = before;
        result
    }

    fn contact_group(
        &mut self,
        plan: &mut Plan,
        first: MotionHit3d,
        at: Vec3,
        mut velocity: Vec3,
        options: RapierContactConfig3d,
    ) -> Result<(Vec3, bool), Fault> {
        let skin = self.config.skin;
        let time = first.fraction;
        let mut on_floor = false;
        let mut hits = Vec::new();
        let point = Segment {
            from: at,
            delta: Vec3::ZERO,
            start: time,
            end: time,
        };
        let mut candidate = Some(first);
        let tolerance = (skin * 0.01).min(1e-5);
        while let Some(impact) = candidate {
            let mut hit = impact.hit;
            hit.position = impact.end_position;
            hit.normal = impact.end_normal;
            // Ограничиваем конечную позу плоскостью на той же стороне
            // повернувшейся грани. Для потолка ближе верхняя полусфера.
            let mut boundary = hit.position + hit.normal * (self.radius + skin);
            if hit.normal.y < 0. {
                boundary = boundary - UP * (2. * self.config.half_height);
            }
            let contact = plan.include_at(hit, boundary, skin, options)?;
            if hit.normal.y >= self.min_up && velocity.y <= 0. {
                on_floor = true;
            } else if hit.normal.y < -0.001 && velocity.y > 0. {
                self.report.ceiling = Some(hit.body);
            } else {
                self.report.blocked = Some(hit.body);
            }
            if impact.dynamic {
                hits.push(contact);
            } else {
                velocity = velocity - hit.normal * dot(velocity, hit.normal).min(0.);
            }
            self.impacts.push(impact);
            candidate = self.trace(point, &plan.excluded, tolerance, options)?;
            if let Some(other) = &mut candidate {
                other.hit.penetration = (other.hit.penetration - tolerance).max(0.);
            }
        }
        let cfg = options.impulse;
        let response = self
            .queries
            .contact_impulses(&hits, velocity, cfg.mass, cfg.restitution, options.friction)
            .map_err(Fault::Impulse)?;
        if let Some(last) = response.last() {
            velocity = last.velocity_after;
        }
        plan.exchanges.extend(response);
        let required = spent(&plan.exchanges);
        if required > cfg.max_impulse {
            return Err(Fault::ImpulseLimit {
                required,
                limit: cfg.max_impulse,
            });
        }
        Ok((velocity, on_floor))
    }

    fn respond(
        &mut self,
        mut segment: Segment,
        mut first: MotionHit3d,
        mut velocity: Vec3,
        grounded: bool,
        options: RapierContactConfig3d,
    ) -> Result<(Resolution, Vec<ContactImpulse>), Fault> {
        let mut plan = Plan::default();
        let dt = self.frame.ok_or(Fault::InvalidMotion)?.seconds();
        let skin = self.config.skin;
        let mut floor = false;
        self.report.blocked = None;
        self.report.ceiling = None;
        loop {
            let time = first.fraction;
            let at = if segment.end <= segment.start {
                segment.from + segment.delta.normalized_or_zero() * first.hit.distance
            } else {
                segment.at(time)
            };
            let (after, on_floor) = self.contact_group(&mut plan, first, at, velocity, options)?;
            velocity = after;
            floor |= on_floor;
            // Плоскость опоры задана в конце тика. Проецируем в системе
            // пассажира, чтобы трение бокового удара не утопило его в лифте.
            let ride = self
                .ride
                .filter(|(id, _, _)| grounded && Some(*id) == self.report.support);
            let carry = ride.map_or(Vec3::ZERO, |(_, motion, _)| {
                motion.displacement_at(1.) - motion.displacement_at(time)
            });
            let travel = Travel {
                at: at + carry,
                velocity,
                left: dt * (1. - time),
                grounded,
            };
            let mut plane = ride.and(self.landing);
            self.filter.bodies = Bodies::Fixed;
            let next = loop {
                let delta =
                    carry + plan.constrain(&travel, velocity * travel.left - carry, plane, skin)?;
                segment = Segment {
                    from: at,
                    delta,
                    start: time,
                    end: 1.,
                };
                let next = if time < 1. || delta != Vec3::ZERO {
                    self.trace(segment, &plan.excluded, 0., options)?
                } else {
                    None
                };
                let to = next.map_or(at + delta, |h| segment.at(h.fraction));
                if let Some(block) = self.cast(at, to - at)? {
                    if plane.is_some() || !grounded || block.normal.y < self.min_up || delta.y >= 0.
                    {
                        return Err(Fault::ReactionBlocked(block));
                    }
                    plane = Some(block);
                    continue;
                }
                break next;
            };
            if let Some(hit) = next {
                first = hit;
                continue;
            }
            let end = at + segment.delta;
            let count = plan.excluded.len();
            let landed = if (grounded && (ride.is_some() || velocity.y <= 0.))
                || (floor && options.impulse.restitution == 0.)
            {
                self.find_support(end, skin * 2., count)?
            } else {
                self.finish(end, None, count)
            };
            // После вращения касательная плоскость могла перестать ограничивать форму.
            let before = self.filter;
            self.filter.bodies = if self.config.include_kinematics {
                Bodies::All
            } else {
                Bodies::FixedAndDynamic
            };
            self.check_start(landed.position)?;
            self.filter = before;
            return Ok((landed, plan.exchanges));
        }
    }
}
