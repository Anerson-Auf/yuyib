use std::time::Duration;

use rodio::{
    ChannelCount, Player, SampleRate, Source,
    mixer::{Mixer, MixerSource, mixer},
};

use crate::{AudioMixer, AudioPlaybackHandle, DecodedAudio, MixError, MixerLimits, MixerOutput};

const DEVICE_BLOCK: usize = 64;

pub(crate) struct EngineMix {
    pub(crate) controller: AudioMixer,
    streams: Mixer,
}

impl EngineMix {
    pub(crate) fn attach(
        sink: &Mixer,
        channels: ChannelCount,
        rate: SampleRate,
        limits: MixerLimits,
    ) -> Result<Self, MixError> {
        let (controller, output) = AudioMixer::headless(rate.get(), limits)?;
        let (streams, legacy) = mixer(channels, rate);
        sink.add(DeviceSource {
            output,
            legacy,
            block: [[0.0; 2]; DEVICE_BLOCK],
            frame: DEVICE_BLOCK,
            channel: 0,
            master: 1.0,
        });
        Ok(Self {
            controller,
            streams,
        })
    }

    pub(crate) fn play(&self, source: DecodedAudio) -> AudioPlaybackHandle {
        let player = Player::connect_new(&self.streams);
        player.append(source.decoder);
        AudioPlaybackHandle { player }
    }
}

// One persistent source per device. The legacy stream mixer keeps the
// device layout, while prepared voices occupy just the front stereo pair.
struct DeviceSource {
    output: MixerOutput,
    legacy: MixerSource,
    block: [[f32; 2]; DEVICE_BLOCK],
    frame: usize,
    channel: u16,
    master: f32,
}

impl Iterator for DeviceSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.frame == DEVICE_BLOCK {
            self.master = self.output.device_block(&mut self.block);
            self.frame = 0;
        }
        let stereo = self.block[self.frame];
        let channels = self.channels().get();
        let sample = match (channels, self.channel) {
            (1, _) => (stereo[0] + stereo[1]) * 0.5,
            (_, 0) => stereo[0],
            (_, 1) => stereo[1],
            _ => 0.0,
        };
        self.channel += 1;
        if self.channel == channels {
            self.channel = 0;
            self.frame += 1;
        }
        let stream = self.legacy.next().unwrap_or_default();
        Some(self.output.limit(sample + stream, self.master))
    }
}

impl Source for DeviceSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        self.legacy.channels()
    }

    fn sample_rate(&self) -> SampleRate {
        self.legacy.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
