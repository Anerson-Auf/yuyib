//! Short, deterministic noise effects prepared once at the mixer's sample rate.

use yuyib::audio::{AudioMixer, MixError, PreparedAudio};

/// Reusable mono sources for the HUD and island.
pub struct Effects {
    /// Dry menu click.
    pub click: PreparedAudio,
    /// Soft footfall with two short rustles.
    pub step: PreparedAudio,
    /// Wooden impact, sliding boards and a quieter stop.
    pub bridge: PreparedAudio,
    /// A rush of air with a slower, brighter tail.
    pub beacon: PreparedAudio,
}

// [onset, peak, end] in ms, [lower, upper] filter corners in Hz, relative gain.
type Burst = ([u32; 3], [f32; 2], f32);

impl Effects {
    /// Builds the bank in memory.
    ///
    /// # Errors
    ///
    /// Returns [`MixError::SourceFrameLimit`] if a clip exceeds the mixer's limit.
    pub fn new(mixer: &AudioMixer) -> Result<Self, MixError> {
        Ok(Self {
            click: noise(mixer, 17, 0.18, &[([0, 1, 28], [1050., 5700.], 1.)])?,
            step: noise(
                mixer,
                31,
                0.085,
                &[
                    ([0, 8, 85], [160., 820.], 1.),
                    ([5, 12, 49], [1300., 6200.], 0.42),
                    ([37, 53, 120], [620., 3600.], 0.30),
                ],
            )?,
            bridge: noise(
                mixer,
                47,
                0.25,
                &[
                    ([0, 4, 94], [85., 360.], 1.),
                    ([9, 54, 220], [400., 1900.], 0.12),
                    ([132, 138, 280], [90., 460.], 0.62),
                ],
            )?,
            beacon: noise(
                mixer,
                61,
                0.21,
                &[
                    ([0, 42, 340], [80., 1180.], 1.),
                    ([22, 84, 360], [1250., 5200.], 0.16),
                ],
            )?,
        })
    }
}

// Frame indices, rates and the high 24 noise bits are all exactly representable.
#[allow(clippy::cast_precision_loss)]
fn noise(
    mixer: &AudioMixer,
    mut seed: u32,
    peak: f32,
    bursts: &[Burst],
) -> Result<PreparedAudio, MixError> {
    let rate = mixer.sample_rate();
    let frame = |ms: u32| (rate * ms / 1000) as usize;
    let len = bursts
        .iter()
        .map(|(times, _, _)| frame(times[2]))
        .max()
        .unwrap_or_default();
    let mut pcm = vec![0.0_f32; len];
    for &(times, band, gain) in bursts {
        let [start, crest, end] = times.map(frame);
        let [slow, fast] = band.map(|hz| 1.0 - (-std::f32::consts::TAU * hz / rate as f32).exp());
        let weight = gain / slow;
        let (mut air, mut body, mut previous) = (0.0, 0.0, 0.0);
        // Differentiate the windowed two-pole low-pass to form a band-pass.
        // Each burst sums to zero and leaves the final sample silent.
        let last = end - start - 2;
        let rise = (crest - start) as f32;
        let fall = (end - 2 - crest) as f32;
        for (i, sample) in pcm[start..end - 1].iter_mut().enumerate() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let white = (seed >> 8) as f32 / 8_388_608.0 - 1.0;
            air += fast * (white - air);
            body += slow * (air - body);
            let t = (i as f32 / rise).min((last - i) as f32 / fall);
            let current = body * t * t * (3.0 - 2.0 * t);
            *sample += weight * (current - previous);
            previous = current;
        }
    }
    let scale = peak / pcm.iter().fold(f32::EPSILON, |max, v| max.max(v.abs()));
    for value in &mut pcm {
        *value *= scale;
    }
    mixer.prepare_mono(&pcm)
}

#[cfg(test)]
mod tests {
    use super::{AudioMixer, Effects, MixError, PreparedAudio};
    use yuyib::audio::{MAX_BLOCK_FRAMES, MixerLimits, VoiceOptions};

    #[test]
    fn bank_is_repeatable_bounded_and_silent_at_both_edges() -> Result<(), MixError> {
        for rate in [8_000, 44_100, 48_000, 192_000] {
            let (mixer, mut out) = AudioMixer::headless(rate, MixerLimits::default())?;
            let mut render = |clips: &[&PreparedAudio]| -> Result<_, MixError> {
                let mut len = 0;
                for clip in clips {
                    mixer.play(clip, VoiceOptions::default())?;
                    len = len.max(clip.frame_count());
                }
                let mut frames = vec![[0.0; 2]; len];
                for block in frames.chunks_mut(MAX_BLOCK_FRAMES) {
                    out.render_into(block)?;
                }
                Ok(frames)
            };
            let bank = Effects::new(&mixer)?;
            let repeat = Effects::new(&mixer)?;
            let mut starts = Vec::new();
            for (clip, other, ms, peak) in [
                (&bank.click, &repeat.click, 28, 0.18),
                (&bank.step, &repeat.step, 120, 0.085),
                (&bank.bridge, &repeat.bridge, 280, 0.25),
                (&bank.beacon, &repeat.beacon, 360, 0.21),
            ] {
                assert_eq!(clip.sample_rate(), rate);
                assert_eq!(clip.frame_count(), (rate * ms / 1000) as usize);
                let pcm = render(&[clip])?;
                assert!(pcm == render(&[other])?);
                assert_eq!(pcm[0], [0.0; 2]);
                assert_eq!(pcm[pcm.len() - 1], [0.0; 2]);
                assert!(pcm.iter().flatten().all(|s| s.abs() <= 0.28));
                let level = pcm.iter().fold(0.0_f32, |max, s| max.max(s[0].abs()));
                assert!((level - peak).abs() < 1e-6);
                let dc: f64 = pcm.iter().map(|s| f64::from(s[0])).sum();
                assert!(dc.abs() < 1e-4);
                // Compare equal-length prefixes so duration alone cannot distinguish clips.
                let start = pcm[..64].to_vec();
                assert!(!starts.contains(&start));
                starts.push(start);
            }
            render(&[&bank.click, &bank.step, &bank.bridge, &bank.beacon])?;
            assert_eq!(mixer.stats()?.clipped_samples, 0);
            assert_eq!(mixer.stats()?.active_voices, 0);
        }
        Ok(())
    }
}
