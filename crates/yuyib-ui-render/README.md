# Иконки и изображения Native UI

`Widget::image` хранит ключ `UiImageId`. Подготовьте RGBA8 до кадра, сохраните копию реестра для обновлений и передайте его в `ApplicationUi` с функцией `ui` крейта `yuyib-app`.

```rust
use yuyib_app::ApplicationUi;
use yuyib_ui::{LayoutKind, Size, UiBuilder, UiImageId, Widget, WidgetId};
use yuyib_ui_render::UiImages;

let key = UiImageId::new(1);
let icons = UiImages::default();
icons.insert_rgba8(key, Size::new(2, 1), &[13, 96, 188, 255, 0, 0, 0, 0])?;
let tree = UiBuilder::new(WidgetId::from_key("tools"), LayoutKind::Row)
    .child(Widget::image(WidgetId::from_key("folder"), key))
    .build()?;
let ui = ApplicationUi::new(tree).with_images(icons.clone());
```

Строки идут сверху вниз без отступов, альфа прямая. По умолчанию используется линейное цветовое пространство и ближайший тексель. Для sRGB или билинейной фильтрации есть `insert_rgba8_with_options`. Реестр не читает файлы и не декодирует PNG.

## Кадр и порядок

1. Для готового окна подключите `ApplicationUi`. Вне окна вызовите `render_to_frame` с полным кадром. Без `with_images` сохраняется прежняя отрисовка фона. При подключённом реестре отсутствие видимого ключа даёт `UiImageError::Missing`.
2. В собственном проходе передайте дерево и раскладку в `UiPaintList::extract`. Вызовите `UiRenderer::draw_paint_list` или `draw_paint_list_with_text` для своих глифов. Фон идёт перед изображением, рамка поверх него. Следующий узел может перекрыть предыдущий. Ползунок идёт после содержимого, рамка фокуса после дерева.
3. Для отдельного слоя есть `UiRenderer::draw_images` с `UiImageDrawList`. Полная область `original_bounds` задаёт UV, пересечение областей прокрутки ограничивает scissor. Координаты отсчитываются от начала текущего viewport.
4. Размер раскладки логический. `UiScale` округляет общие грани один раз. С адаптером Winit режим `PhysicalPixels` задаёт масштаб 1, `LogicalPixels` отслеживает масштаб окна. Без адаптера для приложения доступен `with_scale`.

## Обновление и пределы

Повторная вставка того же ключа с изменёнными пикселями или параметрами инвалидирует только его. Одинаковые данные повторно не загружаются. В режиме отрисовки по запросу после замены запросите кадр. `remove` и `clear` освобождают исходники, устаревшие привязки удаляются на следующем проходе с реестром. `invalidate_images` сбрасывает GPU-кэш без потери исходников. При смене устройства или формата приложение пересоздаёт ресурсы. Низкоуровневый рендерер возвращает `IncompatibleTarget`.

По умолчанию `UiImageLimits` допускает 256 ключей, до 4096 текселей по каждой оси и 64 МиБ исходных пикселей суммарно. Действует также предел устройства. За кадр одного `UiRenderer` разрешены 64 загрузки и 16 МиБ суммарно по всем его проходам. Крупную текстуру можно зарегистрировать, но для первой публикации нужен достаточный бюджет кадра. `UiRenderLimits` отдельно ограничивает число прямоугольников и изображений, по 100 000 каждого вида.

Неверная длина, размеры или превышение ёмкости сохраняют предыдущие данные. Перед первой загрузкой проверяется весь видимый набор. При ошибке бюджетов проход ничего не рисует. `UiPaintStats` возвращает число видимых иконок, загрузок и переданных байтов.

## Проверка без окна

```sh
cargo run --locked -p yuyib-ui-render --example textured_ui
cargo test --locked -p yuyib-ui-render --lib -- --include-ignored
cargo test --locked -p yuyib-app --features ui-text --lib textured_ui_tests -- --include-ignored
```

[Пример](examples/textured_ui.rs) проверяет пиксели двух размеров панели на Vulkan или DX12. Три кадра дают 3, 0 и 1 загрузку. Тест перекрытия глифов на Windows использует Segoe UI.

[Галерея](../yuyib/examples/native_ui_gallery.rs) использует тот же проход через `ApplicationUi`. Для проверки без окна выполните `cargo test --locked -p yuyib --no-default-features --features ui --example native_ui_gallery -- --include-ignored`.

Целевой режим редактора `CodeOnly`. Ключи и источники задаёт хост в Rust. Настройка через инспектор и запись в сцену не предусмотрены.
