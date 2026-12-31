# Массив текстур в Game2dScene

Статус `CodeOnly`. Приложение само назначает слои и владеет ресурсами WGPU. Привязка живёт в сцене, её нет в файле карты или в настройках редактора. Уже загруженные карты, спрайты, кадры анимации и сохранения продолжают использовать свои `TextureHandle`.

## Подключение

Каждый исходный тайл или атлас занимает один слой одинакового размера. Соберите `images` и `handles` в одном порядке. Подготовьте данные до записи кадра. Для публикации используйте один `TextureUploader::for_frame(frame, 8)` на устройство и храните его между загрузками. В приложении с `yuyib-render-texture` достаточно этих двух функций.

```rust
use yuyib_2d::TextureHandle;
use yuyib_game_2d::Game2dScene;
use yuyib_image::DecodedImage;
use yuyib_render::RenderFrame;
use yuyib_render_texture::{
    PreparedTextureArrayUpload, TextureArrayError, TextureArrayLimits,
    TextureSamplingPreset, TextureUploader,
};

fn prepare(images: &[DecodedImage]) -> Result<PreparedTextureArrayUpload, TextureArrayError> {
    let layers: Vec<_> = images.iter().map(|img| (img.texture(), img.pixels())).collect();
    PreparedTextureArrayUpload::rgba8(
        &layers,
        TextureSamplingPreset::PixelArt.sampler(),
        TextureArrayLimits::default(),
    )
}

fn publish(
    scene: &mut Game2dScene,
    frame: &RenderFrame<'_>,
    uploader: &mut TextureUploader,
    handles: &[TextureHandle],
    prepared: &PreparedTextureArrayUpload,
) -> Result<(), Box<dyn std::error::Error>> {
    let gpu = uploader.upload_array(prepared)?;
    scene.bind_texture_array(frame, handles, gpu.view().texture(), gpu.sampler())?;
    Ok(())
}
```

После вызова `publish` достаточно `scene.render(frame, world)?`. На низком уровне используйте тот же массив в `SpriteRenderer`.

```rust
let texture = renderer.bind_texture_array(&handles, gpu.view().texture(), gpu.sampler())?;
let mut batch = texture.prepare(draws)?;
batch.clip = Some(SpriteClipRect2d::new(0, 0, 640, 360));
let stats = renderer.draw(frame, camera, &texture, &batch)?;
```

`PixelArt` выбирает ближайший пиксель. Для уменьшения замените его на `Balanced`. Мипы строятся внутри каждого слоя, с учётом цветового пространства и альфы. Внутри одного слоя фильтрация соседних регионов атласа всё ещё требует отступов. Пример создаёт контрольный массив напрямую через WGPU, чтобы сравнить с теми же данными в одиночных D2 без дополнительной зависимости пакета.

## Порядок и ограничения

- Один массив занимает одно место в `TextureCacheConfig2d`. Лимит по умолчанию 256 физических текстур. Привязка не ставит пиксели в очередь и не списывает байты с бюджета загрузки декодированных D2. Загрузку массива планирует вызывающая сторона.
- От 1 до `min(256, max_texture_array_layers)` уникальных идентификаторов на привязку. Сцена, массив и sampler используют одно устройство. Поддержаны `Rgba8Unorm` и `Rgba8UnormSrgb` с `sample_count = 1`, `TEXTURE_BINDING`, прямой или непрозрачной альфой, обычным sampler и синхронной проверкой WGPU. Не вызывайте `destroy` у привязанной текстуры.
- Стандартные `TextureArrayLimits` ограничивают подготовку стороной 8192, 256 слоями, 64 МиБ данных с мипами и 128 МиБ с выравниванием строк. Привязка готовой текстуры не копирует её содержимое. Она проверяет формат и слои, но по сырым ресурсам WGPU нельзя определить представление альфы.
- `TextureArrayBindError2d` различает занятый идентификатор, полный кэш и ошибку `SpriteArrayError2d`. Отказ не публикует часть массива. `remove_texture` для любого слоя снимает все его привязки. Если изменился порядок слоёв, заново подготовьте батчи.
- Порядок задаёт `SpriteDraw::layer`, при равенстве тайлы рисуются до спрайтов. Объединяются только соседние элементы одного массива. Последовательность массив, D2, массив требует трёх вызовов. `prepare_ordered_run` читает начало упорядоченного снимка до первой смены текстуры. Обычный `prepare` стабильно сортирует вход и отклоняет чужие регионы.
- Стандартный `DrawBudget2d` допускает 65 536 тайлов, 65 536 спрайтов и 2 048 вызовов за кадр. Пример задаёт 12 000 тайлов и 2 спрайта. Для чередующихся D2 разрешены 12 002 вызова, для массива один. Счётчик `draw_calls` берётся из реально записанных команд.
- В текущем формате экземпляр занимает 56 байт, включая индекс слоя. При превышении `max_buffer_size` после отсечения `draw_prepared_batches` вернёт `SpriteRenderError::TooManySprites` до записи команд.

## Воспроизведение

```powershell
cargo +1.101.0 run --locked --release -j 1 -p yuyib-game-2d --example sprite_array_2d -- --check
cargo +1.101.0 test --locked -j 1 -p yuyib-game-2d --test scene_array_offscreen -- --ignored --test-threads=2
cargo +1.101.0 test --locked -j 1 -p yuyib-render-2d --lib offscreen_array -- --ignored --test-threads=2
```

На карте 1024×1024 с отрицательным началом видны 10 800 прямоугольных тайлов и два полупрозрачных спрайта. В первом кадре 1920×1080 чередование 16 текстур даёт 10 802 вызова D2 и один D2Array. Это сценарий частой смены ресурса. Для одного общего атласа D2 также возможен один вызов.

Шесть кадров проверяют восемь ориентаций, удаление тайла, смену слоя и отражения, сдвиг камеры, уменьшение до 640×360, undo, redo и возврат к 1080p. D2 и D2Array должны совпасть побайтно. Допуск независимого расчёта на CPU составляет две единицы RGBA8 на канал с учётом sRGB и округления при смешивании. Индекс карты строится один раз и локально обновляет восемь клеток за четыре операции. Отдельные тесты проверяют от 1 до 256 слоёв, смешанные привязки, клип и выбор мипов.

Без `--check` пример измеряет исходный кадр после 12 прогревочных итераций. Медиана и p95 за 60 повторов измерены по часам CPU. Раздельно выводятся извлечение из ECS, запись кадра, завершение и отправка команд, ожидание устройства и общий интервал. Чтение пикселей, начальная загрузка и первая индексация в него не входят. Это локальные замеры с одним кадром в очереди.

Один прогон на Windows с GeForce RTX 4080 SUPER, Rust 1.101.0, профиль release. В таблице общий интервал в мс. Производительность зависит от адаптера, нагрузки и порядка текстур. Замеры не задают норматив кадра.

| Бэкенд и драйвер | D2 медиана | D2 p95 | D2Array медиана | D2Array p95 |
| --- | ---: | ---: | ---: | ---: |
| Vulkan 610.88 | 3,695 | 4,222 | 1,192 | 1,387 |
| DX12 32.0.16.1088 | 4,690 | 5,786 | 1,041 | 1,390 |

У всех шести пар кадров DX12 и Vulkan совпали 8 755 200 пикселей. Максимальное расхождение с расчётом на CPU составило одну единицу на канал.

Для побайтной сверки на Windows запустите в новой сессии PowerShell. Проверьте имена фактически выбранных адаптеров в выводе. Пример создаёт новый каталог и сохраняет линейный RGBA8 без заголовка, построчно сверху вниз.

```powershell
cargo +1.101.0 run --locked --release -j 1 -p yuyib-game-2d --example sprite_array_2d -- --capture target/tiles-vk
$previous = $env:VK_LOADER_DRIVERS_DISABLE
try {
    $env:VK_LOADER_DRIVERS_DISABLE = '*'
    cargo +1.101.0 run --locked --release -j 1 -p yuyib-game-2d --example sprite_array_2d -- --capture target/tiles-dx
} finally {
    $env:VK_LOADER_DRIVERS_DISABLE = $previous
}
foreach ($shot in 'home','edit','pan','undo','redo','restored') {
    $vk = Get-FileHash "target/tiles-vk/$shot.rgba"
    $dx = Get-FileHash "target/tiles-dx/$shot.rgba"
    if ($vk.Hash -ne $dx.Hash) { throw "Mismatch $shot" }
}
```
