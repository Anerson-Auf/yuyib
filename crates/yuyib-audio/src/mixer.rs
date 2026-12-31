use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicU64, Ordering},
};

use crate::{AudioListener, MixError, PreparedAudio, SpatialSource, buffer::check_rate};

/// Every bus feeds master. Voices can also route directly to it.
pub const MASTER_BUS: &str = "master";
/// Maximum number of UTF-8 bytes per bus name.
pub const MAX_BUS_NAME_BYTES: usize = 64;
/// Maximum output frames per [`MixerOutput::render_into`] call.
pub const MAX_BLOCK_FRAMES: usize = 4096;

/// Bounds for prepared voices. Frame counts include both stereo channels.
/// Each voice is charged its full source length, even for shared PCM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MixerLimits {
    /// Named buses in addition to master, 1..=64.
    pub max_buses: usize,
    /// Simultaneous voices, 1..=256.
    pub max_voices: usize,
    /// Frames per source, 1..=4,194,304 and no more than max_active_frames.
    pub max_source_frames: usize,
    /// Frames across all active voices, 1..=16,777,216.
    pub max_active_frames: usize,
}

impl Default for MixerLimits {
    fn default() -> Self {
        Self {
            max_buses: 16,
            max_voices: 64,
            max_source_frames: 480_000,
            max_active_frames: 4_194_304,
        }
    }
}

impl MixerLimits {
    /// Validates all budgets before allocation or device initialization.
    pub fn validate(self) -> Result<(), MixError> {
        for (field, actual, maximum) in [
            ("max_buses", self.max_buses, 64),
            ("max_voices", self.max_voices, 256),
            ("max_active_frames", self.max_active_frames, 16_777_216),
            (
                "max_source_frames",
                self.max_source_frames,
                4_194_304.min(self.max_active_frames),
            ),
        ] {
            if actual == 0 || actual > maximum {
                return Err(MixError::InvalidLimit {
                    field,
                    actual,
                    maximum,
                });
            }
        }
        Ok(())
    }
}

/// Initial routing and gain, applied before the first frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceOptions<'a> {
    /// Master or an existing named bus.
    pub bus: &'a str,
    /// Linear volume from zero to four.
    pub volume: f32,
    /// A point source mixes stereo to mono before panning.
    /// Without a point source the original channel separation is preserved.
    pub spatial: Option<SpatialSource>,
}

impl Default for VoiceOptions<'_> {
    fn default() -> Self {
        Self {
            bus: MASTER_BUS,
            volume: 1.0,
            spatial: None,
        }
    }
}

/// Current resource use and cumulative output counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MixerStats {
    /// Playing and paused voices.
    pub active_voices: usize,
    /// Full source lengths charged to active voices.
    pub active_frames: usize,
    /// Individual output samples limited after master gain.
    pub clipped_samples: u64,
    /// Device blocks replaced by silence when control state was unavailable.
    pub missed_blocks: u64,
}

#[derive(Clone, Copy)]
struct Level {
    volume: f32,
    muted: bool,
}

impl Level {
    fn gain(self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }
}

fn check_volume(volume: f32) -> Result<(), MixError> {
    if !(0.0..=4.0).contains(&volume) {
        return Err(MixError::InvalidVolume(volume));
    }
    Ok(())
}

struct Bus {
    name: Box<str>,
    level: Level,
    paused: bool,
}

impl Bus {
    fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            level: Level {
                volume: 1.0,
                muted: false,
            },
            paused: false,
        }
    }
}

struct Voice {
    id: u64,
    audio: PreparedAudio,
    cursor: usize,
    bus: usize,
    level: Level,
    paused: bool,
    spatial: Option<SpatialSource>,
    pan: Option<[f32; 2]>,
}

impl Voice {
    fn active(&self) -> bool {
        self.cursor < self.audio.frame_count()
    }

    fn mix(&mut self, out: &mut [[f32; 2]], bus_gain: f32) {
        if self.paused || !self.active() {
            return;
        }
        let count = out.len().min(self.audio.frame_count() - self.cursor);
        let input = &self.audio.frames[self.cursor..self.cursor + count];
        self.cursor += count;
        let gain = bus_gain * self.level.gain();
        if gain == 0.0 {
            return;
        }
        if let Some([l, r]) = self.pan {
            if l == 0.0 && r == 0.0 {
                return;
            }
            let left = 0.5 * l * gain;
            let right = 0.5 * r * gain;
            for (dst, src) in out.iter_mut().zip(input) {
                let sum = src[0] + src[1];
                dst[0] += sum * left;
                dst[1] += sum * right;
            }
        } else {
            for (dst, src) in out.iter_mut().zip(input) {
                dst[0] += src[0] * gain;
                dst[1] += src[1] * gain;
            }
        }
    }
}

struct State {
    buses: Vec<Bus>,
    voices: Vec<Voice>,
    next_id: u64,
    listener: AudioListener,
}

impl State {
    fn bus(&self, name: &str) -> Result<usize, MixError> {
        if name.is_empty()
            || name.len() > MAX_BUS_NAME_BYTES
            || name.trim() != name
            || name.chars().any(char::is_control)
        {
            return Err(MixError::InvalidBusName);
        }
        self.buses
            .iter()
            .position(|bus| bus.name.as_ref() == name)
            .ok_or(MixError::UnknownBus)
    }

    fn voice(&mut self, id: u64) -> Result<&mut Voice, MixError> {
        self.voices
            .iter_mut()
            .find(|v| v.id == id && v.active())
            .ok_or(MixError::InactiveVoice)
    }

    fn mix(&mut self, out: &mut [[f32; 2]]) -> f32 {
        out.fill([0.0; 2]);
        let master = self.buses[0].level.gain();
        if self.buses[0].paused {
            // The output still applies master gain to independent streaming players.
            return master;
        }
        for voice in &mut self.voices {
            let bus = &self.buses[voice.bus];
            if bus.paused {
                continue;
            }
            let gain = if master == 0.0 {
                0.0
            } else if voice.bus == 0 {
                1.0
            } else {
                bus.level.gain()
            };
            voice.mix(out, gain);
        }
        master
    }
}

struct Shared {
    state: Mutex<State>,
    clipped: AtomicU64,
    missed: AtomicU64,
}

/// Cloneable controller for a single output. Clones do not keep that output
/// alive. Use [`crate::AudioEngine::mixer`] for playback on the default device.
#[derive(Clone)]
pub struct AudioMixer {
    shared: Weak<Shared>,
    limits: MixerLimits,
    rate: u32,
}

/// Unique consumer of a bounded mixer. Dropping it invalidates its controls.
pub struct MixerOutput {
    shared: Arc<Shared>,
}

impl AudioMixer {
    /// Creates a stereo mixer without touching an audio device.
    pub fn headless(rate: u32, limits: MixerLimits) -> Result<(Self, MixerOutput), MixError> {
        check_rate(rate)?;
        limits.validate()?;
        let mut buses = Vec::with_capacity(limits.max_buses + 1);
        buses.push(Bus::new(MASTER_BUS));
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                buses,
                voices: Vec::with_capacity(limits.max_voices),
                next_id: 0,
                listener: AudioListener::default(),
            }),
            clipped: AtomicU64::new(0),
            missed: AtomicU64::new(0),
        });
        let mixer = Self {
            shared: Arc::downgrade(&shared),
            rate,
            limits,
        };
        Ok((mixer, MixerOutput { shared }))
    }

    fn state<T>(
        &self,
        action: impl FnOnce(&mut State) -> Result<T, MixError>,
    ) -> Result<T, MixError> {
        let shared = self.shared.upgrade().ok_or(MixError::OutputClosed)?;
        let mut state = shared.state.lock().map_err(|_| MixError::StatePoisoned)?;
        action(&mut state)
    }

    /// Output sample rate in Hz.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Budgets used by preparation and playback.
    #[must_use]
    pub fn limits(&self) -> MixerLimits {
        self.limits
    }

    /// Adds a case-sensitive bus with unity gain, unmuted and unpaused.
    pub fn add_bus(&self, name: &str) -> Result<(), MixError> {
        self.state(|s| {
            match s.bus(name) {
                Ok(_) => return Err(MixError::DuplicateBus),
                Err(MixError::UnknownBus) => {}
                Err(error) => return Err(error),
            }
            if s.buses.len() > self.limits.max_buses {
                return Err(MixError::BusLimit(self.limits.max_buses));
            }
            s.buses.push(Bus::new(name));
            Ok(())
        })
    }

    /// Sets the linear gain of a named bus or [`MASTER_BUS`] in 0..=4.
    pub fn set_volume(&self, bus: &str, volume: f32) -> Result<(), MixError> {
        check_volume(volume)?;
        self.state(|s| {
            let index = s.bus(bus)?;
            s.buses[index].level.volume = volume;
            Ok(())
        })
    }

    /// Mutes a bus or master without changing its volume or pausing voices.
    pub fn set_muted(&self, bus: &str, muted: bool) -> Result<(), MixError> {
        self.state(|s| {
            let index = s.bus(bus)?;
            s.buses[index].level.muted = muted;
            Ok(())
        })
    }

    /// Sets the pause state of a bus starting with the next mix block.
    /// While paused, prepared voices on the bus stay silent and keep their cursors.
    /// New and rerouted voices follow their current bus. [`MASTER_BUS`] covers
    /// all prepared voices, including those routed directly to master.
    ///
    /// Each cursor resumes at its saved position once the voice, its bus and
    /// master are all unpaused. Volume, mute and [`AudioVoice::set_paused`]
    /// settings are preserved. Paused voices still count against mixer limits.
    ///
    /// Streaming `rodio::Player` playback follows master volume and mute but
    /// continues during a bus pause, even on [`MASTER_BUS`].
    /// Use [`crate::AudioPlaybackHandle::pause`] to pause a stream.
    ///
    /// # Errors
    ///
    /// Returns [`MixError::InvalidBusName`] or [`MixError::UnknownBus`] for
    /// invalid routing, or the control error if the output is unavailable.
    pub fn set_bus_paused(&self, bus: &str, paused: bool) -> Result<(), MixError> {
        self.state(|s| {
            let index = s.bus(bus)?;
            s.buses[index].paused = paused;
            Ok(())
        })
    }

    /// Recomputes spatial gains for all voices without rewinding playback.
    pub fn set_listener(&self, listener: AudioListener) -> Result<(), MixError> {
        self.state(|s| {
            if listener == s.listener {
                return Ok(());
            }
            s.listener = listener;
            for voice in &mut s.voices {
                if voice.active() {
                    voice.pan = voice.spatial.map(|src| src.gains(listener));
                }
            }
            Ok(())
        })
    }

    /// Starts a finite voice. Dropping the returned control leaves it playing.
    pub fn play(
        &self,
        audio: &PreparedAudio,
        options: VoiceOptions<'_>,
    ) -> Result<AudioVoice, MixError> {
        check_volume(options.volume)?;
        self.check_length(audio.frame_count())?;
        if audio.sample_rate() != self.rate {
            return Err(MixError::RateMismatch {
                expected: self.rate,
                actual: audio.sample_rate(),
            });
        }
        self.state(|s| {
            let bus = s.bus(options.bus)?;
            // Retire finished buffers here so the device never frees the last PCM reference.
            s.voices.retain(Voice::active);
            if s.voices.len() >= self.limits.max_voices {
                return Err(MixError::VoiceLimit(self.limits.max_voices));
            }
            let active: usize = s.voices.iter().map(|v| v.audio.frame_count()).sum();
            if active + audio.frame_count() > self.limits.max_active_frames {
                return Err(MixError::ActiveFrameLimit(self.limits.max_active_frames));
            }
            let id = s.next_id.checked_add(1).ok_or(MixError::VoiceIdExhausted)?;
            s.next_id = id;
            s.voices.push(Voice {
                id,
                audio: audio.clone(),
                cursor: 0,
                bus,
                level: Level {
                    volume: options.volume,
                    muted: false,
                },
                paused: false,
                spatial: options.spatial,
                pan: options.spatial.map(|src| src.gains(s.listener)),
            });
            Ok(AudioVoice {
                mixer: self.clone(),
                id,
            })
        })
    }

    /// Stops all prepared voices and releases retained sample references.
    pub fn stop_all(&self) -> Result<(), MixError> {
        self.state(|s| {
            s.voices.clear();
            Ok(())
        })
    }

    /// Reports prepared voice use and cumulative output counters.
    pub fn stats(&self) -> Result<MixerStats, MixError> {
        let shared = self.shared.upgrade().ok_or(MixError::OutputClosed)?;
        let state = shared.state.lock().map_err(|_| MixError::StatePoisoned)?;
        let mut stats = MixerStats {
            clipped_samples: shared.clipped.load(Ordering::Relaxed),
            missed_blocks: shared.missed.load(Ordering::Relaxed),
            ..MixerStats::default()
        };
        for v in state.voices.iter().filter(|v| v.active()) {
            stats.active_voices += 1;
            stats.active_frames += v.audio.frame_count();
        }
        Ok(stats)
    }
}

/// Control of one prepared voice. Controls never target a reused slot.
/// Dropping the control lets the voice finish, unlike a streaming playback handle.
#[derive(Clone)]
pub struct AudioVoice {
    mixer: AudioMixer,
    id: u64,
}

impl AudioVoice {
    /// Moves a spatial voice while keeping its current attenuation radii.
    /// Pass zero for Z on the XY plane.
    pub fn set_position(&self, point: [f32; 3]) -> Result<(), MixError> {
        self.mixer.state(|s| {
            let listener = s.listener;
            let voice = s.voice(self.id)?;
            let source = voice.spatial.ok_or(MixError::NotSpatial)?.at(point)?;
            voice.spatial = Some(source);
            voice.pan = Some(source.gains(listener));
            Ok(())
        })
    }

    /// Moves a point source or switches between spatial and original stereo playback.
    pub fn set_spatial(&self, spatial: Option<SpatialSource>) -> Result<(), MixError> {
        self.mixer.state(|s| {
            let pan = spatial.map(|src| src.gains(s.listener));
            let voice = s.voice(self.id)?;
            voice.spatial = spatial;
            voice.pan = pan;
            Ok(())
        })
    }

    /// Sets this voice's gain in 0..=4 without restarting it.
    pub fn set_volume(&self, volume: f32) -> Result<(), MixError> {
        check_volume(volume)?;
        self.mixer.state(|s| {
            s.voice(self.id)?.level.volume = volume;
            Ok(())
        })
    }

    /// Silences the voice while its cursor advances.
    pub fn set_muted(&self, muted: bool) -> Result<(), MixError> {
        self.mixer.state(|s| {
            s.voice(self.id)?.level.muted = muted;
            Ok(())
        })
    }

    /// Sets this voice's own pause, independent of [`AudioMixer::set_bus_paused`].
    pub fn set_paused(&self, paused: bool) -> Result<(), MixError> {
        self.mixer.state(|s| {
            s.voice(self.id)?.paused = paused;
            Ok(())
        })
    }

    /// Changes the destination bus at the next block boundary.
    pub fn set_bus(&self, bus: &str) -> Result<(), MixError> {
        self.mixer.state(|s| {
            let index = s.bus(bus)?;
            s.voice(self.id)?.bus = index;
            Ok(())
        })
    }

    /// Number of source frames already mixed for a live voice.
    pub fn position_frames(&self) -> Result<usize, MixError> {
        self.mixer.state(|s| Ok(s.voice(self.id)?.cursor))
    }

    /// True after stop, natural completion or output shutdown.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.position_frames().is_err()
    }

    /// Stops this voice and makes its budget available immediately.
    pub fn stop(&self) -> Result<(), MixError> {
        self.mixer.state(|s| {
            let index = s
                .voices
                .iter()
                .position(|v| v.id == self.id && v.active())
                .ok_or(MixError::InactiveVoice)?;
            s.voices.remove(index);
            Ok(())
        })
    }
}

impl MixerOutput {
    /// Fills up to [`MAX_BLOCK_FRAMES`] stereo frames with a deterministic mix.
    /// Unpaused voices advance even when muted. A pause on the voice, its
    /// bus or master keeps the cursor at the same frame. An oversized
    /// request leaves both the destination and voice positions unchanged.
    pub fn render_into(&mut self, frames: &mut [[f32; 2]]) -> Result<(), MixError> {
        if frames.len() > MAX_BLOCK_FRAMES {
            return Err(MixError::BlockFrameLimit(MAX_BLOCK_FRAMES));
        }
        let master = self
            .shared
            .state
            .lock()
            .map_err(|_| MixError::StatePoisoned)?
            .mix(frames);
        for sample in frames.as_flattened_mut() {
            *sample = self.limit(*sample, master);
        }
        Ok(())
    }

    // The device must never wait for the control thread. A contended block
    // produces silence and leaves prepared cursors where they were.
    pub(crate) fn device_block(&mut self, frames: &mut [[f32; 2]]) -> f32 {
        if let Ok(mut state) = self.shared.state.try_lock() {
            state.mix(frames)
        } else {
            self.shared.missed.fetch_add(1, Ordering::Relaxed);
            frames.fill([0.0; 2]);
            0.0
        }
    }

    pub(crate) fn limit(&self, sample: f32, master: f32) -> f32 {
        let value = sample * master;
        if (-1.0..=1.0).contains(&value) {
            return value;
        }
        self.shared.clipped.fetch_add(1, Ordering::Relaxed);
        if value.is_nan() {
            0.0
        } else {
            value.clamp(-1.0, 1.0)
        }
    }
}

#[cfg(test)]
mod tests;
