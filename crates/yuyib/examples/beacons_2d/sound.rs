//! The island owns one mixer. UI clicks continue while world voices are paused.
use super::{
    Game, Result,
    effects::Effects,
    model::Status,
    terrain::{Cell, DRAWBRIDGE, LIGHTS, center},
};
use yuyib::audio::{
    AudioEngine, AudioListener, AudioMixer, AudioVoice, MASTER_BUS, MixError, MixerLimits,
    PreparedAudio, SpatialSource, VoiceOptions,
};

const ISLAND: &str = "island";
const PANEL: &str = "hud";
const LIMITS: MixerLimits = MixerLimits {
    max_buses: 2,
    max_voices: 8,
    max_source_frames: 96_000,
    max_active_frames: 768_000,
};

pub(super) struct Sound {
    _output: Option<AudioEngine>,
    mixer: AudioMixer,
    effects: Effects,
    bridge: Option<AudioVoice>,
    status: Status,
    steps: usize,
}

impl Sound {
    pub fn open(game: &Game) -> Result<Self> {
        let engine = AudioEngine::open_default_with_limits(LIMITS)?;
        let mut sound = Self::attach(engine.mixer(), game)?;
        sound._output = Some(engine);
        Ok(sound)
    }

    fn attach(mixer: &AudioMixer, game: &Game) -> Result<Self> {
        let effects = Effects::new(mixer)?;
        mixer.add_bus(ISLAND)?;
        mixer.add_bus(PANEL)?;
        mixer.set_volume(MASTER_BUS, 0.44)?;
        mixer.set_listener(listener(game)?)?;
        mixer.set_bus_paused(ISLAND, game.status.paused)?;
        Ok(Self {
            _output: None,
            mixer: mixer.clone(),
            effects,
            bridge: None,
            status: game.status,
            steps: game.steps,
        })
    }

    fn play(
        &self,
        effect: &PreparedAudio,
        bus: &str,
        at: Option<Cell>,
    ) -> Result<Option<AudioVoice>> {
        // All voices are submitted here on one thread. Keep one slot free
        // for the HUD even if the remaining island voices become paused.
        if bus == ISLAND && self.mixer.stats()?.active_voices >= LIMITS.max_voices - 1 {
            return Ok(None);
        }
        let spatial = at
            .map(|p| SpatialSource::new_2d(center(p), 2., 36.))
            .transpose()?;
        match self.mixer.play(
            effect,
            VoiceOptions {
                bus,
                spatial,
                ..Default::default()
            },
        ) {
            Ok(voice) => Ok(Some(voice)),
            Err(MixError::VoiceLimit(_) | MixError::ActiveFrameLimit(_)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn update(&mut self, game: &Game, loaded: bool) -> Result<()> {
        let current = game.status;
        let old = std::mem::replace(&mut self.status, current);
        let steps = std::mem::replace(&mut self.steps, game.steps);
        let reset = loaded || steps > game.steps || (old.won() && !current.won());
        if reset {
            // Never play events from a timeline that the player just replaced.
            self.mixer.stop_all()?;
        }
        if reset || current.paused != old.paused {
            self.mixer.set_bus_paused(ISLAND, current.paused)?;
        }
        if reset || game.steps != steps {
            self.mixer.set_listener(listener(game)?)?;
        }
        if reset
            || current.paused != old.paused
            || (current.feedback.is_some() && current.feedback != old.feedback)
            || (steps == game.steps && current.target != old.target && current.raised == old.raised)
        {
            self.play(&self.effects.click, PANEL, None)?;
        }
        if reset || current.paused {
            return Ok(());
        }
        if current.raised != old.raised && self.bridge.as_ref().is_none_or(AudioVoice::is_finished)
        {
            self.bridge = self.play(&self.effects.bridge, ISLAND, Some(DRAWBRIDGE))?;
        }
        if game.steps != steps {
            // A long frame can cover several tiles. Do not stack their sounds.
            self.play(&self.effects.step, ISLAND, None)?;
            for (i, p) in LIGHTS.into_iter().enumerate() {
                if current.lit[i] && !old.lit[i] {
                    self.play(&self.effects.beacon, ISLAND, Some(p))?;
                }
            }
        }
        Ok(())
    }
}

fn listener(game: &Game) -> std::result::Result<AudioListener, MixError> {
    AudioListener::new_2d(center(game.route.cell()), [1., 0.])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, hud, model::STEP};
    use std::time::Duration;
    use yuyib::{audio::MixerOutput, ui_render::UiImages};

    fn setup() -> (Game, Sound, MixerOutput) {
        let game = Game::new(hud::viewport(hud::SIZE), UiImages::default()).unwrap();
        let (mixer, output) = AudioMixer::headless(24_000, LIMITS).unwrap();
        let sound = Sound::attach(&mixer, &game).unwrap();
        (game, sound, output)
    }

    fn render(output: &mut MixerOutput) -> [f32; 2] {
        let mut pcm = [[0.; 2]; 1024];
        output.render_into(&mut pcm).unwrap();
        pcm.into_iter()
            .fold([0.; 2], |[l, r], [a, b]| [l + a.abs(), r + b.abs()])
    }

    #[test]
    fn hud_clicks_carry_over_a_frozen_positional_bridge_and_resume_once() {
        let (mut game, mut sound, mut out) = setup();
        game.command(Command::Bridge);
        sound.update(&game, false).unwrap();
        let [left, right] = render(&mut out);
        assert!(right > left && right > 0.);
        game.command(Command::Pause);
        sound.update(&game, false).unwrap();
        let click = render(&mut out);
        assert!(click[0] > 0. && click[0] == click[1]);
        for _ in 0..10 {
            sound.update(&game, false).unwrap();
            assert_eq!(render(&mut out), [0.; 2]);
        }
        assert_eq!(sound.mixer.stats().unwrap().active_voices, 1);
        game.command(Command::Pause);
        sound.update(&game, false).unwrap();
        let [l, r] = render(&mut out);
        assert!(r > l);
        for _ in 0..10 {
            render(&mut out);
        }
        assert_eq!(sound.mixer.stats().unwrap().active_voices, 0);
        assert_eq!(sound.mixer.stats().unwrap().clipped_samples, 0);
    }

    #[test]
    fn a_burst_of_edits_cannot_starve_the_pause_menu_or_queue_a_delayed_bridge() {
        let (mut game, mut sound, mut out) = setup();
        for _ in 0..16 {
            game.command(Command::Bridge);
            sound.update(&game, false).unwrap();
        }
        assert_eq!(sound.mixer.stats().unwrap().active_voices, 1);
        for _ in 0..16 {
            sound.play(&sound.effects.step, ISLAND, None).unwrap();
        }
        assert_eq!(
            sound.mixer.stats().unwrap().active_voices,
            LIMITS.max_voices - 1
        );
        game.command(Command::Pause);
        sound.update(&game, false).unwrap();
        let [l, r] = render(&mut out);
        assert!(l > 0. && l == r);
        assert_eq!(render(&mut out), [0.; 2]);

        let (mut game, mut sound, mut out) = setup();
        game.command(Command::Bridge);
        game.command(Command::Pause);
        sound.update(&game, false).unwrap();
        render(&mut out);
        assert_eq!(sound.mixer.stats().unwrap().active_voices, 0);
        game.command(Command::Pause);
        sound.update(&game, false).unwrap();
        render(&mut out);
        assert_eq!(render(&mut out), [0.; 2]);
    }

    #[test]
    fn restoring_a_trip_never_replays_past_steps_or_lights() {
        let (mut game, mut sound, mut out) = setup();
        let initial = game.checkpoint().unwrap();
        game.command(Command::Visit(0));
        game.tick(Duration::ZERO).unwrap();
        sound.update(&game, false).unwrap();
        render(&mut out);
        let n = game.route.remaining().len();
        for _ in 0..n {
            game.tick(STEP).unwrap();
        }
        assert!(game.status.lit[0]);
        sound.update(&game, false).unwrap();
        assert_eq!(sound.mixer.stats().unwrap().active_voices, 2);
        game.restore(&initial).unwrap();
        sound.update(&game, true).unwrap();
        assert_eq!(sound.mixer.stats().unwrap().active_voices, 1);
        let [l, r] = render(&mut out);
        assert_eq!(l, r);
        assert!(l > 0.);
        sound.update(&game, false).unwrap();
        assert_eq!(render(&mut out), [0.; 2]);
        assert_eq!(sound.mixer.stats().unwrap().active_voices, 0);
    }
}
