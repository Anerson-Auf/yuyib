use super::{
    ContactImpulse, Hit, ImpulseError as Error, MAX_CONTACT_BODIES, RapierDynamicsWorld3d,
    RigidBody, SceneQueries, Vec3, check_mass, vec3, vector,
};
use rapier3d::prelude::Vector;

impl RapierDynamicsWorld3d {
    /// Применяет импульсы к разным телам за одну операцию. Шаг мира остаётся за приложением.
    ///
    /// # Errors
    ///
    /// Проверяет весь пакет до первого изменения. Отклоняет повтор тела, превышение
    /// [`MAX_CONTACT_BODIES`] и ошибки [`Self::apply_impulse_at_point`].
    pub fn apply_contact_impulses(&mut self, contacts: &[ContactImpulse]) -> Result<(), Error> {
        if contacts.len() > MAX_CONTACT_BODIES {
            return Err(Error::ContactLimit);
        }
        let mut pending = Vec::with_capacity(contacts.len());
        for (i, c) in contacts.iter().enumerate() {
            if contacts[..i]
                .iter()
                .any(|other| other.hit.body == c.hit.body)
            {
                return Err(Error::DuplicateBody(c.hit.body));
            }
            if c.hit.sensor {
                return Err(Error::InvalidContact);
            }
            let handle = self.validate_impulse(c.hit.body, c.body_impulse, c.hit.position)?;
            if c.body_impulse != Vec3::ZERO {
                pending.push((handle, vector(c.body_impulse), vector(c.hit.position)));
            }
        }
        for (handle, impulse, point) in pending {
            self.bodies[handle].apply_impulse_at_point(impulse, point, true);
        }
        Ok(())
    }
}

impl SceneQueries<'_> {
    /// Совместный ответ на одновременные контакты с разными телами.
    /// Возвращает импульсы по возрастанию идентификатора тела. Скорость
    /// персонажа в последнем элементе учитывает весь пакет.
    ///
    /// # Errors
    ///
    /// Отклоняет повторы, превышение [`MAX_CONTACT_BODIES`], неверные параметры
    /// или отсутствие сходимости за 64 прохода. Мир остаётся неизменным.
    pub fn contact_impulses(
        &self,
        hits: &[Hit],
        velocity: Vec3,
        mass: f32,
        restitution: f32,
        friction: f32,
    ) -> Result<Vec<ContactImpulse>, Error> {
        if hits.len() > MAX_CONTACT_BODIES {
            return Err(Error::ContactLimit);
        }
        check_mass(mass)?;
        if !(0.0..=1.0).contains(&restitution) {
            return Err(Error::InvalidRestitution);
        }
        if friction < 0. || !friction.is_finite() {
            return Err(Error::InvalidFriction);
        }
        if !velocity.length_squared().is_finite() {
            return Err(Error::InvalidMotion);
        }
        if let [hit] = hits
            && friction == 0.
        {
            return Ok(vec![self.contact_impulse(
                *hit,
                velocity,
                mass,
                restitution,
            )?]);
        }
        let inv = mass.recip();
        let mut rows = Vec::with_capacity(hits.len());
        for &hit in hits {
            let (_, body) = self.world.dynamic_body(hit.body)?;
            if rows.iter().any(|r: &Row<'_>| r.hit.body == hit.body) {
                return Err(Error::DuplicateBody(hit.body));
            }
            rows.push(Row::new(body, hit, vector(velocity), inv, restitution)?);
        }
        rows.sort_unstable_by_key(|r| (r.hit.body.index(), r.hit.body.generation()));
        let mut actor = vector(velocity);
        for _ in 0..64 {
            let mut settled = true;
            for row in &mut rows {
                settled &= row.update(&mut actor, inv, friction)?;
            }
            if settled {
                let mut before = velocity;
                return rows
                    .into_iter()
                    .map(|r| {
                        let body_impulse = vec3(-r.impulse());
                        let after = before - body_impulse * inv;
                        if !after.length_squared().is_finite()
                            || !body_impulse.length_squared().is_finite()
                        {
                            return Err(Error::InvalidMotion);
                        }
                        let c = ContactImpulse {
                            hit: r.hit,
                            body_impulse,
                            velocity_before: before,
                            velocity_after: after,
                        };
                        before = after;
                        Ok(c)
                    })
                    .collect();
            }
        }
        Err(Error::UnresolvedContacts)
    }
}

// Изменение скорости точки тела на единицу импульса с учётом плеча.
fn response(body: &RigidBody, arm: Vector, impulse: Vector) -> Vector {
    let mass = body.mass_properties();
    impulse * mass.effective_inv_mass
        + (mass.effective_world_inv_inertia * arm.cross(impulse)).cross(arm)
}

struct Row<'a> {
    body: &'a RigidBody,
    hit: Hit,
    arm: Vector,
    incoming: Vector,
    bias: f32,
    normal_mass: f32,
    tangent_mass: f32,
    pressure: f32,
    shear: Vector,
    tolerance: f32,
}

impl<'a> Row<'a> {
    fn new(
        body: &'a RigidBody,
        hit: Hit,
        actor: Vector,
        inv: f32,
        restitution: f32,
    ) -> Result<Self, Error> {
        let n = vector(hit.normal);
        if hit.sensor || !n.is_normalized() || !hit.position.length_squared().is_finite() {
            return Err(Error::InvalidContact);
        }
        let point = vector(hit.position);
        let incoming = body.velocity_at_point(point);
        let relative = incoming - actor;
        if !relative.length_squared().is_finite() {
            return Err(Error::InvalidMotion);
        }
        let arm = point - body.center_of_mass();
        let kn = inv + n.dot(response(body, arm, n));
        // Верхняя оценка наибольшего собственного значения в касательной
        // плоскости ограничивает шаг проекции на круг трения.
        let (u, v) = n.any_orthonormal_pair();
        let ku = response(body, arm, u);
        let kv = response(body, arm, v);
        let kt = inv + u.dot(ku).max(v.dot(kv)) + u.dot(kv).abs();
        if kn <= 0. || kt <= 0. || !kn.is_finite() || !kt.is_finite() {
            return Err(Error::InvalidMass);
        }
        Ok(Self {
            body,
            hit,
            arm,
            incoming,
            bias: restitution * n.dot(relative).max(0.),
            normal_mass: kn.recip(),
            tangent_mass: kt.recip(),
            pressure: 0.,
            shear: Vector::ZERO,
            tolerance: 2.0e-6 * relative.length().max(1.),
        })
    }

    fn impulse(&self) -> Vector {
        vector(self.hit.normal) * self.pressure + self.shear
    }

    fn update(&mut self, actor: &mut Vector, inv: f32, friction: f32) -> Result<bool, Error> {
        let n = vector(self.hit.normal);
        let old = self.impulse();
        let relative = self.incoming - response(self.body, self.arm, old) - *actor;
        let step = (relative.dot(n) + self.bias) * self.normal_mass;
        if !step.is_finite() {
            return Err(Error::InvalidMotion);
        }
        let pressure = (self.pressure + step).max(0.);
        let dn = n * (pressure - self.pressure);
        self.pressure = pressure;
        if friction > 0. {
            let slip = relative - response(self.body, self.arm, dn) - dn * inv;
            let trial = self.shear + slip * self.tangent_mass;
            let shear = trial - n * trial.dot(n);
            let limit = friction * pressure;
            let length = shear.length();
            if !limit.is_finite() || !length.is_finite() {
                return Err(Error::InvalidMotion);
            }
            self.shear = if length > limit {
                shear * (limit / length)
            } else {
                shear
            };
        }
        let delta = self.impulse() - old;
        *actor += delta * inv;
        if !actor.length_squared().is_finite() || !self.impulse().length_squared().is_finite() {
            return Err(Error::InvalidMotion);
        }
        Ok(delta.length() <= self.tolerance * self.normal_mass.min(self.tangent_mass))
    }
}
