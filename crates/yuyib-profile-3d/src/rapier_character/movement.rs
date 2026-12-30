use super::{RapierCharacter3d, RapierCharacterConfig3d, RapierCharacterError3d as Fault, Support};
use yuyib_character_3d::{
    CharacterCollisionError3d, CharacterCollisionResolution3d as Resolution,
    CharacterControllerStep3d, CharacterInput3d,
};
use yuyib_physics::{
    BodyId3d, RapierDynamicsWorld3d, Ray3d, Vec3,
    queries3d::{
        Bodies, Filter, Hit, InitialContact, KinematicPointMotion, Limits, MotionFrame3d,
        MotionHit3d, QueryResult, SceneQueries, Stats,
    },
};

const UP: Vec3 = Vec3::new(0., 1., 0.);

mod continuous;
mod impulses;
mod tick;
pub use continuous::RapierContinuousStep3d;
pub use impulses::{
    RapierContactConfig3d, RapierContactStep3d, RapierImpulseConfig3d, RapierImpulseStep3d,
};
pub use tick::RapierCcdTick3d;

/// Результат одного успешного фиксированного тика.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RapierCharacterStep3d {
    /// События и число контактов контроллера.
    pub step: CharacterControllerStep3d,
    /// Опора в конце движения.
    pub support: Option<BodyId3d>,
    /// Фактическое смещение с опорой до собственного движения.
    pub carried: Vec3,
    /// Набранная при подъёме на ступеньку или склон высота.
    pub climb: f32,
    /// Тело, ограничившее горизонтальный ход.
    pub blocked: Option<BodyId3d>,
    /// Тело, остановившее прыжок или подъём над ступенью.
    pub ceiling: Option<BodyId3d>,
    /// Число запросов, включая лучи и пробы без контакта.
    pub casts: u8,
    /// Сумма работы запросов за тик без построения индекса.
    pub stats: Stats,
}

impl RapierCharacter3d {
    /// Выполняет один фиксированный тик с обычным бюджетом запросов.
    /// Мир не продвигается. Для нескольких персонажей используйте [`Self::step_with_queries`].
    ///
    /// # Errors
    ///
    /// Возвращает ошибку подготовки индекса или шага без частичного перемещения.
    pub fn step(
        &mut self,
        input: CharacterInput3d,
        world: &RapierDynamicsWorld3d,
    ) -> Result<RapierCharacterStep3d, Fault> {
        self.step_with_queries(input, &world.queries(Limits::default())?)
    }

    /// Один тик с общим для нескольких персонажей индексом и лимитами приложения.
    ///
    /// # Errors
    ///
    /// Ошибки запросов, лимитов, начального пересечения или переноса
    /// оставляют позу, скорость и предыдущую опору без изменений.
    pub fn step_with_queries(
        &mut self,
        input: CharacterInput3d,
        queries: &SceneQueries<'_>,
    ) -> Result<RapierCharacterStep3d, Fault> {
        Ok(self.simulate(input, queries, None, None)?.result.motion)
    }

    fn simulate(
        &mut self,
        input: CharacterInput3d,
        queries: &SceneQueries<'_>,
        impulses: Option<RapierContactConfig3d>,
        frame: Option<&MotionFrame3d<'_>>,
    ) -> Result<RapierContinuousStep3d, Fault> {
        let mut next = self.controller;
        let motor = next.config();
        let grounded = next.is_grounded();
        let mut probe = Probe {
            queries,
            config: self.config,
            filter: Filter {
                groups: self.config.groups,
                exclude: self.config.exclude,
                bodies: if frame.is_none() && self.config.include_kinematics {
                    Bodies::FixedAndKinematic
                } else {
                    Bodies::Fixed
                },
                initial: InitialContact::IgnoreSeparating,
                ..Filter::default()
            },
            radius: motor.radius,
            min_up: motor.max_walkable_slope_radians.cos().max(f32::EPSILON),
            report: RapierCharacterStep3d::default(),
            path: impulses.map(|_| impulses::Path::default()),
            frame,
            ride: None,
            landing: None,
            impacts: Vec::new(),
        };
        let carried = probe.carry(next.position(), self.support)?;
        let base = next.position() + carried;
        probe.check_start(base)?;
        let mut fault = None;
        let mut exchanges = Vec::new();
        let step = next
            .step_with_collision_and_carry(input, carried, |wanted, _| {
                probe
                    .resolve(base, wanted, grounded)
                    .and_then(|resolved| {
                        if let Some(options) = impulses {
                            let (result, contact) = probe.react(
                                base,
                                wanted,
                                resolved,
                                motor.fixed_delta_seconds,
                                options,
                            )?;
                            exchanges = contact;
                            Ok(result)
                        } else {
                            Ok(resolved)
                        }
                    })
                    .map_err(|error| {
                        fault = Some(error);
                        CharacterCollisionError3d::custom("Rapier character movement failed")
                    })
            })
            .map_err(|error| fault.unwrap_or_else(|| error.into()))?;

        if let Some(contact) = exchanges.last() {
            let mut velocity = contact.velocity_after;
            if frame.is_some() && probe.report.support.is_some() {
                // Высота пассажира уже учитывает перенос платформой.
                velocity.y = 0.;
            }
            next.set_contact_velocity(velocity)?;
        }
        let support = if let Some(body) = probe.report.support {
            Some(Support {
                body,
                pose: if let Some(frame) = frame {
                    frame
                        .poses(body, probe.moving_filter())?
                        .map(|(_, now)| now)
                } else {
                    queries.kinematic_transform(body, probe.filter)?
                },
            })
        } else {
            None
        };
        self.controller = next;
        self.support = support;
        Ok(RapierContinuousStep3d {
            result: RapierContactStep3d {
                motion: RapierCharacterStep3d {
                    step,
                    carried,
                    ..probe.report
                },
                exchanges,
            },
            impacts: probe.impacts,
        })
    }
}

struct Probe<'a, 'world> {
    queries: &'a SceneQueries<'world>,
    config: RapierCharacterConfig3d,
    filter: Filter,
    radius: f32,
    min_up: f32,
    report: RapierCharacterStep3d,
    path: Option<impulses::Path>,
    frame: Option<&'a MotionFrame3d<'world>>,
    ride: Option<(BodyId3d, KinematicPointMotion, u8)>,
    landing: Option<Hit>,
    impacts: Vec<MotionHit3d>,
}

impl Probe<'_, '_> {
    fn carry(&mut self, at: Vec3, support: Option<Support>) -> Result<Vec3, Fault> {
        let Some(Support {
            body,
            pose: Some(before),
        }) = support
        else {
            return Ok(Vec3::ZERO);
        };
        let now = if let Some(frame) = self.frame {
            let Some((start, end)) = frame.poses(body, self.moving_filter())? else {
                return Ok(Vec3::ZERO);
            };
            // Телепортация до шага не является переносом пассажира.
            if start != before {
                return Ok(Vec3::ZERO);
            }
            self.filter.bodies = Bodies::FixedAndSupport(body);
            end
        } else if let Some(current) = self.queries.kinematic_transform(body, self.filter)? {
            current
        } else {
            return Ok(Vec3::ZERO);
        };
        // На опоре закреплён центр нижней полусферы. Ось капсулы остаётся
        // вертикальной при любом повороте платформы.
        let motion = before
            .point_motion(now, at)
            .map_err(|_| Fault::InvalidMotion)?;
        let error = motion.chord_error_bound();
        let mut filter = self.filter;
        if self.path.is_some() && self.frame.is_none() {
            filter.bodies = Bodies::All;
        }
        if error == 0. {
            if self.frame.is_some() {
                self.ride = Some((body, motion, 1));
            }
            let travel = motion.displacement_at(1.);
            if travel != Vec3::ZERO
                && let Some(hit) = self.sweep(Some(body), at, travel, self.radius, filter)?
            {
                return Err(Fault::CarryBlocked(hit));
            }
            return Ok(travel);
        }
        if !error.is_finite() {
            return Err(Fault::InvalidMotion);
        }
        let tolerance = (self.radius * 0.05).min(0.01);
        let parts = (1..=self.config.max_casts)
            .find(|&n| error <= tolerance * f32::from(n).powi(2))
            .ok_or(Fault::CastLimit(self.config.max_casts))?;
        let radius = self.radius + error / f32::from(parts).powi(2);
        if self.frame.is_some() {
            self.ride = Some((body, motion, parts));
        }
        filter.initial = InitialContact::Report;
        let mut carried = Vec3::ZERO;
        for i in 1..=parts {
            let t = f32::from(i) / f32::from(parts);
            let next = motion.displacement_at(t);
            if let Some(hit) =
                self.sweep(Some(body), at + carried, next - carried, radius, filter)?
            {
                return Err(Fault::CarryBlocked(hit));
            }
            carried = next;
        }
        Ok(carried)
    }

    fn check_start(&mut self, at: Vec3) -> Result<(), Fault> {
        // Уменьшенная форма отсекает допустимое касание пола. Иначе при
        // равной нулевой дистанции пол мог бы скрыть глубокий контакт со стеной.
        let filter = Filter {
            initial: InitialContact::Report,
            ..self.filter
        };
        if let Some(mut hit) =
            self.sweep(None, at, Vec3::ZERO, self.radius - self.config.skin, filter)?
            && hit.penetration > 0.
        {
            hit.penetration += self.config.skin;
            return Err(Fault::InitialPenetration(hit));
        }
        Ok(())
    }

    fn reserve_cast(&mut self) -> Result<(), Fault> {
        if self.report.casts >= self.config.max_casts {
            return Err(Fault::CastLimit(self.config.max_casts));
        }
        self.report.casts += 1;
        Ok(())
    }

    fn record(&mut self, result: QueryResult) -> Option<Hit> {
        let stats = &mut self.report.stats;
        stats.nodes += result.stats.nodes;
        stats.colliders += result.stats.colliders;
        stats.tests += result.stats.tests;
        stats.triangles += result.stats.triangles;
        result.hit
    }

    fn sweep(
        &mut self,
        skip_support: Option<BodyId3d>,
        at: Vec3,
        delta: Vec3,
        radius: f32,
        filter: Filter,
    ) -> Result<Option<Hit>, Fault> {
        self.sweep_excluding(skip_support.as_slice(), at, delta, radius, filter)
    }

    fn sweep_excluding(
        &mut self,
        excluded: &[BodyId3d],
        at: Vec3,
        delta: Vec3,
        radius: f32,
        filter: Filter,
    ) -> Result<Option<Hit>, Fault> {
        self.reserve_cast()?;
        let length = delta.length_squared().sqrt();
        if !length.is_finite() || (length == 0. && delta != Vec3::ZERO) {
            return Err(Fault::InvalidMotion);
        }
        let h = self.config.half_height;
        let direction = if length == 0. {
            UP
        } else {
            delta * length.recip()
        };
        let ray = Ray3d::new(at + UP * h, direction).map_err(|_| Fault::InvalidMotion)?;
        let result = self
            .queries
            .sweep_upright_excluding(ray, h, radius, length, filter, excluded)?;
        Ok(self.record(result))
    }

    fn cast(&mut self, at: Vec3, delta: Vec3) -> Result<Option<Hit>, Fault> {
        if delta == Vec3::ZERO {
            return Ok(None);
        }
        let hit = self.sweep(None, at, delta, self.radius, self.filter)?;
        if let Some(h) = hit
            && h.penetration > self.config.skin
        {
            return Err(Fault::InitialPenetration(h));
        }
        Ok(hit)
    }

    fn stop_before(&self, delta: Vec3, hit: Hit) -> Vec3 {
        delta * ((hit.distance - self.config.skin).max(0.) / delta.length_squared().sqrt())
    }

    fn finish(&mut self, position: Vec3, support: Option<BodyId3d>, contacts: usize) -> Resolution {
        self.report.support = support;
        Resolution {
            position,
            grounded: support.is_some(),
            contacts,
        }
    }

    fn resolve(&mut self, at: Vec3, wanted: Vec3, grounded: bool) -> Result<Resolution, Fault> {
        let delta = wanted - at;
        if !delta.length_squared().is_finite() {
            return Err(Fault::InvalidMotion);
        }
        if grounded && delta.y <= 0. {
            return self.walk(at, Vec3::new(delta.x, 0., delta.z));
        }
        // В полёте весь отрезок проверяется по диагонали. Раздельные проходы
        // по XZ и Y могли бы пропустить тонкое препятствие посередине прыжка.
        let mut position = at;
        let mut remaining = delta;
        let mut target_y = wanted.y;
        let mut contacts = 0;
        for _ in 0..3 {
            let Some(hit) = self.cast(position, remaining)? else {
                position = position + remaining;
                // После скольжения вдоль стены округление двух отрезков
                // не должно выглядеть для мотора как коррекция высоты.
                position.y = target_y;
                break;
            };
            let travel = self.stop_before(remaining, hit);
            position = position + travel;
            self.waypoint(position)?;
            remaining = remaining - travel;
            contacts += 1;
            if hit.normal.y >= self.min_up && remaining.y <= 0. {
                // Приземление на горизонтальную плоскость гасит только
                // вертикальную скорость. Доходим остаток тика по поверхности.
                let across = Vec3::new(remaining.x, 0., remaining.z);
                if hit.normal.y >= 1. - 1.0e-5 && across != Vec3::ZERO {
                    let mut end = self.walk(position, across)?;
                    end.contacts += contacts;
                    return Ok(end);
                }
                return Ok(self.finish(position, Some(hit.body), contacts));
            }
            if hit.normal.y < -0.001 && remaining.y > 0. {
                self.report.ceiling = Some(hit.body);
                remaining.y = 0.;
                target_y = position.y;
            } else {
                self.report.blocked = Some(hit.body);
                remaining = along_wall(remaining, hit.normal);
                if remaining.y < 0. && hit.normal.y > 0. {
                    // Слишком крутой склон не даёт опоры. Сохраняем падение
                    // вдоль его плоскости, не направляя ввод вверх по склону.
                    let side = Vec3::new(hit.normal.x, 0., hit.normal.z);
                    let width2 = side.length_squared();
                    if width2 > f32::EPSILON {
                        // При малом пороге уклона почти горизонтальная грань
                        // тоже бывает непроходимой. Боковой снос ограничен
                        // оставшейся длиной падения за этот тик.
                        let scale = width2.sqrt() / hit.normal.y;
                        if scale < 1. {
                            remaining.y *= scale;
                            target_y = position.y + remaining.y;
                        }
                        remaining = remaining - side * (remaining.y * hit.normal.y / width2);
                    }
                }
            }
        }
        if delta.y == 0. {
            return self.land(position, self.config.skin * 2., contacts);
        }
        Ok(self.finish(position, None, contacts))
    }

    fn walk(&mut self, mut at: Vec3, across: Vec3) -> Result<Resolution, Fault> {
        let mut contacts = 0;
        if let Some(hit) = self.cast(at, across)? {
            if let Some(end) = self.climb(at, across, hit)? {
                return Ok(end);
            }
            let travel = self.stop_before(across, hit);
            at = at + travel;
            self.waypoint(at)?;
            self.report.blocked = Some(hit.body);
            contacts += 1;
            let slide = along_wall(across - travel, hit.normal);
            at = at
                + if let Some(wall) = self.cast(at, slide)? {
                    contacts += 1;
                    self.stop_before(slide, wall)
                } else {
                    slide
                };
        } else {
            at = at + across;
        }
        self.waypoint(at)?;
        self.land(
            at,
            self.config.snap_distance.max(self.config.skin * 2.),
            contacts,
        )
    }

    fn climb(&mut self, at: Vec3, across: Vec3, block: Hit) -> Result<Option<Resolution>, Fault> {
        let skin = self.config.skin;
        let mut lift = self.config.step_height;
        if block.normal.y >= self.min_up {
            // Сфера встречает даже отвесный бордюр пологой нормалью.
            // Не подменяем малый лимит ступени подъёмом по такой нормали.
            let obstacle = block.position.y - (at.y - self.radius);
            if obstacle > lift && !self.step_edge(block)? {
                return Ok(None);
            }
            // На плоском склоне подъём определяется нормалью и длиной шага.
            let rise = -(across.x * block.normal.x + across.z * block.normal.z) / block.normal.y;
            lift = lift.max(rise + skin);
        }
        if lift <= 0. {
            return Ok(None);
        }
        if let Some(ceiling) = self.cast(at, UP * lift)? {
            self.report.ceiling = Some(ceiling.body);
            lift = (ceiling.distance - skin).max(0.);
        }
        let raised = at + UP * lift;
        if lift <= 0. || self.cast(raised, across)?.is_some() {
            return Ok(None);
        }
        let above = raised + across;
        let Some(floor) = self.cast(above, UP * -(lift + skin))? else {
            return Ok(None);
        };
        let rise = lift - (floor.distance - skin);
        if floor.distance < skin || rise <= 0. || !self.walkable(floor)? {
            return Ok(None);
        }
        // Продолжение наклона на длинном шаге может пройти выше стены
        // за вершиной. Проверяем отрезок до фактической точки опоры.
        let step = self.config.step_height;
        if lift > step {
            let path = across + UP * (rise - step).max(0.);
            if self.cast(at + UP * step, path)?.is_some() {
                return Ok(None);
            }
        }
        if self.path.is_some() {
            // Высота пробы может быть больше самой ступени. Если проход
            // свободен уже на высоте подъёма, верхняя часть пробы фиктивна.
            let mut height = step.min(lift);
            if height > rise && self.cast(at + UP * rise, across)?.is_none() {
                height = rise;
            }
            self.waypoint(at + UP * height)?;
            if height > rise {
                self.waypoint(at + UP * height + across)?;
            }
        }
        self.report.climb = rise;
        Ok(Some(self.finish(
            at + across + UP * rise,
            Some(floor.body),
            2,
        )))
    }

    fn walkable(&mut self, hit: Hit) -> Result<bool, Fault> {
        if hit.normal.y >= self.min_up {
            return Ok(true);
        }
        self.step_edge(hit)
    }

    fn step_edge(&mut self, hit: Hit) -> Result<bool, Fault> {
        if hit.normal.y <= 0. {
            return Ok(false);
        }
        // На ребре ступени нормаль шара указывает вбок даже при плоской
        // верхней грани. Проверяем площадки по обе стороны кромки, чтобы
        // отличить разрешённый перепад от крутого склона или высокой стены.
        let clearance = self.config.skin.min(self.radius * 0.01);
        let margin = clearance * self.min_up;
        let side = Vec3::new(hit.normal.x, 0., hit.normal.z).normalized_or_zero() * margin;
        let start = hit.position + UP * (2. * clearance);
        for (origin, distance) in [
            (start - side, 4. * clearance),
            (start + side, self.config.step_height + 3. * clearance),
        ] {
            self.reserve_cast()?;
            let ray = Ray3d::new(origin, UP * -1.).map_err(|_| Fault::InvalidMotion)?;
            let result = self.queries.raycast(ray, distance, self.filter)?;
            if !self
                .record(result)
                .is_some_and(|h| h.normal.y >= self.min_up)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn land(&mut self, at: Vec3, down: f32, contacts: usize) -> Result<Resolution, Fault> {
        if let Some(hit) = self.cast(at, UP * -down)?
            && self.walkable(hit)?
        {
            let end = at - UP * (hit.distance - self.config.skin).max(0.);
            self.landing = Some(hit);
            return Ok(self.finish(end, Some(hit.body), contacts + 1));
        }
        Ok(self.finish(at, None, contacts))
    }
}

fn along_wall(delta: Vec3, normal: Vec3) -> Vec3 {
    let n = Vec3::new(normal.x, 0., normal.z);
    let len2 = n.length_squared();
    if len2 <= f32::EPSILON {
        return Vec3::new(0., delta.y, 0.);
    }
    delta - n * ((delta.x * n.x + delta.z * n.z) / len2).min(0.)
}
