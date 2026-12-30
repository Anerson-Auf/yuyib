use super::{
    CharacterInput3d, Fault, RapierCharacter3d, RapierContactConfig3d, RapierContinuousStep3d,
    RapierDynamicsWorld3d,
};
use yuyib_physics::{
    Vec2,
    queries3d::{MotionHit3d, MotionTick3d},
};

/// Итог одного фиксированного тика с несколькими шагами физики.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RapierCcdTick3d {
    steps: Vec<RapierContinuousStep3d>,
    spent: f32,
}

impl RapierCcdTick3d {
    /// События, опоры и импульсы в порядке шагов. Время внутри отчёта локальное.
    #[must_use]
    pub fn steps(&self) -> &[RapierContinuousStep3d] {
        &self.steps
    }

    /// Контакты по порядку, включая повторные встречи с одним телом.
    /// Доля отсчитывается от начала всего тика. Конечная поза относится к шагу встречи.
    pub fn impacts(&self) -> impl Iterator<Item = MotionHit3d> + '_ {
        let n = f32::from(u8::try_from(self.steps.len()).unwrap_or(1));
        (0u8..).zip(&self.steps).flat_map(move |(i, step)| {
            step.impacts.iter().copied().map(move |mut hit| {
                hit.fraction = (f32::from(i) + hit.fraction) / n;
                hit
            })
        })
    }

    /// Сумма модулей импульсов за весь тик, в Н с.
    #[must_use]
    pub fn total_impulse(&self) -> f32 {
        self.spent
    }
}

impl RapierCharacter3d {
    /// Один вызов продвигает мир и персонажа на целый фиксированный тик.
    /// Для нескольких персонажей используйте [`Self::step_ccd_batch`].
    ///
    /// # Errors
    ///
    /// При отказе даже последнего шага сохраняет мир, цели и персонажа.
    pub fn step_ccd_tick(
        &mut self,
        input: CharacterInput3d,
        world: &mut RapierDynamicsWorld3d,
        tick: MotionTick3d<'_>,
        options: RapierContactConfig3d,
    ) -> Result<RapierCcdTick3d, Fault> {
        Self::step_ccd_batch(std::slice::from_mut(self), &[input], world, tick, options)?
            .pop()
            .ok_or(Fault::InvalidMotion)
    }

    /// Общий тик для 1..=256 персонажей в порядке входного среза.
    /// Прыжок читается один раз. После удара горизонтальная скорость сохраняется
    /// до следующего тика управления. Лимит импульса общий для шагов одного персонажа.
    ///
    /// # Errors
    ///
    /// Проверяет длины, время, траектории и бюджеты. Ошибка любого персонажа
    /// оставляет всю группу и мир в исходном состоянии.
    pub fn step_ccd_batch(
        actors: &mut [Self],
        inputs: &[CharacterInput3d],
        world: &mut RapierDynamicsWorld3d,
        mut tick: MotionTick3d<'_>,
        options: RapierContactConfig3d,
    ) -> Result<Vec<RapierCcdTick3d>, Fault> {
        options.validate()?;
        if !(1..=256).contains(&actors.len()) || inputs.len() != actors.len() {
            return Err(Fault::InvalidConfig("actors"));
        }
        let seconds = actors[0].controller.config().fixed_delta_seconds;
        if actors
            .iter()
            .any(|a| a.controller.config().fixed_delta_seconds.to_bits() != seconds.to_bits())
        {
            return Err(Fault::InvalidConfig("fixed_delta_seconds"));
        }
        tick.limits.colliders = tick.limits.colliders.min(options.impulse.limits.colliders);
        let mut next = actors.to_vec();
        let mut reports = vec![RapierCcdTick3d::default(); actors.len()];
        world.step_motion_tick(seconds, tick, |i, frame| -> Result<(), Fault> {
            for ((actor, report), &command) in next.iter_mut().zip(&mut reports).zip(inputs) {
                let mut config = actor.controller.config();
                config.fixed_delta_seconds = frame.seconds();
                let input = if i == 0 {
                    command
                } else {
                    let v = actor.controller.velocity();
                    let speed = v.x.hypot(v.z);
                    if !speed.is_finite() {
                        return Err(Fault::InvalidMotion);
                    }
                    config.move_speed = config.move_speed.max(speed);
                    let scale = config.move_speed.max(f32::EPSILON);
                    CharacterInput3d::new(Vec2::new(v.x / scale, v.z / scale), false)
                        .map_err(|_| Fault::InvalidMotion)?
                };
                actor.controller.set_config(config)?;
                let result = actor.step_continuous(input, frame, options)?;
                report.spent += result.result.total_impulse();
                if report.spent > options.impulse.max_impulse {
                    return Err(Fault::ImpulseLimit {
                        required: report.spent,
                        limit: options.impulse.max_impulse,
                    });
                }
                report.steps.push(result);
            }
            if i + 1 == tick.substeps {
                for (after, before) in next.iter_mut().zip(actors.iter()) {
                    after.controller.set_config(before.controller.config())?;
                }
            }
            Ok(())
        })?;
        actors.clone_from_slice(&next);
        Ok(reports)
    }
}
