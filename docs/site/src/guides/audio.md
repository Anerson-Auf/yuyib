# Audio: загрузка и воспроизведение

> **Статус:** Experimental  
> **Crate / module:** `yuyib::audio` (`yuyib-audio`)  
> **Backend:** rodio 0.22.2 / системное output device

Приложение хранит один `AudioEngine` для вывода звука через системное
устройство. Для тестов и обработки в памяти у `AudioMixer::headless`
есть выход в стереобуфер. В обоих случаях доступны именованные шины,
пространственные источники и счётчики работы микшера.

## Быстрый пример

Сначала загрузите bounded encoded data, затем явно откройте output device:

```rust,no_run
use yuyib::audio::{AudioClip, AudioEngine, AudioLoadLimits};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let limits = AudioLoadLimits::new(2 * 1024 * 1024)?;
    let clip = AudioClip::load_file("assets/click.ogg", limits)?;
    let engine = AudioEngine::open_default()?;

    // Fire-and-forget: воспроизведение продолжается до конца clip или drop engine.
    engine.play_one_shot(&clip)?;

    // Управляемый экземпляр: handle нужно сохранить.
    let sound = engine.play_clip(&clip)?;
    sound.set_volume(0.5)?;
    sound.pause();
    sound.resume();
    sound.stop();
    Ok(())
}
```

При drop `AudioEngine` завершаются все sounds его mixer. Drop управляемого
`AudioPlaybackHandle` останавливает только этот экземпляр. `play_one_shot`
отсоединяет временный control handle, но звук всё равно зависит от engine.

## Lifecycle: source, decode и device

| Шаг | API | Что происходит |
|---|---|---|
| Прочитать bounded source | `AudioClip::load_file` / `from_bytes` | сохраняются immutable encoded bytes |
| Декодировать без device | `AudioClip::decode` | создаётся `DecodedAudio` |
| Открыть output | `AudioEngine::open_default` | выбирается системное устройство |
| Подключить к mixer | `AudioEngine::play` | начинается playback decoded source |
| Короткий common path | `AudioEngine::play_clip` | decode + play |

Такое разделение позволяет проверять source validation и decoder в headless
environment. Открытие output device остаётся отдельной fallible operation.
Backend может подобрать другую поддерживаемую output configuration того же
default device.

## Поддерживаемые форматы

- WAV/PCM;
- MP3;
- Ogg Vorbis;
- FLAC.

MP4/AAC, recording, noise/dither и generic all-codecs bundle не включены.
Формат определяется по содержимому, а не extension. Повреждённый файл или
disabled codec возвращает `AudioDecodeError::Backend`.

## Resource limits и untrusted input

`AudioLoadLimits::new(max_encoded_bytes)` отклоняет ноль. `from_bytes`
проверяет длину до сохранения input. `load_file` сначала проверяет metadata,
затем читает stream с hard cap `max + 1`: файл, выросший после metadata check,
не обойдёт budget.

Лимит относится только к **encoded bytes**. Он не ограничивает decoded
duration, sample count, decoder CPU time, playback queue time или внутреннюю
память codec. Для пользовательского media host обязан добавить duration и
content-trust policy.

## Пауза игрового мира

В [«Дальнем свете»](beacons-2d.md#звуки-острова) шаги, мост и маяки
звучат через шину `island`, щелчки меню через `hud`. При паузе
`set_bus_paused("island", true)` останавливает позиции голосов с начала
следующего блока. Если в это время нажать кнопку, щелчок останется слышен.
После снятия паузы мир продолжит звучать с прежней позиции.

```rust
use yuyib::audio::{AudioMixer, MixerLimits, VoiceOptions};

# fn main() -> Result<(), yuyib::audio::MixError> {
let (mixer, mut out) = AudioMixer::headless(48_000, MixerLimits::default())?;
mixer.add_bus("island")?;
mixer.add_bus("hud")?;
let sound = mixer.prepare_mono(&[0.25, 0.125])?;
let options = |bus| VoiceOptions { bus, ..Default::default() };
let world = mixer.play(&sound, options("island"))?;
mixer.set_bus_paused("island", true)?;
let click = mixer.play(&sound, options("hud"))?;
let mut block = [[0.0; 2]; 2];
out.render_into(&mut block)?;
assert!(click.is_finished());
assert_eq!(world.position_frames()?, 0);
mixer.set_bus_paused("island", false)?;
out.render_into(&mut block)?;
assert!(world.is_finished());
# Ok(())
# }
```

| Управление | Влияние на позицию |
| --- | --- |
| `set_muted` | Продолжает движение без звука |
| `set_bus_paused` | Останавливает подготовленные голоса на шине, в том числе запущенные во время паузы |
| `AudioVoice::set_paused` | Независимо удерживает отдельный голос, пока его явно не возобновят |
| `AudioPlaybackHandle::pause` | Останавливает отдельный поток, запущенный через `AudioEngine::play` |

`MASTER_BUS` управляет общей громкостью и приглушением, включая
потоковое воспроизведение. Пауза мастер-шины распространяется на все
подготовленные голоса. Для потоков используйте собственные handles.
Приостановленные голоса сохраняют место в лимитах микшера.

Для карты используйте `AudioListener::new_2d` с координатами героя и
направлением вправо. У источника `SpatialSource::new_2d` задайте радиусы
полной громкости и тишины в тех же координатах. Между радиусами звук
затухает линейно. У источников без позиции сохраняется стереопанорама.

## API

| Задача | Type / method |
|---|---|
| Ограничить source bytes | `AudioLoadLimits` |
| Хранить encoded clip | `AudioClip` |
| Получить device-independent samples | `DecodedAudio` |
| Владеть output stream/mixer | `AudioEngine` |
| Pause/resume/stop/volume | `AudioPlaybackHandle` |

Полные signatures и errors: [`yuyib_audio`](../api/yuyib_audio/index.html).

## Limits & Caveats

- Поддерживается устройство вывода по умолчанию. Выбор из списка,
  захват звука и автоматическая смена устройства не реализованы.
- У подготовленных голосов и шин линейная громкость лежит в диапазоне
  от 0 до 4. После сведения выход ограничен диапазоном от −1 до 1.
  Число ограниченных сэмплов доступно в `mixer.stats()?.clipped_samples`.
- При занятости микшера поток устройства отдаёт блок тишины и учитывает
  пропуск в `missed_blocks`. Позиции подготовленных голосов сохраняются.
- Открытие устройства может завершиться с `AudioOutputError`. Загрузка,
  декодирование и проверка микшера доступны и на машине без аудиовыхода.

## См. также

- [Assets и импорт](../concepts/assets.md)
- [Background tasks](tasks.md)
- [Limits & Compatibility](../reference/limits-and-compatibility.md)

