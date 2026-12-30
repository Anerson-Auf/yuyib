# Инерция ScrollView

Инерция выключена по умолчанию. Для `ApplicationUi` с адаптером Winit включите её до или после `with_winit_input`.

```rust
use std::time::Duration;
use yuyib_app::ApplicationUi;
use yuyib_ui::UiScrollInertia;

let policy = UiScrollInertia::new(Duration::from_millis(180), 240)?;
let ui = ApplicationUi::new(tree)
    .with_scroll_inertia(policy)
    .with_winit_input(adapter, on_response);
```

Колесо сразу перемещает содержимое. После этого скорость равномерно снижается до нуля. Дополнительный путь равен принятому перемещению с учётом оставшегося пути в ту же сторону. Смена направления или области прокрутки сбрасывает остаток. Движение останавливается у края. Значения по умолчанию составляют 180 мс и до 240 единиц раскладки. `UiScrollInertia::new` принимает положительные значения до 2 секунд и 4096 единиц. За пределами диапазона возвращается `UiScrollInertiaError`.

`ApplicationUi` учитывает масштаб окна и дробные значения `PixelDelta`. Кадр с пиксельными событиями устройства обрабатывается без дополнительной инерции. Потеря фокуса, выход указателя, захват ползунка, изменение размера или дерева прекращают движение. `stop_scroll` сохраняет настройку, `set_scroll_inertia(None)` её отключает.

## Собственный цикл

1. Для `ApplicationUi` передайте событие в `handle_window_event`. Если результат `true`, запросите кадр. До `render_to_frame` вызовите `update_input` с физическим размером поверхности и временем с предыдущего кадра. Результат `true` означает, что нужен ещё один кадр. Штатный `Application` делает это сам.
2. Для `ViewState` включите `set_scroll_inertia(Some(policy))`. Передайте колесо через `route`. Пока у активного слоя есть `input().scroll_inertia_target()`, на следующих кадрах вызывайте `view.advance_scroll(delta)`. Изменение целого смещения обновляет видимый диапазон. Прокрутка меню не передаётся базовому слою.
3. Для `UiInputState` включите ту же настройку и вызовите `handle_scroll_input`. Начиная со следующего кадра передавайте `delta` в `advance_scroll`. После `UiAction::Scrolled` пересоберите видимые строки и раскладку. Пока `scroll_inertia_target()` возвращает ключ, продолжайте кадры даже при нулевом изменении целого смещения.

[Пример](examples/scroll_inertia.rs) прокручивает `UniformList` из 100 000 записей. При высоте строки 24 px и области 120 px одновременно смонтировано до восьми строк. Начальный импульс 72 px даёт итоговое смещение 144 px.

```sh
cargo run --locked -p yuyib-ui --example scroll_inertia
cargo test --locked -p yuyib-ui --lib
cargo test --locked -p yuyib-app --features ui --lib textured_ui_tests -- --include-ignored
```

Целевой режим редактора `CodeOnly`. Политику движения выбирает хост в Rust. См. также [изображения и обрезку](../yuyib-ui-render/README.md).
