# Что делать, если текстуры в `SceneView2d` перестали загружаться

Если спрайт пропал, сначала проверьте `draw.stats.pending_textures`.
Ноль означает, что очередь пуста. Если изображения ещё ждут, посмотрите
на `draw.uploads_blocked`. При `true` кэш заполнен, и повторная отрисовка
сама по себе очередь не продвинет.

## Как освободить место

Поставьте изображения в очередь через [`Game2dScene::queue_texture`](game-2d-scene.md)
до передачи сцены в слой. В этом примере игра сообщает слою, какой старый
атлас уже можно убрать. Код для `src/lib.rs` использует возможности
`app` и `two-d-runtime` пакета `yuyib`.

```rust,no_run
use std::{cell::Cell, rc::Rc};
use yuyib::{
    app::{ViewError, ViewLayers, ViewRect},
    ecs::prelude::World,
    game_2d::Game2dScene,
    two_d::TextureHandle,
    views::SceneView2d,
};

pub fn add_map(
    layers: &mut ViewLayers<World>,
    scene: Game2dScene,
) -> Result<Rc<Cell<Option<TextureHandle>>>, ViewError> {
    let retired = Rc::new(Cell::new(None));
    let slot = Rc::clone(&retired);
    let view = SceneView2d::new(scene).on_draw(move |mut draw| {
        if draw.uploads_blocked {
            let stats = draw.stats;
            eprintln!("В очереди {}, в кэше {}", stats.pending_textures, stats.resident_textures);
            let Some(old) = slot.take() else { return };
            if !draw.remove_texture(old) {
                eprintln!("Сцена не знает текстуру {old:?}");
            }
        }
    });
    layers.add("map", ViewRect::FULL, view)?;
    Ok(retired)
}
```

Сохраните результат `let retired = add_map(&mut layers, scene)?;`.
Если очередь уже остановилась, при смене уровня в обработчике
`Application::on_window_event` выполните `retired.set(Some(old));` и
`ctx.request_redraw();` один раз. В режиме `RenderLoop::OnDemand` этот
кадр нужен, чтобы обработчик `on_draw` получил сигнал. В примере есть
место для одного идентификатора. Повторный `set` заменяет предыдущий.

`on_draw` получает `SceneDraw2d` только после успешной записи команд слоя.
Пропущенный снимок и ошибка отрисовки этого слоя вызова не дают.
Ждать завершения GPU не нужно. Записанные команды сохраняют привязки,
а со следующего кадра спрайты уже не должны использовать старый атлас.

## Когда нужен следующий кадр

Пусть `Game2dSceneConfig::texture_cache` задан через
`TextureCacheConfig2d::new(2, 12, 4)?`. В очереди три изображения RGBA8
размером 1×1. В кэше два места, очередь вмещает 12 байт, за кадр
загружается 4 байта. Счётчики и флаг в таблице сняты **до** удаления,
а запрос следующего кадра определяется **после** него.

| Кадр | `uploaded_textures` | `resident_textures` | `pending_textures` | `uploads_blocked` | Запрос от слоя |
|---|---:|---:|---:|---|---|
| 1. Исчерпан лимит байтов за кадр | 1 | 1 | 2 | `false` | Да |
| 2. Кэш заполнен, обе текстуры нужны | 1 | 2 | 1 | `true` | Нет, дождитесь смены уровня |
| 3. Игра запросила кадр, обработчик освободил место | 0 | 2 | 1 | `true` | Да |
| 4. Загрузилась последняя текстура | 1 | 2 | 0 | `false` | Нет |

В собственном цикле проверяйте [`ViewLayers::needs_redraw()`](scene-views.md)
после успешного `draw`. Учитываются все отрисованные слои.
`Application` делает это сама. Безусловный `request_redraw()` при непустой
очереди заставит приложение рисовать одинаковые кадры при полном кэше.

## Частые ошибки

- `uploaded_bytes` может превышать `upload_bytes_per_frame`. Первое изображение
  за кадр разрешено загрузить целиком. Лимит `max_pending_bytes` строгий.
  При `TextureQueueError2d::PendingBytesExceeded` изображение в очередь не попало.
- `missing_texture_draws` считает пропущенные отрисовки. Если очередь пуста,
  проверьте, какой идентификатор передали в `queue_texture` и какой хранит спрайт.
  `budget_limited_draws` указывает на отдельный лимит вызовов отрисовки.
- `remove_texture` для ожидающего изображения отменяет его загрузку.
  Удаление любого слоя массива освобождает весь массив. Не выбирайте
  текстуру для удаления только по числу занятых мест.
- Кэш сцены и [`Assets<Texture>`](assets.md) независимы. Удаление из кэша
  сохраняет поколение `TextureHandle`. Успешный `Assets::remove` меняет
  поколение в хранилище, но оставляет запись в GPU-кэше. Для её удаления
  сохраните исходный идентификатор, даже если его индекс уже занят заново.
