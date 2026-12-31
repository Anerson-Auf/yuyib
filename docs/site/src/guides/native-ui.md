# Нативный UI

> **Статус:** Experimental  
> **Crate / module:** `yuyib::ui`, `yuyib::ui_render`, `yuyib::ui_text`

`yuyib-ui` описывает дерево интерфейса с постоянными `WidgetId`,
палитрой и правилами размеров. Одну раскладку используют ввод,
отрисовка WGPU и [Windows UI Automation](native-text-layout.md#windows-ui-automation).

Для панели с командами, прокруткой и обновляемыми данными начните с
[`ApplicationUi::from_components`](native-components.md#панель-в-application).
Для ручного управления используйте `UiBuilder` или `ChildrenBuilder`,
`layout` и `handle_input`. Доступны `Row`, `Column`, `Absolute` и размеры
`Auto`, `Points`, `Fill`. При попадании мыши верхним считается последний
соседний элемент. Клик срабатывает, если указатель при нажатии и
отпускании находится на одной кнопке.

`handle_keyboard_input` перемещает фокус по Tab и Shift+Tab в порядке
рисования, пропуская отключённые элементы. Enter и пробел активируют
кнопки, флажки и переключатели. Текущий фокус хранит
`UiInputState::focused`. В [панели поиска](native-components.md#поиск-по-слоям-в-windows)
длинный список занимает один шаг Tab. Внутри списка работают стрелки,
Page Up, Page Down, Home и End.

Полный API: [нативный UI](../api/yuyib_ui/index.html).

`yuyib::ui_render` рисует прямоугольники и изображения в `RenderFrame`.
Для изображений передайте `UiImages` через `ApplicationUi::with_images`.
Порядок отрисовки хранит `UiPaintList`. Для своего прохода получите
прямоугольники из `extract_draw_list`, а координаты изображений из
`extract_image_draw_list`. В этом случае согласуйте область рендера и DPI.

## Живая галерея

```text
cargo run -p yuyib --example native_ui_gallery
```

Пример показывает текущий набор готовых элементов: `Container`, `Label`,
`Button`, `Image` (`UiImageId`; фон как stand-in), `ScrollView` (колесо /
thumb drag / track click), три вида раскладки и размеры `Auto`, `Points`,
`Fill`. `ApplicationUi::with_visual_style` настраивает thumb. Кнопки можно
нажимать мышью и клавиатурой; полученные действия печатаются в терминал.
Текстовые поля и GPU texture sampling для Image в примере не имитируются.

## Текст в готовом Application UI

`ApplicationUi::with_text` — готовый путь для подписей и кнопок. Он
принимает явный источник шрифта или набор `FontSource::Set`, измеряет содержимое и собирает
все подписи кадра в один текстовый GPU-проход. Поэтому `Auto` учитывает текст
и внутренние отступы, а обычное окно с интерфейсом не делает отдельный GPU-вызов
на каждую букву или кнопку. В готовом пути текст рисуется поверх фонов UI;
нестандартный порядок проходов остаётся низкоуровневой задачей.

```rust,no_run
use yuyib::{
    app::{ApplicationUi, NativeUiTextConfig},
    ui::{LayoutKind, UiBuilder, Widget, WidgetId},
    ui_text::FontSource,
};

let tree = UiBuilder::new(WidgetId::from_key("root"), LayoutKind::Column)
    .child(Widget::label(WidgetId::from_key("title"), "Загрузка"))
    .child(Widget::button(WidgetId::from_key("cancel"), "Отмена"))
    .build()?;
let ui = ApplicationUi::new(tree).with_text(
    NativeUiTextConfig::new(FontSource::file("assets/fonts/Inter-Regular.ttf")),
)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Шрифт не подбирается из Windows автоматически. Для готовой игры положите его
в ресурсы приложения и используйте `FontSource::bytes`; путь в примере удобен только для
разработки. Настройки размера, атласа и лимитов GPU находятся в одном
`NativeUiTextConfig`. Низкоуровневые `TextEngine`, `TextRasterizer` и
`TextGlyphRenderer` остаются доступны, когда нужен собственный порядок
проходов или нестандартная графика.

## Limits & Caveats

За окно Winit, подключение системных служб и обновление модели отвечает
хост. В обычном `layout` размер `Auto` опирается на `WidgetStyle::min_size`.
Для собственного текста, иконок или другой
измеряемой разметки есть низкоуровневый `layout_with_measurer`: реализация
`UiMeasurer` получает label/button и доступный размер родителя, возвращает
размер содержимого, а движок добавляет внутренние отступы и оставляет приоритет у
`Points`/`Fill`. Ошибка измерения возвращается вместе с `WidgetId`, а не
теряется в строке.

`ScrollView` — ограниченная вертикальная область с ровно одним `Column`-child.
Задайте viewport через constraint самого `ScrollView`, а content height — через
constraint column. `layout_with_input_state` применяет retained offset из
`UiInputState`; `handle_scroll_input` ограничивает его диапазоном
`0..=max(0, content_h - viewport_h)`. Потомки получают clip viewport: они не
попадают в pointer hit-test вне него; `yuyib-ui-render` передаёт этот clip в
CPU intersection и WGPU scissor; `ApplicationUi::with_text` применяет тот же
`UiLayout::clip` к glyph pass через `TextClipRect`. При overflow input-aware
extract рисует вертикальный thumb (`UiVisualStyle::scroll_thumb`, геометрия
`vertical_scroll_thumb_bounds`). **Thumb drag** и **клик по track** идут через
`handle_input` с захватом указателя и шириной `SCROLL_THUMB_HIT_THICKNESS`.
Вложенные `ScrollView` пересекают области отсечения.
`ApplicationUi::with_scroll_inertia` включает инерцию колеса. Трекпад
останавливает её даже при движении меньше логического пикселя. Дробные
части следующих импульсов складываются до видимого смещения.

При замене строк сохраняйте ID области прокрутки, её корневого элемента
содержимого и ближайшей родительской области прокрутки. Изменение любого
из этих ключей останавливает инерцию. Если вы меняете данные, оставляя
те же три ключа, для явной остановки вызовите `ApplicationUi::stop_scroll`.
Для длинного списка используйте
[`UniformList::keyed_rows`](native-components.md#сохранение-позиции-по-ключу).

Для ввода текста, выделения и IME подключите
[`NativeTextInput`](native-text-layout.md) на уровне приложения.

`yuyib::input::WinitUiAdapter` — мост Winit: он буферизует курсор, левую
кнопку мыши, колесо мыши, Tab/ShiftTab/Enter/Space и потерю фокуса, затем выдаёт
упорядоченные `UiResponse` на выбранной приложением границе кадра.
`UiDpiPolicy` задаётся явно: физические пиксели либо переданный масштаб
логических пикселей. Для высокоуровневого пути используйте
`ApplicationUi::with_winit_input(adapter, on_response)`: приложение выдаёт
ответы на границе кадра. Внешний вид прямоугольников настраивается через
`ApplicationUi::with_visual_style(UiVisualStyle)` (border / focus outline /
scroll thumb). События приходят в порядке поступления до пользовательского
`on_render`, затем рисуется UI поверх результата. Для собственной политики
событий используйте `on_window_event`. Пример подключения кнопок к данным
есть в [руководстве по диалогам](dialogue-assets.md).

Текущий GPU-мост рисует заполненные прямоугольники, внутренние границы и
контур фокуса. `UiClipRect` добавляет одну явную прямоугольную область
отсечения на проход: `extract_draw_list_clipped` и
`extract_draw_list_with_input_clipped` обрезают фон, границы и фокус на CPU,
а затем передают ограниченный WGPU scissor-прямоугольник. Удобный путь —
`UiRenderer::draw_clipped`; `UiInputRenderOptions::with_clip` делает то же
для рисования с вводом. Пустая либо целиком внешняя область не создаёт GPU
команду и не расходует `UiRenderLimits`. Прямой создатель `UiDrawList` может
задать `UiRectangle::clip`; рендерер ограничит его поверхностью до вызова
WGPU, поэтому отрицательные, пустые и внешние значения не приводят к panic.

Текст, изображения и ползунок в `ApplicationUi` учитывают видимую
область прокрутки. Прямоугольный проход не поддерживает скругления.

`UiVisualStyle` добавляет необязательные внутренние границы и контрастный
контур клавиатурного фокуса. Если это нужно, используйте
`extract_draw_list_with_input` или `UiRenderer::draw_with_input`; старые
`extract_draw_list`/`draw` намеренно рисуют только фон для совместимого
явного поведения. Границы и контуры фокуса учитываются в `UiRenderLimits`.

`yuyib::ui_text` — слой ограниченного формирования и измерения текста.
`TextEngine` принимает явные байты, путь или `FontSet` с резервными
шрифтами. Системные шрифты автоматически не сканируются. `cosmic-text`
даёт глифы в визуальном порядке, диапазоны UTF-8, строки, признаки RTL
и метрики в пределах лимитов шрифта, текста, строк и глифов.
`TextLayoutOptions` задаёт размер, перенос и выравнивание.

Полный API: [формирование текста](../api/yuyib_ui_text/index.html).

`yuyib::ui_text_render` растеризует сформированные идентификаторы глифов через
кэш Swash из `cosmic-text` в ограниченный повторяемый RGBA8-атлас.
`TextRasterizer` возвращает пиксели атласа и упорядоченные UV-`TextQuad`;
пробелы попадают в кэш без квадрата. Байты/источник шрифта обязаны точно
совпадать с источником `TextEngine`, чтобы номера граней не менялись.
`TextGlyphRenderer` — явный WGPU-потребитель: один раз вызовите
`upload_atlas`, обновляйте постоянный атлас того же размера через
`update_atlas`, затем вызывайте `draw` с согласованными `TextDrawList`,
`TextViewport` и необязательным `TextClipRect` внутри области вывода.
`update_and_draw` — удобный путь для нового `TextAtlasFrame`. Он проверяет
лимиты RGBA-байтов/квадов, размер атласа и конечность UV/цветов/геометрии до
записи одного прозрачного прохода. Пустая либо внешняя область отсечения не
создаёт draw-вызов и не требует специальной GPU-заготовки шрифта.

У прямого низкоуровневого текстового прохода по-прежнему нет обязательной
связи с `UiTree`: его можно использовать для HUD, редактора или собственного
рендерера.
Готовый `ApplicationUi::with_text` рисует подписи и кнопки. Для
нестандартного порядка нескольких текстовых проходов используйте
`TextGlyphRenderer` напрямую.

Полный API: [растеризация текста](../api/yuyib_ui_text_render/index.html).
