//! Профиль движения сверху на фиксированных тактах Rapier.

mod checkpoint;
mod error;
#[cfg(test)]
mod tests;

use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use bevy_ecs::prelude::{Component, Entity, Resource};
use yuyib_game_2d::{Game2dSceneStats, Sprite2d, TileKinematicAabbLimits2d};
use yuyib_physics::{
    BodyId2d, CastShape2d, CollisionGroups2d, DynamicsBackend2d, DynamicsFixedStepper2d,
    DynamicsWorldConfig2d, RapierDynamicsWorld2d, ShapeCastOptions2d, TopDownMove2d,
    TopDownMoveOptions2d,
};
use yuyib_platform::winit::event::WindowEvent;
use yuyib_render::RenderFrame;

use super::{
    CameraFollow2d, CameraFollowRuntime2d, Game2dProfile, PlayableLoop2d, PlayableLoopDesc2d,
};
pub use error::TopDownPlayableError2d;

const MAX_TICKS: u32 = 8;
const NANOS_PER_SECOND: u128 = 1_000_000_000;

/// Параметры нового независимого мира. Оси направлены вправо и вниз.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopDownPlayableDesc2d {
    /// Существующая сущность в ECS профиля. Спрайт необязателен.
    pub actor: Entity,
    /// Центр круга или вертикальной капсулы в мировых единицах.
    pub spawn: [f32; 2],
    /// Размеры в тех же единицах, что и у препятствий.
    pub shape: CastShape2d,
    /// Максимальная скорость в мировых единицах в секунду.
    pub speed: f32,
    /// Группы тела и запроса движения.
    pub groups: CollisionGroups2d,
    /// Скольжение, датчики и суммарные бюджеты одного такта.
    pub motion: TopDownMoveOptions2d,
    /// Следование за действительным перемещением центра.
    pub camera: CameraFollow2d,
    /// Поворачивать графику по ходу движения. Капсула остаётся вертикальной.
    pub rotate_sprite: bool,
}

impl TopDownPlayableDesc2d {
    /// Скорость 6, скольжение и камера включены. Поворот графики по запросу.
    #[must_use]
    pub fn new(actor: Entity, spawn: [f32; 2], shape: CastShape2d) -> Self {
        Self {
            actor,
            spawn,
            shape,
            speed: 6.0,
            groups: CollisionGroups2d::all(),
            motion: TopDownMoveOptions2d::default(),
            camera: CameraFollow2d::new(),
            rotate_sprite: false,
        }
    }

    fn validate(self) -> Result<(), TopDownPlayableError2d> {
        if !self.speed.is_finite() || self.speed < 0.0 {
            return Err(TopDownPlayableError2d::InvalidSpeed);
        }
        let camera = self.camera;
        if !camera
            .offset()
            .into_iter()
            .chain(camera.pan())
            .all(f32::is_finite)
            || !camera.zoom().is_finite()
            || camera.zoom() <= 0.0
            || (camera.base_pixels_per_unit().is_some()
                && camera.effective_pixels_per_unit().is_none())
            || !camera.smoothing().is_finite()
            || camera.smoothing() < 0.0
            || !camera.look_ahead_scale().is_finite()
        {
            return Err(TopDownPlayableError2d::InvalidCamera);
        }
        for (setting, value, max) in [
            (
                "max_iterations",
                self.motion.max_iterations,
                TopDownMoveOptions2d::MAX_ITERATIONS,
            ),
            (
                "max_nodes",
                self.motion.max_nodes,
                ShapeCastOptions2d::MAX_NODES,
            ),
            (
                "max_candidates",
                self.motion.max_candidates,
                ShapeCastOptions2d::MAX_CANDIDATES,
            ),
        ] {
            if !(1..=max).contains(&value) {
                return Err(TopDownPlayableError2d::InvalidBudget {
                    setting,
                    value,
                    max,
                });
            }
        }
        Ok(())
    }
}

/// Снимок последнего завершённого такта в ECS, в координатах карты.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct TopDownPose2d {
    /// Центр тела.
    pub position: [f32; 2],
    /// Фактическое смещение за такт, делённое на длительность такта.
    pub velocity: [f32; 2],
    /// Направление движения по часовой стрелке от +X. Сохраняется при остановке.
    pub rotation_radians: f32,
}

/// Все успешные такты кадра, включая ранние контакты при догоняющем шаге.
#[derive(Debug, Default, PartialEq)]
#[must_use]
pub struct TopDownFrame2d {
    /// От нуля до восьми результатов в порядке выполнения.
    pub ticks: Vec<TopDownMove2d>,
    /// Накопитель выбрал все восемь тактов и сбросил остаток времени.
    pub catch_up_limit_reached: bool,
}

// Два мира ECS могут выдать один и тот же Entity. Анимации принадлежат
// всему профилю, поэтому право продвигать их у одного живого цикла.
#[derive(Resource)]
struct ActiveLoop(Weak<()>);

#[doc = include_str!("top_down_playable.md")]
pub struct TopDownPlayable2d {
    controls: PlayableLoop2d,
    dynamics: RapierDynamicsWorld2d,
    body: BodyId2d,
    clock: DynamicsFixedStepper2d,
    rounding: u128,
    camera_runtime: CameraFollowRuntime2d,
    speed: f32,
    motion: TopDownMoveOptions2d,
    rotate_sprite: bool,
    owner: Arc<()>,
}

impl Game2dProfile {
    /// Создаёт отдельный мир Rapier без гравитации и привязывает его к сущности.
    ///
    /// # Errors
    ///
    /// При занятом профиле, неизвестной сущности или ошибке параметров ECS и камера
    /// не меняются. Пересечение с добавленными стенами проверит первое движение.
    pub fn spawn_top_down(
        &mut self,
        desc: TopDownPlayableDesc2d,
    ) -> Result<TopDownPlayable2d, TopDownPlayableError2d> {
        let actor = desc.actor;
        if self.world().get_entity(actor).is_err() {
            return Err(TopDownPlayableError2d::MissingActor(actor));
        }
        if self
            .world()
            .get_resource::<ActiveLoop>()
            .is_some_and(|active| active.0.strong_count() > 0)
        {
            return Err(TopDownPlayableError2d::AlreadyBound);
        }
        desc.validate()?;
        let mut dynamics = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz())?;
        // Та же проверка размеров и точности координат, что у движущейся формы.
        let _ = dynamics
            .resolve_top_down_motion(
                desc.spawn,
                desc.shape,
                [0.0; 2],
                desc.groups,
                None,
                desc.motion,
            )
            .map_err(TopDownPlayableError2d::InvalidSpawn)?;
        let body = match desc.shape {
            CastShape2d::Circle { radius } => {
                dynamics.insert_kinematic_position_ball(desc.spawn, radius)?
            }
            CastShape2d::CapsuleY {
                half_height,
                radius,
            } => dynamics.insert_kinematic_position_capsule(desc.spawn, half_height, radius)?,
        };
        dynamics.set_collision_groups(body, desc.groups)?;
        let mut playable = TopDownPlayable2d {
            controls: PlayableLoop2d::new(PlayableLoopDesc2d {
                actor,
                tile_limits: TileKinematicAabbLimits2d::default(),
                max_delta: Duration::ZERO,
                camera: desc.camera,
            }),
            dynamics,
            body,
            clock: DynamicsFixedStepper2d::new(1.0, MAX_TICKS)?,
            rounding: NANOS_PER_SECOND / 2,
            camera_runtime: CameraFollowRuntime2d::new(),
            speed: desc.speed,
            motion: desc.motion,
            rotate_sprite: desc.rotate_sprite,
            owner: Arc::new(()),
        };
        let pose = TopDownPose2d {
            position: desc.spawn,
            velocity: [0.0; 2],
            rotation_radians: 0.0,
        };
        self.world_mut()
            .insert_resource(ActiveLoop(Arc::downgrade(&playable.owner)));
        self.world_mut().entity_mut(actor).insert(pose);
        playable.sync_view(self, pose, 0.0);
        Ok(playable)
    }
}

impl TopDownPlayable2d {
    /// Сущность с компонентом [`TopDownPose2d`].
    #[must_use]
    pub const fn actor(&self) -> Entity {
        self.controls.actor()
    }

    /// Идентификатор тела только для этого мира.
    #[must_use]
    pub const fn body(&self) -> BodyId2d {
        self.body
    }

    /// Мир для запросов без продвижения времени.
    #[must_use]
    pub const fn dynamics(&self) -> &RapierDynamicsWorld2d {
        &self.dynamics
    }

    /// Доступ к препятствиям и другим телам между кадрами. Временем и телом
    /// актёра управляет только [`Self::step`].
    pub const fn dynamics_mut(&mut self) -> &mut RapierDynamicsWorld2d {
        &mut self.dynamics
    }

    /// Переносит ввод WASD и стрелок. Потеря фокуса сбрасывает также внешний ввод.
    pub fn handle_window_event(&mut self, event: &WindowEvent) {
        self.controls.handle_window_event(event);
        if matches!(event, WindowEvent::Focused(false)) {
            self.clear_external_move_axis();
        }
    }

    /// Задаёт оси стика. Каждая ограничена диапазоном от -1 до 1.
    ///
    /// # Errors
    ///
    /// Неконечный ввод отклоняется с сохранением прежних осей.
    pub fn set_external_move_axis(&mut self, axis: [f32; 2]) -> Result<(), TopDownPlayableError2d> {
        if !axis.into_iter().all(f32::is_finite) {
            return Err(TopDownPlayableError2d::InvalidAxis);
        }
        self.controls.set_external_move_axis(axis);
        Ok(())
    }

    /// Оставляет только клавиатурный ввод.
    pub fn clear_external_move_axis(&mut self) {
        self.controls.clear_external_move_axis();
    }

    fn check_owner(&self, profile: &Game2dProfile) -> Result<(), TopDownPlayableError2d> {
        if !profile
            .world()
            .get_resource::<ActiveLoop>()
            .is_some_and(|active| std::ptr::eq(active.0.as_ptr(), Arc::as_ptr(&self.owner)))
        {
            return Err(TopDownPlayableError2d::WrongProfile);
        }
        Ok(())
    }

    /// Последняя поза именно этого цикла.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку для чужого профиля, удалённой сущности или компонента.
    pub fn pose(&self, profile: &Game2dProfile) -> Result<TopDownPose2d, TopDownPlayableError2d> {
        self.check_owner(profile)?;
        profile
            .world()
            .get::<TopDownPose2d>(self.actor())
            .copied()
            .ok_or(TopDownPlayableError2d::MissingActor(self.actor()))
    }

    /// Переносит существующее тело в свободную точку выбранной группы.
    /// Сразу обновляет позу, спрайт и включённую камеру без шага симуляции.
    /// Сохраняет угол и удерживаемый ввод, сбрасывает скорость и остаток такта.
    /// Видимость слоёв определяет вызывающий код после успешного переноса.
    ///
    /// # Errors
    ///
    /// Чужой профиль, отсутствие актёра или его позы, занятая точка и ошибки
    /// [`RapierDynamicsWorld2d::relocate_kinematic_top_down`] не меняют состояние.
    pub fn relocate(
        &mut self,
        profile: &mut Game2dProfile,
        destination: [f32; 2],
        groups: CollisionGroups2d,
    ) -> Result<TopDownPose2d, TopDownPlayableError2d> {
        self.check_owner(profile)?;
        let clock = DynamicsFixedStepper2d::new(1.0, MAX_TICKS)?;
        let pose = {
            let mut target = profile
                .world_mut()
                .get_mut::<TopDownPose2d>(self.actor())
                .ok_or(TopDownPlayableError2d::MissingActor(self.actor()))?;
            self.dynamics
                .relocate_kinematic_top_down(self.body, destination, groups, self.motion)
                .map_err(TopDownPlayableError2d::Relocation)?;
            target.position = destination;
            target.velocity = [0.0; 2];
            *target
        };
        self.clock = clock;
        self.rounding = NANOS_PER_SECOND / 2;
        self.camera_runtime.reset();
        self.sync_view(profile, pose, 0.0);
        Ok(pose)
    }

    /// Выполняет до восьми тактов по 1/60 секунды с одним снимком ввода.
    ///
    /// # Errors
    ///
    /// Ошибка привязки не расходует время. При отказе движения возвращает
    /// завершённые такты. Неисполненные целые такты кадра отбрасываются.
    pub fn step(
        &mut self,
        profile: &mut Game2dProfile,
        frame_delta: Duration,
    ) -> Result<TopDownFrame2d, TopDownPlayableError2d> {
        let mut pose = self.pose(profile)?;
        let dt = DynamicsWorldConfig2d::top_down_60hz().default_dt;
        let count = self.drain_ticks(frame_delta);
        let mut frame = TopDownFrame2d {
            ticks: Vec::with_capacity(count as usize),
            catch_up_limit_reached: count == MAX_TICKS,
        };
        let axis = self.controls.movement().axis();
        let stride = self.speed * dt / axis.x.hypot(axis.y).max(1.0);
        let delta = [axis.x * stride, axis.y * stride];
        for _ in 0..count {
            let motion = match self
                .dynamics
                .move_kinematic_top_down(self.body, delta, self.motion)
            {
                Ok(motion) => motion,
                Err(source) => {
                    return Err(TopDownPlayableError2d::Motion {
                        source,
                        completed: frame,
                    });
                }
            };
            self.dynamics.step(Some(dt))?;
            let [x, y] = motion.translation;
            pose.position = motion.position;
            pose.velocity = [x / dt, y / dt];
            if x != 0.0 || y != 0.0 {
                pose.rotation_radians = y.atan2(x);
            }
            *profile
                .world_mut()
                .get_mut::<TopDownPose2d>(self.actor())
                .ok_or(TopDownPlayableError2d::MissingActor(self.actor()))? = pose;
            profile.step_animations(Duration::from_secs_f32(dt));
            self.sync_view(profile, pose, dt);
            frame.ticks.push(motion);
        }
        Ok(frame)
    }

    // Считаем время в тактах, чтобы f32 точно складывал целые и дробные
    // части даже при догоняющем шаге. При 60 Гц один квант равен 254 нс.
    fn drain_ticks(&mut self, elapsed: Duration) -> u32 {
        const UNITS: u128 = 1 << 16;
        const RATE: u128 = 60 * UNITS;

        let scaled = elapsed.as_nanos() * RATE + self.rounding;
        let remainder = scaled % NANOS_PER_SECOND;
        let units = (scaled / NANOS_PER_SECOND).min(u128::from(MAX_TICKS) * UNITS);
        #[expect(
            clippy::cast_precision_loss,
            reason = "Both integers fit in 20 significant bits"
        )]
        let ticks = units as f32 / UNITS as f32;
        let count = self.clock.drain_steps(ticks);
        if count == MAX_TICKS {
            self.rounding = NANOS_PER_SECOND / 2;
        } else if !units.is_multiple_of(UNITS / 2) || remainder.abs_diff(self.rounding) >= RATE {
            // Две округлённые метки времени дают ошибку меньше наносекунды.
            // У кратных половине такта (в том числе 30/60/120 fps) её не копим.
            self.rounding = remainder;
        }
        count
    }

    fn sync_view(&mut self, profile: &mut Game2dProfile, pose: TopDownPose2d, dt: f32) {
        self.sync_sprite(profile, pose);
        let camera = self.controls.camera_follow_mut();
        let _ = camera.tick(dt);
        camera.apply_cinematic(
            &mut self.camera_runtime,
            profile.scene_mut().camera_mut(),
            pose.position,
            pose.velocity,
            dt,
            None,
        );
    }

    fn sync_sprite(&self, profile: &mut Game2dProfile, pose: TopDownPose2d) {
        if let Some(mut sprite) = profile.world_mut().get_mut::<Sprite2d>(self.actor()) {
            sprite.position = pose.position;
            if self.rotate_sprite {
                sprite.rotation_radians = pose.rotation_radians;
            }
        }
    }

    /// Отрисовывает снимок. Ограничение по размеру цели действует только на этот
    /// вызов и не меняет сглаживание, часы, физику или анимации.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку привязки или отрисовки профиля.
    pub fn render(
        &self,
        profile: &mut Game2dProfile,
        frame: &mut RenderFrame<'_>,
    ) -> Result<Game2dSceneStats, TopDownPlayableError2d> {
        self.pose(profile)?;
        let follow = self.controls.camera_follow();
        let camera = *profile.scene_mut().camera_mut();
        if let Some(bounds) = follow.bounds().filter(|_| follow.is_enabled()) {
            CameraFollow2d::new()
                .with_bounds(bounds)
                .apply_with_surface(
                    profile.scene_mut().camera_mut(),
                    camera.position,
                    frame.draw_size(),
                );
        }
        let result = profile.render(frame);
        *profile.scene_mut().camera_mut() = camera;
        result.map_err(TopDownPlayableError2d::Render)
    }
}
