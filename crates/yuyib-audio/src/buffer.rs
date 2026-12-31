use std::sync::Arc;

use rodio::Source;

use crate::{AudioMixer, DecodedAudio, MixError};

/// Immutable stereo PCM at one mixer rate. Cloning shares sample storage.
/// Preparation and any decoder work run on the calling thread.
#[derive(Clone, Debug)]
pub struct PreparedAudio {
    pub(crate) frames: Arc<[[f32; 2]]>,
    rate: u32,
}

impl PreparedAudio {
    /// Number of stereo frames, independent of the original channel count.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Sample rate in Hz.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
}

pub(crate) fn check_rate(rate: u32) -> Result<(), MixError> {
    if !(8_000..=192_000).contains(&rate) {
        return Err(MixError::InvalidSampleRate(rate));
    }
    Ok(())
}

fn checked(sample: f32) -> Result<f32, MixError> {
    if !(-1.0..=1.0).contains(&sample) {
        return Err(MixError::InvalidSample(sample));
    }
    Ok(sample)
}

impl AudioMixer {
    /// Prepares normalized mono PCM at this mixer's sample rate.
    pub fn prepare_mono(&self, samples: &[f32]) -> Result<PreparedAudio, MixError> {
        self.check_length(samples.len())?;
        let frames = samples
            .iter()
            .map(|&s| Ok([checked(s)?; 2]))
            .collect::<Result<Vec<_>, MixError>>()?;
        Ok(PreparedAudio {
            frames: frames.into(),
            rate: self.sample_rate(),
        })
    }

    /// Prepares normalized left/right PCM at this mixer's sample rate.
    pub fn prepare_stereo(&self, frames: &[[f32; 2]]) -> Result<PreparedAudio, MixError> {
        self.check_length(frames.len())?;
        for &sample in frames.as_flattened() {
            checked(sample)?;
        }
        Ok(PreparedAudio {
            frames: frames.into(),
            rate: self.sample_rate(),
        })
    }

    /// Consumes a mono or stereo decoder and resamples on the caller's thread.
    /// The frame budget applies after conversion to the mixer's rate.
    pub fn prepare(&self, source: DecodedAudio) -> Result<PreparedAudio, MixError> {
        self.prepare_stream(source.decoder)
    }

    pub(crate) fn check_length(&self, len: usize) -> Result<(), MixError> {
        if len == 0 {
            return Err(MixError::EmptySource);
        }
        let max = self.limits().max_source_frames;
        if len > max {
            return Err(MixError::SourceFrameLimit(max));
        }
        Ok(())
    }

    fn prepare_stream(&self, mut source: impl Source) -> Result<PreparedAudio, MixError> {
        let channels = source.channels().get();
        if !matches!(channels, 1 | 2) {
            return Err(MixError::UnsupportedChannels(channels));
        }
        let input_rate = source.sample_rate().get();
        check_rate(input_rate)?;
        let mut read_sample = || -> Result<Option<f32>, MixError> {
            let Some(value) = source.next() else {
                return Ok(None);
            };
            if source.channels().get() != channels || source.sample_rate().get() != input_rate {
                return Err(MixError::FormatChanged);
            }
            checked(value).map(Some)
        };
        let mut read = || -> Result<Option<[f32; 2]>, MixError> {
            let Some(left) = read_sample()? else {
                return Ok(None);
            };
            let right = if channels == 1 {
                left
            } else {
                read_sample()?.ok_or(MixError::IncompleteFrame)?
            };
            Ok(Some([left, right]))
        };

        // Keep only two input frames. Integer phase avoids drift and bounds
        // work even for a decoder without a reliable duration or size hint.
        let rate = self.sample_rate();
        let max = self.limits().max_source_frames;
        let mut frames = Vec::new();
        let mut current = read()?.ok_or(MixError::EmptySource)?;
        let mut phase = 0;
        loop {
            let next = read()?;
            while phase < rate {
                if frames.len() == max {
                    return Err(MixError::SourceFrameLimit(max));
                }
                let frame = if let Some(end) = next.filter(|_| phase != 0) {
                    let t = f64::from(phase) / f64::from(rate);
                    std::array::from_fn(|i| {
                        let a = f64::from(current[i]);
                        (a + (f64::from(end[i]) - a) * t) as f32
                    })
                } else {
                    current
                };
                frames.push(frame);
                phase += input_rate;
            }
            phase -= rate;
            let Some(frame) = next else { break };
            current = frame;
        }
        Ok(PreparedAudio {
            frames: frames.into(),
            rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZero;

    use rodio::{
        buffer::SamplesBuffer,
        source::{self, Zero},
    };

    use super::*;
    use crate::MixerLimits;

    fn samples(channels: u16, rate: u32, pcm: Vec<f32>) -> SamplesBuffer {
        SamplesBuffer::new(
            NonZero::new(channels).expect("positive channels"),
            NonZero::new(rate).expect("positive rate"),
            pcm,
        )
    }

    #[test]
    fn changing_or_incomplete_frames_are_rejected() -> Result<(), MixError> {
        let (mixer, _out) = AudioMixer::headless(48_000, MixerLimits::default())?;
        let partial = samples(2, 48_000, vec![1.0]);
        assert!(matches!(
            mixer.prepare_stream(partial.clone()),
            Err(MixError::IncompleteFrame)
        ));
        let changed = source::from_iter([partial, samples(1, 24_000, vec![0.0])]);
        assert!(matches!(
            mixer.prepare_stream(changed),
            Err(MixError::FormatChanged)
        ));
        assert!(matches!(
            mixer.prepare_stream(samples(3, 48_000, vec![0.0; 3])),
            Err(MixError::UnsupportedChannels(3))
        ));
        assert!(matches!(
            mixer.prepare_stream(samples(1, 1, vec![0.0])),
            Err(MixError::InvalidSampleRate(1))
        ));
        assert!(matches!(
            mixer.prepare_stream(samples(1, 8_000, vec![])),
            Err(MixError::EmptySource)
        ));
        Ok(())
    }

    #[test]
    fn fractional_resampling_preserves_duration_and_ignores_unbounded_size_hints()
    -> Result<(), MixError> {
        let (mixer, _out) = AudioMixer::headless(
            48_000,
            MixerLimits {
                max_source_frames: 480,
                ..Default::default()
            },
        )?;
        let mut pcm = vec![0.0; 441];
        pcm[0] = 1.0;
        pcm[440] = -1.0;
        let sound = mixer.prepare_stream(samples(1, 44_100, pcm))?;
        assert_eq!(sound.frame_count(), 480);
        assert_eq!(sound.frames[0], [1.0; 2]);
        assert_eq!(sound.frames[1], [0.08125; 2]);
        assert_eq!(sound.frames[479], [-1.0; 2]);

        let silence = Zero::new(
            NonZero::new(1).expect("mono"),
            NonZero::new(192_000).expect("rate"),
        );
        assert!(matches!(
            mixer.prepare_stream(silence),
            Err(MixError::SourceFrameLimit(480))
        ));
        Ok(())
    }
}
