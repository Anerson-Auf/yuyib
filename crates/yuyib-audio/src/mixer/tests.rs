use std::{error::Error, num::NonZero};

use crate::{AudioClip, AudioLoadLimits, output::EngineMix};

use super::*;

const RATE: u32 = 48_000;

fn headless() -> (AudioMixer, MixerOutput) {
    AudioMixer::headless(RATE, MixerLimits::default()).expect("valid default mixer")
}

fn sample(output: &mut MixerOutput) -> [f32; 2] {
    let mut frame = [[0.0; 2]];
    output.render_into(&mut frame).expect("one frame");
    frame[0]
}

fn close(got: [f32; 2], expected: [f32; 2]) {
    for (a, b) in got.into_iter().zip(expected) {
        assert!((a - b).abs() <= 1e-6, "got {got:?}, expected {expected:?}");
    }
}

fn wav(rate: u32, channels: u16, samples: &[i16]) -> AudioClip {
    let size = u32::try_from(samples.len() * 2).expect("short test impulse");
    let mut data = b"RIFF".to_vec();
    data.extend((36 + size).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16_u32.to_le_bytes());
    data.extend(1_u16.to_le_bytes());
    data.extend(channels.to_le_bytes());
    data.extend(rate.to_le_bytes());
    data.extend((rate * u32::from(channels) * 2).to_le_bytes());
    data.extend((channels * 2).to_le_bytes());
    data.extend(16_u16.to_le_bytes());
    data.extend(b"data");
    data.extend(size.to_le_bytes());
    for pcm in samples {
        data.extend(pcm.to_le_bytes());
    }
    AudioClip::from_bytes(data, AudioLoadLimits::default()).expect("bounded test WAV")
}

#[test]
fn live_2d_motion_attenuation_and_listener_rotation() -> Result<(), MixError> {
    let (mixer, mut out) = headless();
    let pcm = mixer.prepare_mono(&[1.0, 0.5, 0.25, 0.5, 1.0, 1.0])?;
    let left = SpatialSource::new_2d([-1.0, 0.0], 1.0, 5.0)?;
    let voice = mixer.play(
        &pcm,
        VoiceOptions {
            spatial: Some(left),
            ..Default::default()
        },
    )?;
    close(sample(&mut out), [1.0, 0.0]);
    voice.set_position([3.0, 0.0, 0.0])?;
    assert_eq!(
        voice.set_position([0.0, f32::NAN, 1.0]),
        Err(MixError::InvalidPosition)
    );
    close(sample(&mut out), [0.0, 0.25]);
    mixer.set_listener(AudioListener::new_2d([2.0, 0.0], [-4.0, 0.0])?)?;
    voice.set_volume(0.5)?;
    close(sample(&mut out), [0.125, 0.0]);
    mixer.set_listener(AudioListener::default().at([3.0, 0.0, 0.0])?)?;
    close(
        sample(&mut out),
        [0.25 * std::f32::consts::FRAC_1_SQRT_2; 2],
    );
    mixer.set_listener(AudioListener::default().at([8.0, 0.0, 0.0])?)?;
    close(sample(&mut out), [0.0; 2]);
    mixer.set_listener(AudioListener::default().at([10.0, 0.0, 0.0])?)?;
    close(sample(&mut out), [0.0; 2]);
    assert!(voice.is_finished());
    assert_eq!(mixer.stats()?.active_frames, 0);
    Ok(())
}

#[test]
fn rotated_3d_listener_normalizes_axes_and_downmixes_spatial_stereo() -> Result<(), MixError> {
    let (mixer, mut out) = headless();
    let pcm = mixer.prepare_stereo(&[[0.25, 0.75], [0.25, -0.25], [0.0, 1.0], [1.0, 0.0]])?;
    let point = SpatialSource::new_3d([0.0, 0.0, 3.0], 1.0, 5.0)?;
    let listener = AudioListener::new_3d([0.0; 3], [4.0, 0.0, 0.0], [2.0, 9.0, 0.0])?;
    mixer.set_listener(listener)?;
    let voice = mixer.play(
        &pcm,
        VoiceOptions {
            spatial: Some(point),
            ..Default::default()
        },
    )?;
    close(sample(&mut out), [0.0, 0.25]);
    close(sample(&mut out), [0.0; 2]);
    mixer.set_listener(listener.at([0.0, 0.0, 4.0])?)?;
    close(sample(&mut out), [0.5, 0.0]);
    voice.set_spatial(None)?;
    assert_eq!(voice.set_position([0.0; 3]), Err(MixError::NotSpatial));
    close(sample(&mut out), [1.0, 0.0]);
    Ok(())
}

#[test]
fn spatial_validation_handles_non_finite_axes_and_extreme_distances() -> Result<(), MixError> {
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            AudioListener::new_2d([v, 0.0], [1.0, 0.0]),
            Err(MixError::InvalidPosition)
        );
        assert_eq!(
            AudioListener::new_2d([0.0; 2], [0.0, v]),
            Err(MixError::InvalidOrientation)
        );
        assert_eq!(
            SpatialSource::new_3d([0.0, 0.0, v], 0.0, 1.0),
            Err(MixError::InvalidPosition)
        );
    }
    for (near, far) in [
        (-1.0, 1.0),
        (1.0, 1.0),
        (2.0, 1.0),
        (f32::NAN, 1.0),
        (0.0, f32::INFINITY),
    ] {
        assert_eq!(
            SpatialSource::new_2d([0.0; 2], near, far),
            Err(MixError::InvalidDistance)
        );
    }
    assert_eq!(
        AudioListener::new_2d([0.0; 2], [0.0; 2]),
        Err(MixError::InvalidOrientation)
    );
    for up in [[0.0; 3], [0.0, 0.0, -2.0], [0.0, f32::INFINITY, 0.0]] {
        assert_eq!(
            AudioListener::new_3d([0.0; 3], [0.0, 0.0, 1.0], up),
            Err(MixError::InvalidOrientation)
        );
    }
    for scale in [f32::MAX, f32::from_bits(1)] {
        let listener = AudioListener::new_3d([0.0; 3], [0.0, 0.0, -scale], [0.0, scale, 0.0])?;
        let source = SpatialSource::new_3d([1.0, 0.0, 0.0], 1.0, f32::MAX)?;
        close(source.gains(listener), [0.0, 1.0]);
        close(
            source.at([f32::MAX; 3])?.gains(listener.at([f32::MIN; 3])?),
            [0.0; 2],
        );
    }
    Ok(())
}

#[test]
fn voice_bus_and_master_controls_are_independent() -> Result<(), MixError> {
    let (mixer, mut out) = headless();
    mixer.add_bus("world")?;
    mixer.set_volume("world", 0.5)?;
    mixer.set_volume(MASTER_BUS, 0.5)?;
    let pcm = mixer.prepare_mono(&[1.0; 9])?;
    let voice = mixer.play(
        &pcm,
        VoiceOptions {
            bus: "world",
            volume: 0.5,
            spatial: None,
        },
    )?;
    let direct = mixer.play(&pcm, VoiceOptions::default())?;
    close(sample(&mut out), [0.625; 2]);
    mixer.set_muted("world", true)?;
    close(sample(&mut out), [0.5; 2]);
    direct.set_bus("world")?;
    close(sample(&mut out), [0.0; 2]);
    mixer.set_muted("world", false)?;
    close(sample(&mut out), [0.375; 2]);
    mixer.set_muted(MASTER_BUS, true)?;
    close(sample(&mut out), [0.0; 2]);
    assert_eq!(voice.position_frames()?, 5);
    mixer.set_muted(MASTER_BUS, false)?;
    direct.set_muted(true)?;
    close(sample(&mut out), [0.125; 2]);
    voice.set_paused(true)?;
    close(sample(&mut out), [0.0; 2]);
    assert_eq!(voice.position_frames()?, 6);
    assert_eq!(direct.position_frames()?, 7);
    voice.set_paused(false)?;
    direct.stop()?;
    close(sample(&mut out), [0.125; 2]);
    mixer.stop_all()?;
    close(sample(&mut out), [0.0; 2]);
    assert!(voice.is_finished());
    assert_eq!(mixer.stats()?.active_voices, 0);
    Ok(())
}

fn routed(bus: &str) -> VoiceOptions<'_> {
    VoiceOptions {
        bus,
        ..VoiceOptions::default()
    }
}

#[test]
fn bus_pause_freezes_world_while_hud_advances() -> Result<(), MixError> {
    let (mixer, mut out) = headless();
    mixer.add_bus("world")?;
    mixer.add_bus("hud")?;
    let left = mixer.prepare_stereo(&[[0.125, 0.0], [0.25, 0.0], [0.5, 0.0]])?;
    let right = mixer.prepare_stereo(&[[0.0, 0.125], [0.0, 0.25], [0.0, 0.375], [0.0, 0.5]])?;
    let world = mixer.play(&left, routed("world"))?;
    let hud = mixer.play(&right, routed("hud"))?;
    close(sample(&mut out), [0.125; 2]);

    let control = mixer.clone();
    control.set_bus_paused("world", true)?;
    control.set_bus_paused("world", true)?;
    let mut block = [[1.0; 2]; 2];
    out.render_into(&mut block)?;
    assert_eq!(block, [[0.0, 0.25], [0.0, 0.375]]);
    assert_eq!((world.position_frames()?, hud.position_frames()?), (1, 3));
    assert_eq!(mixer.stats()?.active_frames, 7);

    mixer.set_bus_paused("world", false)?;
    out.render_into(&mut block)?;
    assert_eq!(block, [[0.25, 0.5], [0.5, 0.0]]);
    assert!(world.is_finished() && hud.is_finished());
    Ok(())
}

#[test]
fn bus_pause_follows_current_routing_for_new_and_moved_voices() -> Result<(), MixError> {
    let (mixer, mut out) = headless();
    mixer.add_bus("world")?;
    mixer.add_bus("hud")?;
    mixer.set_bus_paused("world", true)?;
    let pcm = mixer.prepare_mono(&[0.25, -0.5, 0.75])?;
    let held = mixer.play(&pcm, routed("world"))?;
    let moving = mixer.play(&pcm, routed("hud"))?;
    close(sample(&mut out), [0.25; 2]);
    assert_eq!(held.position_frames()?, 0);
    moving.set_bus("world")?;
    held.set_bus("hud")?;
    close(sample(&mut out), [0.25; 2]);
    assert_eq!((held.position_frames()?, moving.position_frames()?), (1, 1));
    held.stop()?;
    moving.set_bus(MASTER_BUS)?;
    close(sample(&mut out), [-0.5; 2]);
    Ok(())
}

#[test]
fn bus_pause_composes_with_master_and_personal_pause() -> Result<(), MixError> {
    let (mixer, mut out) = headless();
    mixer.add_bus("world")?;
    let pcm = mixer.prepare_mono(&[0.25, 0.5, -0.5])?;
    let voice = mixer.play(&pcm, routed("world"))?;
    let direct = mixer.play(&pcm, VoiceOptions::default())?;
    mixer.set_bus_paused(MASTER_BUS, true)?;
    close(sample(&mut out), [0.0; 2]);
    assert_eq!(
        (voice.position_frames()?, direct.position_frames()?),
        (0, 0)
    );

    mixer.set_bus_paused("world", true)?;
    mixer.set_bus_paused(MASTER_BUS, false)?;
    close(sample(&mut out), [0.25; 2]);
    voice.set_paused(true)?;
    mixer.set_bus_paused("world", false)?;
    close(sample(&mut out), [0.5; 2]);
    assert_eq!(voice.position_frames()?, 0);
    voice.set_paused(false)?;
    close(sample(&mut out), [-0.25; 2]);
    assert_eq!(voice.position_frames()?, 1);
    Ok(())
}

#[test]
fn bus_pause_preserves_mutes_and_gain_but_mute_alone_advances() -> Result<(), MixError> {
    let (mixer, mut out) = headless();
    mixer.add_bus("world")?;
    let pcm = mixer.prepare_mono(&[0.25, 0.5, 0.75, -1.0])?;
    let voice = mixer.play(&pcm, routed("world"))?;
    voice.set_volume(0.5)?;
    mixer.set_volume("world", 0.5)?;
    mixer.set_volume(MASTER_BUS, 0.5)?;
    for (index, bus) in ["world", MASTER_BUS].into_iter().enumerate() {
        mixer.set_muted(bus, true)?;
        mixer.set_bus_paused(bus, true)?;
        close(sample(&mut out), [0.0; 2]);
        assert_eq!(voice.position_frames()?, index);
        mixer.set_bus_paused(bus, false)?;
        close(sample(&mut out), [0.0; 2]);
        assert_eq!(voice.position_frames()?, index + 1);
        mixer.set_muted(bus, false)?;
    }
    voice.set_muted(true)?;
    mixer.set_bus_paused("world", true)?;
    close(sample(&mut out), [0.0; 2]);
    assert_eq!(voice.position_frames()?, 2);
    mixer.set_bus_paused("world", false)?;
    close(sample(&mut out), [0.0; 2]);
    assert_eq!(voice.position_frames()?, 3);
    voice.set_muted(false)?;
    close(sample(&mut out), [-0.125; 2]);
    Ok(())
}

#[test]
fn bus_pause_rejects_bad_routes_without_releasing_held_input() -> Result<(), MixError> {
    let (mixer, mut out) = headless();
    mixer.add_bus("world")?;
    let voice = mixer.play(&mixer.prepare_mono(&[0.5])?, routed("world"))?;
    mixer.set_bus_paused("world", true)?;
    assert_eq!(
        mixer.set_bus_paused("world ", false),
        Err(MixError::InvalidBusName)
    );
    assert_eq!(
        mixer.set_bus_paused("World", false),
        Err(MixError::UnknownBus)
    );
    let mut block = vec![[1.0; 2]; MAX_BLOCK_FRAMES];
    out.render_into(&mut block)?;
    assert!(block.iter().all(|frame| *frame == [0.0; 2]));
    mixer.set_bus_paused("world", false)?;
    out.render_into(&mut [])?;
    assert_eq!(voice.position_frames()?, 0);
    close(sample(&mut out), [0.5; 2]);
    drop(out);
    assert_eq!(
        mixer.set_bus_paused("world", true),
        Err(MixError::OutputClosed)
    );
    Ok(())
}

#[test]
fn clipping_is_measured_after_summing_and_master_gain() -> Result<(), MixError> {
    let (mixer, mut out) = headless();
    let pcm = mixer.prepare_stereo(&[[1.0, -0.75]; 2])?;
    for _ in 0..2 {
        mixer.play(&pcm, VoiceOptions::default())?;
    }
    mixer.set_volume(MASTER_BUS, 0.5)?;
    close(sample(&mut out), [1.0, -0.75]);
    assert_eq!(mixer.stats()?.clipped_samples, 0);
    mixer.set_volume(MASTER_BUS, 1.0)?;
    close(sample(&mut out), [1.0, -1.0]);
    assert_eq!(mixer.stats()?.clipped_samples, 2);
    Ok(())
}

#[test]
fn invalid_limits_are_rejected_before_allocation() {
    for rate in [0, 7_999, 192_001, u32::MAX] {
        assert!(
            matches!(AudioMixer::headless(rate, MixerLimits::default()), Err(MixError::InvalidSampleRate(r)) if r == rate)
        );
    }
    let base = MixerLimits::default();
    for limits in [
        MixerLimits {
            max_buses: 0,
            ..base
        },
        MixerLimits {
            max_buses: 65,
            ..base
        },
        MixerLimits {
            max_voices: 0,
            ..base
        },
        MixerLimits {
            max_voices: usize::MAX,
            ..base
        },
        MixerLimits {
            max_source_frames: 0,
            ..base
        },
        MixerLimits {
            max_source_frames: 4_194_305,
            max_active_frames: 16_777_216,
            ..base
        },
        MixerLimits {
            max_active_frames: 0,
            ..base
        },
        MixerLimits {
            max_active_frames: 16_777_217,
            ..base
        },
        MixerLimits {
            max_active_frames: 1,
            ..base
        },
    ] {
        assert!(matches!(
            AudioMixer::headless(RATE, limits),
            Err(MixError::InvalidLimit { .. })
        ));
    }
}

#[test]
fn rejected_controls_keep_state_and_output_unchanged() -> Result<(), MixError> {
    let (mixer, mut out) = AudioMixer::headless(
        RATE,
        MixerLimits {
            max_buses: 1,
            ..Default::default()
        },
    )?;
    for name in ["", " ", " tail", "tail ", "a\0b", &"я".repeat(33)] {
        assert_eq!(mixer.add_bus(name), Err(MixError::InvalidBusName));
    }
    mixer.add_bus("world")?;
    assert_eq!(mixer.add_bus("world"), Err(MixError::DuplicateBus));
    assert_eq!(mixer.add_bus(MASTER_BUS), Err(MixError::DuplicateBus));
    assert_eq!(mixer.add_bus("other"), Err(MixError::BusLimit(1)));
    assert_eq!(mixer.set_muted("other", true), Err(MixError::UnknownBus));
    assert!(matches!(
        mixer.prepare_mono(&[]),
        Err(MixError::EmptySource)
    ));
    let pcm = mixer.prepare_mono(&[0.5])?;
    assert!(matches!(
        mixer.play(
            &pcm,
            VoiceOptions {
                bus: "other",
                ..Default::default()
            }
        ),
        Err(MixError::UnknownBus)
    ));
    let voice = mixer.play(&pcm, VoiceOptions::default())?;
    assert_eq!(voice.set_bus("other"), Err(MixError::UnknownBus));
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.5, 5.0] {
        assert!(matches!(
            mixer.prepare_mono(&[v]),
            Err(MixError::InvalidSample(_))
        ));
        assert!(matches!(
            mixer.prepare_stereo(&[[0.0, v]]),
            Err(MixError::InvalidSample(_))
        ));
        assert!(matches!(
            mixer.set_volume(MASTER_BUS, v),
            Err(MixError::InvalidVolume(_))
        ));
        assert!(matches!(
            voice.set_volume(v),
            Err(MixError::InvalidVolume(_))
        ));
        assert!(matches!(
            mixer.play(
                &pcm,
                VoiceOptions {
                    volume: v,
                    ..Default::default()
                }
            ),
            Err(MixError::InvalidVolume(_))
        ));
    }
    let mut huge = vec![[0.25; 2]; MAX_BLOCK_FRAMES + 1];
    assert_eq!(
        out.render_into(&mut huge),
        Err(MixError::BlockFrameLimit(MAX_BLOCK_FRAMES))
    );
    assert!(huge.iter().all(|v| *v == [0.25; 2]));
    out.render_into(&mut [])?;
    assert_eq!(voice.position_frames()?, 0);
    close(sample(&mut out), [0.5; 2]);
    assert!(voice.is_finished());
    Ok(())
}

#[test]
fn stopped_and_ended_voices_release_budgets_without_reusing_controls() -> Result<(), MixError> {
    let (mixer, mut out) = AudioMixer::headless(
        RATE,
        MixerLimits {
            max_voices: 2,
            max_source_frames: 3,
            max_active_frames: 4,
            ..Default::default()
        },
    )?;
    let (other, _) = headless();
    let large = other.prepare_mono(&[1.0; 4])?;
    assert!(matches!(
        mixer.prepare_mono(&[1.0; 4]),
        Err(MixError::SourceFrameLimit(3))
    ));
    assert!(matches!(
        mixer.play(&large, VoiceOptions::default()),
        Err(MixError::SourceFrameLimit(3))
    ));
    let (slower, _) = AudioMixer::headless(44_100, MixerLimits::default())?;
    let foreign = slower.prepare_mono(&[1.0])?;
    assert!(matches!(
        mixer.play(&foreign, VoiceOptions::default()),
        Err(MixError::RateMismatch { .. })
    ));
    let pcm = mixer.prepare_mono(&[0.5; 3])?;
    let one = mixer.prepare_mono(&[0.25])?;
    let held = mixer.play(&pcm, VoiceOptions::default())?;
    held.set_paused(true)?;
    assert!(matches!(
        mixer.play(&pcm, VoiceOptions::default()),
        Err(MixError::ActiveFrameLimit(4))
    ));
    let transient = mixer.play(&one, VoiceOptions::default())?;
    assert!(matches!(
        mixer.play(&one, VoiceOptions::default()),
        Err(MixError::VoiceLimit(2))
    ));
    assert_eq!(mixer.stats()?.active_frames, 4);
    close(sample(&mut out), [0.25; 2]);
    assert_eq!(mixer.stats()?.active_frames, 3);
    held.stop()?;
    let replacement = mixer.play(&pcm, VoiceOptions::default())?;
    assert_eq!(transient.stop(), Err(MixError::InactiveVoice));
    assert_eq!(held.set_volume(0.0), Err(MixError::InactiveVoice));
    close(sample(&mut out), [0.5; 2]);
    drop(out);
    assert!(replacement.is_finished());
    assert_eq!(replacement.stop(), Err(MixError::OutputClosed));
    assert_eq!(mixer.stats(), Err(MixError::OutputClosed));
    Ok(())
}

#[test]
fn decoded_impulses_are_resampled_with_a_post_conversion_cap() -> Result<(), Box<dyn Error>> {
    let (mixer, mut out) = AudioMixer::headless(
        RATE,
        MixerLimits {
            max_source_frames: 4,
            ..Default::default()
        },
    )?;
    let clip = wav(24_000, 1, &[16_384, 0]);
    let sound = mixer.prepare(clip.decode()?)?;
    assert_eq!(sound.frame_count(), 4);
    mixer.play(&sound, VoiceOptions::default())?;
    close(sample(&mut out), [0.5; 2]);
    close(sample(&mut out), [0.25; 2]);
    close(sample(&mut out), [0.0; 2]);
    close(sample(&mut out), [0.0; 2]);
    let clip = wav(24_000, 1, &[16_384, 0, 0]);
    assert!(matches!(
        mixer.prepare(clip.decode()?),
        Err(MixError::SourceFrameLimit(4))
    ));
    let clip = wav(96_000, 2, &[16_384, -8_192, 0, 0, 0, 16_384]);
    let sound = mixer.prepare(clip.decode()?)?;
    assert_eq!(sound.frame_count(), 2);
    mixer.play(&sound, VoiceOptions::default())?;
    close(sample(&mut out), [0.5, -0.25]);
    close(sample(&mut out), [0.0, 0.5]);
    Ok(())
}

#[test]
fn contended_device_block_is_silent_and_does_not_consume_prepared_input() -> Result<(), MixError> {
    let (mixer, mut output) = headless();
    let pcm = mixer.prepare_mono(&[0.5])?;
    let voice = mixer.play(&pcm, VoiceOptions::default())?;
    let shared = mixer.shared.upgrade().expect("live output");
    let control = shared.state.lock().expect("control lock");
    let mut block = [[1.0; 2]; 64];
    assert_eq!(output.device_block(&mut block), 0.0);
    assert_eq!(block, [[0.0; 2]; 64]);
    drop(control);
    assert_eq!(mixer.stats()?.missed_blocks, 1);
    assert_eq!(voice.position_frames()?, 0);
    close(sample(&mut output), [0.5; 2]);
    Ok(())
}

fn attach(channels: u16) -> Result<(EngineMix, rodio::mixer::MixerSource), MixError> {
    let count = NonZero::new(channels).expect("positive channel count");
    let rate = NonZero::new(RATE).expect("positive rate");
    let (sink, samples) = rodio::mixer::mixer(count, rate);
    let mix = EngineMix::attach(&sink, count, rate, MixerLimits::default())?;
    Ok((mix, samples))
}

#[test]
fn rodio_and_split_headless_blocks_match_across_live_changes_and_idle() -> Result<(), MixError> {
    let (engine, mut samples) = attach(2)?;
    let (control, mut out) = headless();
    assert!(samples.by_ref().take(128).eq([0.0; 128]));
    let mut impulses = [0.0; 193];
    for index in [0, 3, 63, 64, 92, 127, 128, 191, 192] {
        impulses[index] = 0.5;
    }
    let audio = control.prepare_mono(&impulses)?;
    let start = |mixer: &AudioMixer| {
        mixer.add_bus("world")?;
        mixer.set_volume("world", 0.75)?;
        mixer.play(
            &audio,
            VoiceOptions {
                bus: "world",
                volume: 0.5,
                spatial: Some(SpatialSource::new_2d([-1.0, 0.0], 1.0, 5.0)?),
            },
        )
    };
    let live = start(&engine.controller)?;
    let reference = start(&control)?;
    for block in 0..4 {
        for voice in [&live, &reference] {
            match block {
                1 => voice.set_spatial(Some(SpatialSource::new_3d([1.0, 0.0, 1.0], 1.0, 4.0)?))?,
                2 => voice.set_volume(1.0)?,
                3 => voice.stop()?,
                _ => {}
            }
        }
        let mut expected = [[0.0; 2]; 64];
        out.render_into(&mut expected[..7])?;
        out.render_into(&mut expected[7..])?;
        let actual: Vec<_> = samples.by_ref().take(128).collect();
        assert_eq!(actual.as_slice(), expected.as_flattened());
        assert_eq!(actual.iter().any(|&v| v != 0.0), block != 3);
    }
    assert_eq!(engine.controller.stats()?, control.stats()?);
    drop(samples);
    assert_eq!(engine.controller.stats(), Err(MixError::OutputClosed));
    Ok(())
}

#[test]
fn streaming_player_and_prepared_voices_share_one_master() -> Result<(), Box<dyn Error>> {
    let (engine, mut samples) = attach(2)?;
    let mixer = &engine.controller;
    let mut impulses = [0_i16; 192];
    for i in [0, 64, 128] {
        impulses[i] = 16_384;
    }
    let clip = wav(RATE, 1, &impulses);
    let stream = engine.play(clip.decode()?);
    let prepared = mixer.prepare(clip.decode()?)?;
    mixer.play(&prepared, VoiceOptions::default())?;
    mixer.set_volume(MASTER_BUS, 0.5)?;
    for (muted, expected) in [(false, 0.5), (true, 0.0), (false, 0.5)] {
        mixer.set_muted(MASTER_BUS, muted)?;
        let block: Vec<_> = samples.by_ref().take(128).collect();
        assert_eq!(block.len(), 128);
        close([block[0], block[1]], [expected; 2]);
        assert!(block[2..].iter().all(|&v| v == 0.0));
    }
    assert_eq!(mixer.stats()?.active_voices, 0);
    assert_eq!(stream.volume(), 1.0);
    Ok(())
}

#[test]
fn bus_pause_changes_at_block_boundaries_and_keeps_streams_live() -> Result<(), Box<dyn Error>> {
    // In-memory rodio sink. Change pause between channels of the first frame in each block.
    let (engine, mut samples) = attach(2)?;
    let mixer = &engine.controller;
    let mut impulses = [0_i16; 192];
    for i in [0, 64, 128] {
        impulses[i] = 16_384;
    }
    let clip = wav(RATE, 1, &impulses);
    let _stream = engine.play(clip.decode()?);
    let prepared = mixer.prepare(clip.decode()?)?;
    let voice = mixer.play(&prepared, VoiceOptions::default())?;
    mixer.set_volume(MASTER_BUS, 0.5)?;
    for (pause, expected, cursor) in [(true, 0.5, 64), (false, 0.25, 64), (false, 0.5, 128)] {
        let left = samples.next().expect("left channel");
        mixer.set_bus_paused(MASTER_BUS, pause)?;
        let right = samples.next().expect("right channel");
        close([left, right], [expected; 2]);
        assert!(samples.by_ref().take(126).eq([0.0; 126]));
        assert_eq!(voice.position_frames()?, cursor);
    }
    Ok(())
}

#[test]
fn device_channel_layout_preserves_right_only_sources_on_mono() -> Result<(), MixError> {
    for channels in [1, 2, 6] {
        let (engine, samples) = attach(channels)?;
        let mixer = &engine.controller;
        let impulse = mixer.prepare_stereo(&[[0.0, 1.0]])?;
        mixer.play(&impulse, VoiceOptions::default())?;
        let frame: Vec<_> = samples.take(channels.into()).collect();
        if channels == 1 {
            assert_eq!(frame, [0.5]);
        } else {
            assert_eq!(frame[..2], [0.0, 1.0]);
            assert!(frame[2..].iter().all(|&s| s == 0.0));
        }
    }
    Ok(())
}

#[test]
fn device_updates_begin_at_the_next_block_even_between_left_and_right() -> Result<(), MixError> {
    let (engine, mut samples) = attach(2)?;
    let mixer = &engine.controller;
    let mut impulses = [0.0; 193];
    for i in [0, 63, 64, 128, 192] {
        impulses[i] = 1.0;
    }
    let audio = mixer.prepare_mono(&impulses)?;
    let voice = mixer.play(&audio, VoiceOptions::default())?;

    assert_eq!(samples.next(), Some(1.0));
    voice.set_volume(0.25)?;
    assert_eq!(samples.next(), Some(1.0));
    assert!(samples.by_ref().take(124).eq([0.0; 124]));
    assert!(samples.by_ref().take(2).eq([1.0; 2]));
    assert!(samples.by_ref().take(2).eq([0.25; 2]));
    mixer.set_muted(MASTER_BUS, true)?;
    assert!(samples.by_ref().take(126 + 128).eq([0.0; 254]));
    assert_eq!(voice.position_frames()?, 192);
    mixer.set_muted(MASTER_BUS, false)?;
    assert!(samples.by_ref().take(2).eq([0.25; 2]));
    assert!(voice.is_finished());
    Ok(())
}

#[test]
fn full_mixer_accepts_exact_budgets_and_retires_samples_on_control_thread() -> Result<(), MixError>
{
    let limits = MixerLimits {
        max_buses: 64,
        max_voices: 256,
        max_source_frames: MAX_BLOCK_FRAMES,
        max_active_frames: 256 * MAX_BLOCK_FRAMES,
    };
    let (mixer, mut out) = AudioMixer::headless(192_000, limits)?;
    let buses: Vec<_> = (0..64).map(|i| format!("{i:064}")).collect();
    for bus in &buses {
        mixer.add_bus(bus)?;
    }
    assert_eq!(mixer.add_bus("extra"), Err(MixError::BusLimit(64)));
    let mut block = vec![[0.0; 2]; MAX_BLOCK_FRAMES];
    block[0] = [1.0, -0.5];
    block[MAX_BLOCK_FRAMES - 1] = [-1.0, 0.5];
    let audio = mixer.prepare_stereo(&block)?;
    for bus in buses.iter().cycle().take(256) {
        mixer.play(
            &audio,
            VoiceOptions {
                bus,
                volume: 1.0 / 256.0,
                spatial: None,
            },
        )?;
    }
    assert_eq!(mixer.stats()?.active_frames, limits.max_active_frames);
    assert!(matches!(
        mixer.play(&audio, VoiceOptions::default()),
        Err(MixError::VoiceLimit(256))
    ));
    block.fill([0.0; 2]);
    out.render_into(&mut block)?;
    assert_eq!(block.as_slice(), audio.frames.as_ref());
    assert_eq!(mixer.stats()?, MixerStats::default());
    assert_eq!(Arc::strong_count(&audio.frames), 257);
    mixer.play(&audio, VoiceOptions::default())?;
    assert_eq!(Arc::strong_count(&audio.frames), 2);
    mixer.stop_all()?;
    assert_eq!(Arc::strong_count(&audio.frames), 1);
    Ok(())
}
