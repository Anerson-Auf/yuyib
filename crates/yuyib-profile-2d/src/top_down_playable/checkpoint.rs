use super::{
    CastShape2d, CollisionGroups2d, DynamicsFixedStepper2d, Game2dProfile, MAX_TICKS,
    NANOS_PER_SECOND, TopDownPlayable2d, TopDownPlayableError2d as Error, TopDownPose2d,
    WindowEvent,
};

const MAGIC: u32 = u32::from_le_bytes(*b"YTDC");
const VERSION: u32 = 1;
const SIZE: usize = 80;
const WORDS: usize = SIZE / 4;

fn check_values(words: &[u32; WORDS]) -> Result<(), Error> {
    let get = |i: usize| f32::from_bits(words[i]);
    if !(9..14).chain(16..19).all(|i| get(i).is_finite())
        || get(13).abs() > std::f32::consts::PI
        || get(18) <= 0.0
    {
        return Err(Error::InvalidCheckpoint("pose or camera"));
    }
    let phase = get(14);
    if !(0.0..1.0).contains(&phase)
        || (phase * 65536.0).fract() != 0.0
        || u128::from(words[15]) >= NANOS_PER_SECOND
    {
        return Err(Error::InvalidCheckpoint("clock"));
    }
    Ok(())
}

impl TopDownPlayable2d {
    fn header(&self, key: u64, shape: CastShape2d) -> [u32; 7] {
        let (radius, half) = match shape {
            CastShape2d::Circle { radius } => (radius, 0.0),
            CastShape2d::CapsuleY {
                radius,
                half_height,
            } => (radius, half_height),
        };
        let key = key.to_le_bytes();
        [
            MAGIC,
            VERSION,
            u32::from_le_bytes([key[0], key[1], key[2], key[3]]),
            u32::from_le_bytes([key[4], key[5], key[6], key[7]]),
            radius.to_bits(),
            half.to_bits(),
            self.speed.to_bits(),
        ]
    }

    fn flags(&self) -> u32 {
        u32::from(self.rotate_sprite) | (u32::from(self.controls.camera_follow().is_enabled()) << 1)
    }

    /// Сохраняет актёра, камеру и остаток такта в 80 байт YTDC v1.
    /// Приложение задаёт стабильный ключ актёра, этажа и настроек.
    /// Сохраняйте блок вместе с соответствующей версией карты.
    ///
    /// # Errors
    ///
    /// Отказ при несогласованных позициях ECS и Rapier, недопустимой позе,
    /// отсутствии актёра или чужом профиле.
    pub fn save_checkpoint(&self, profile: &Game2dProfile, key: u64) -> Result<[u8; SIZE], Error> {
        let pose = self.pose(profile)?;
        let (center, shape, groups) = self
            .dynamics
            .top_down_state(self.body)
            .map_err(Error::Relocation)?;
        if center.map(f32::to_bits) != pose.position.map(f32::to_bits) {
            return Err(Error::InvalidCheckpoint("body position"));
        }
        let camera = profile.scene().camera();
        let mut words = [0; WORDS];
        words[..7].copy_from_slice(&self.header(key, shape));
        words[7..].copy_from_slice(&[
            groups.memberships,
            groups.filter,
            pose.position[0].to_bits(),
            pose.position[1].to_bits(),
            pose.velocity[0].to_bits(),
            pose.velocity[1].to_bits(),
            pose.rotation_radians.to_bits(),
            self.clock.accumulated_time().to_bits(),
            u32::try_from(self.rounding).map_err(|_| Error::InvalidCheckpoint("clock"))?,
            camera.position[0].to_bits(),
            camera.position[1].to_bits(),
            camera.pixels_per_unit.to_bits(),
            self.flags(),
        ]);
        check_values(&words)?;
        let mut bytes = [0; SIZE];
        for (out, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *out = word.to_le_bytes();
        }
        Ok(bytes)
    }

    /// Восстанавливает актёра после загрузки препятствий. Не продвигает мир.
    /// Ввод и тряска сбрасываются. Центр сглаживания и дробь такта сохраняются.
    ///
    /// # Errors
    ///
    /// Некорректный блок, несовместимый актёр и занятое место оставляют
    /// прежнее состояние без изменений. Действуют ограничения [`Self::relocate`].
    pub fn restore_checkpoint(
        &mut self,
        profile: &mut Game2dProfile,
        key: u64,
        bytes: &[u8],
    ) -> Result<TopDownPose2d, Error> {
        self.check_owner(profile)?;
        let bytes: &[u8; SIZE] = bytes
            .try_into()
            .map_err(|_| Error::InvalidCheckpoint("length"))?;
        let chunks = bytes.as_chunks::<4>().0;
        let words: [u32; WORDS] = std::array::from_fn(|i| u32::from_le_bytes(chunks[i]));
        let (_, shape, _) = self
            .dynamics
            .top_down_state(self.body)
            .map_err(Error::Relocation)?;
        if words[..7] != self.header(key, shape) || words[19] != self.flags() {
            return Err(Error::InvalidCheckpoint("version, key or settings"));
        }
        check_values(&words)?;
        let get = |i: usize| f32::from_bits(words[i]);
        let pose = TopDownPose2d {
            position: [get(9), get(10)],
            velocity: [get(11), get(12)],
            rotation_radians: get(13),
        };
        let mut clock = DynamicsFixedStepper2d::new(1.0, MAX_TICKS)?;
        clock.drain_steps(get(14));
        let mut target = profile
            .world_mut()
            .get_mut::<TopDownPose2d>(self.actor())
            .ok_or(Error::MissingActor(self.actor()))?;
        self.dynamics
            .relocate_kinematic_top_down(
                self.body,
                pose.position,
                CollisionGroups2d::new(words[7], words[8]),
                self.motion,
            )
            .map_err(Error::Relocation)?;
        *target = pose;
        self.clock = clock;
        self.rounding = u128::from(words[15]);
        self.handle_window_event(&WindowEvent::Focused(false));
        self.controls.camera_follow_mut().shake_mut().clear();
        self.sync_sprite(profile, pose);
        let camera = profile.scene_mut().camera_mut();
        camera.position = [get(16), get(17)];
        camera.pixels_per_unit = get(18);
        self.camera_runtime.reset();
        self.camera_runtime.smooth_toward(camera.position, 0.0, 0.0);
        Ok(pose)
    }
}
