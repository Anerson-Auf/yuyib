//! In-memory impulses only. Pass `--measure` for a repeatable CPU workload.

use std::{hint::black_box, time::Instant};

use yuyib_audio::{
    AudioListener, AudioMixer, MASTER_BUS, MixError, MixerLimits, SpatialSource, VoiceOptions,
};

fn main() -> Result<(), MixError> {
    let (mixer, mut output) = AudioMixer::headless(48_000, MixerLimits::default())?;
    mixer.add_bus("world")?;
    mixer.set_volume(MASTER_BUS, 0.5)?;
    mixer.set_volume("world", 0.5)?;
    let mut impulses = [0.0; 20];
    for start in [0, 4, 8, 12, 16] {
        impulses[start] = 1.0;
    }
    let audio = mixer.prepare_mono(&impulses)?;
    let source = SpatialSource::new_2d([-1.0, 0.0], 1.0, 5.0)?;
    let voice = mixer.play(
        &audio,
        VoiceOptions {
            bus: "world",
            spatial: Some(source),
            ..Default::default()
        },
    )?;

    let mut block = [[0.0; 2]; 4];
    let mut read = |action: &str, expected: [f32; 2]| -> Result<(), MixError> {
        output.render_into(&mut block)?;
        println!("{action:<16} L={:.4} R={:.4}", block[0][0], block[0][1]);
        assert_eq!(block[0], expected);
        assert!(block[1..].iter().all(|&frame| frame == [0.0; 2]));
        Ok(())
    };

    read("Слева", [0.25, 0.0])?;
    voice.set_volume(0.5)?;
    voice.set_position([0.0, 0.0, 3.0])?;
    mixer.set_listener(AudioListener::new_3d(
        [0.0; 3],
        [2.0, 0.0, 0.0],
        [0.0, 4.0, 0.0],
    )?)?;
    read("Справа вдали", [0.0, 0.0625])?;
    mixer.set_muted("world", true)?;
    read("Шина выключена", [0.0; 2])?;
    mixer.set_muted("world", false)?;
    read("Шина включена", [0.0, 0.0625])?;
    voice.stop()?;
    read("После остановки", [0.0; 2])?;
    assert_eq!(mixer.stats()?.active_voices, 0);

    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--measure")
    {
        for voices in [1, 64, 256] {
            measure(voices)?;
        }
    }
    Ok(())
}

fn measure(voices: usize) -> Result<(), MixError> {
    const FRAMES: usize = 48_000;
    let (mixer, mut output) = AudioMixer::headless(
        48_000,
        MixerLimits {
            max_voices: voices,
            max_source_frames: FRAMES,
            max_active_frames: FRAMES * voices,
            ..Default::default()
        },
    )?;
    let mut impulse = vec![0.0; FRAMES];
    impulse[0] = 0.5;
    impulse[FRAMES - 1] = -0.5;
    let audio = mixer.prepare_mono(&impulse)?;
    let mut block = [[0.0; 2]; 64];
    let mut times = [std::time::Duration::ZERO; 7];
    for elapsed in &mut times {
        for i in 0..voices {
            let x = if i % 2 == 0 { -2.0 } else { 2.0 };
            mixer.play(
                &audio,
                VoiceOptions {
                    volume: 1.0 / voices as f32,
                    spatial: Some(SpatialSource::new_3d([x, 0.0, -2.0], 1.0, 8.0)?),
                    ..Default::default()
                },
            )?;
        }
        let start = Instant::now();
        for index in 0..FRAMES / block.len() {
            if index % 10 == 0 {
                let x = index as f32 / 750.0;
                mixer.set_listener(AudioListener::default().at([x, 0.0, 0.0])?)?;
            }
            output.render_into(&mut block)?;
            black_box(&block);
        }
        *elapsed = start.elapsed();
        assert!(block.last().is_some_and(|v| v[0] < 0.0));
        assert_eq!(mixer.stats()?.active_voices, 0);
        assert_eq!(mixer.stats()?.clipped_samples, 0);
    }
    times.sort_unstable();
    println!(
        "Голосов {voices:>3}, кадров {FRAMES}, медиана {:.3} мс",
        times[3].as_secs_f64() * 1000.0
    );
    Ok(())
}
