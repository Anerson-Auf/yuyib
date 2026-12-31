# Подсказки поверх Native UI и мира

Храните один `Tooltip` для активного слоя. Привяжите текст к стабильному
`WidgetId`. Объекту мира можно назначить ключ вроде `map.child("beacon-7")`.
Подсказка не добавляет виджет в дерево. Клики, перетаскивание и Tab
продолжают работать с элементами под ней.

## Подключение в ApplicationUi

В [игре с маяками](beacons-2d.md) этот сценарий работает с одной
поверхностью WGPU. Подключите feature `ui` у `yuyib` и передайте шрифт
в `ApplicationUi::with_text`. При ручной отрисовке действуйте так.

1. Создайте `RedrawTimer::default()`. Передайте копию через
   `Application::new().redraw_timer(timer.clone())`. Одно окно хранит
   один срок пробуждения. Если есть также уведомления, выбирайте
   ближайший срок и вычисляйте его заново после каждого кадра.
2. После обработки ввода обновите `Tooltip` и вызовите
   `timer.set_deadline(tip.remaining(now).and_then(|d| now.checked_add(d)))`.
   Значение `None` отменяет пробуждение. В режиме `OnDemand` до срока
   окно ждёт события. Пробуждение одноразовое, без фонового опроса.
3. Если `tip.visible()` вернул цель, возьмите её текущие границы
   из `ui.cached_layout()` после `ui.layout_for(logical_size)?`.
   При исчезновении цели очистите `Tooltip`. Объекты сцены проецируйте
   через камеру. Координаты якоря должны быть логическими.
4. Передайте `NativeUiTooltip::new(id, anchor, text)` в
   `ui.render_with_tooltip(frame, hint)?`. В кадрах без подсказки
   вызывайте `ui.render_to_frame(frame)?`. Достаточно одного из этих
   вызовов за кадр. Подсказка появляется поверх рамки фокуса.

### Заголовок и детали

Обычная подпись занимает одну строку. Чтобы добавить расстояние или
состояние маршрута под названием, разделите их первым `\n` или `\r\n`.

```rust
let detail = if blocked { "Путь перекрыт" } else { "25 шагов" };
let text = format!("Северный маяк (14, 8)\n{detail}");
let hint = NativeUiTooltip::new(id, anchor, &text);
ui.render_with_tooltip(frame, hint)?;
```

Для каждой строки движок отдельно подбирает многоточие по доступной
ширине. Дальнейшие переносы в деталях превращаются в пробелы. Пустая
строка не занимает места. Если по высоте помещается только заголовок,
подложка сужается до его ширины. Когда не помещается и он, подсказка
скрывается.

Настройте `foreground`, `background`, `padding` и `placement`. Обе строки
используют одну подложку, текущий шрифт и атлас интерфейса. Лимит
`max_text_bytes` учитывает весь исходный текст в UTF-8, включая разделитель
и скрытые детали. Квады обеих строк входят в общий бюджет кадра с HUD.
В кеше хранится одна подсказка. Перемещение якоря, смена фона и изменение
высоты окна при том же числе строк сохраняют подготовленные глифы, если
текст, его цвет, доступная ширина и DPI остались прежними.

Без шрифта, при пустом тексте или скрытом якоре остаётся обычный HUD.
Пустая плашка не рисуется. Подсказка служит дополнительным пояснением.
Название действия и сочетания клавиш должны быть доступны и без мыши.

### Список с отдельной строкой для каждой остановки

Когда важна последовательность, вызовите
`ui.render_with_tooltip_lines(frame, hint)?` с тем же `NativeUiTooltip`.
Заголовок и каждая следующая непустая строка получают собственную ширину
до обрезки. Разделитель — LF или CRLF. Помещаются до восьми строк вместе
с заголовком. `TextLimits::max_lines` и высота окна могут уменьшить это
число. Проверка размера исходного текста и общий бюджет глифов сохраняются.

В [«Дальнем свете»](beacons-2d.md#маршрут-через-несколько-точек) подсказка
к кнопке «Весь путь» показывает время до каждой цели. Место под нижнюю
панель зарезервировано через `placement.margin.bottom`.

![Все три времени прибытия видны над нижней панелью игры](images/beacons-arrivals.png)

Ниже разобраны обработка событий и отдельная отрисовка для собственного хоста.

## Ввод и пробуждение

После обычной обработки события передайте **одну** цель. При движении мыши
берите `input.hovered()`, а после Tab, Shift+Tab или стрелок — `input.focused()`.
Клик тоже может менять фокус. Если передавать обе цели подряд, клик обойдёт
задержку. Для контрола без подсказки передавайте `None`. Для объектов мира
используйте результат своего hit test, когда указатель вне UI.

```rust
use std::time::Instant;
use yuyib_ui::{WidgetId, components::Tooltip};

enum Event {
    Pointer(Option<WidgetId>),
    Keyboard(Option<WidgetId>),
    Escape,
    Leave,
    Wake,
}

fn update(tip: &mut Tooltip, event: Event, now: Instant) -> (bool, Option<Instant>) {
    let before = tip.visible();
    match event {
        Event::Pointer(id) => tip.hover(id, now),
        Event::Keyboard(id) => tip.focus(id),
        Event::Escape => tip.dismiss(),
        Event::Leave => tip.clear(),
        Event::Wake => tip.advance(now),
    };
    let wake = tip.remaining(now).and_then(|delay| now.checked_add(delay));
    (before != tip.visible(), wake)
}
```

Создайте `Tooltip::default()` с задержкой 500 мс или передайте свой
`Duration` в `Tooltip::new`. Фокус с клавиатуры показывает текст сразу.
При Escape вызывайте `dismiss` даже во время ожидания. Повторный ввод на
том же ID не вернёт текст до выхода или смены цели. При потере фокуса окна,
выходе курсора, закрытии слоя или удалении цели передайте `Event::Leave`.

Первый результат `update` означает, что подсказку нужно перерисовать.
Вторым замените её прежний срок пробуждения. В Winit выберите ближайший
срок среди всех источников для `ControlFlow::WaitUntil`, а при отсутствии
сроков используйте `Wait`. При пробуждении передайте `Event::Wake` с текущим
`Instant`. Ранний вызов вернёт уточнённый срок, поздний покажет текст один
раз. Непрерывная перерисовка для ожидания не нужна.

## Геометрия и рисование

Используйте один логический viewport для ввода, раскладки и рисования.
При дробном DPI задайте тот же масштаб в `UiDpiPolicy::LogicalPixels` и
`UiScale`. Получите viewport через `scale.logical_size(physical_size)?`.
Для [контролов](native-components.md) передайте в `anchor_for` замыкание
`|id| layout.visible_bounds(id)`. Для объекта мира верните его текущую
проекцию в логических координатах окна. Для точечного якоря подойдёт
прямоугольник размером 1×1.

```rust
use yuyib_ui::{Color, Rect, Size, WidgetId, components::{Tooltip, TooltipPlacement}};
use yuyib_ui_render::{UiPaintList, UiRectangle, UiRenderError};

fn add_background(
    list: &mut UiPaintList,
    tip: &Tooltip,
    viewport: Size,
    anchor_for: impl FnOnce(WidgetId) -> Option<Rect>,
    measure: impl FnOnce(WidgetId, Size) -> Size,
) -> Result<Option<(WidgetId, Rect)>, UiRenderError> {
    let policy = TooltipPlacement::default();
    let limit = policy.max_size(viewport);
    if limit.width == 0 || limit.height == 0 {
        return Ok(None);
    }
    let Some(id) = tip.visible() else { return Ok(None) };
    let Some(anchor) = anchor_for(id) else { return Ok(None) };
    let Some(bounds) = policy.place(anchor, measure(id, limit), viewport) else {
        return Ok(None);
    };
    list.push_overlay(UiRectangle {
        widget: id,
        bounds,
        color: Color::rgb(27, 33, 46),
        clip: None,
    })?;
    Ok(Some((id, bounds)))
}
```

Вызовите `add_background` при подготовке свежего списка рисования активного
слоя. В `measure` учитывайте внутренние отступы и перенос длинного текста.
По умолчанию до края окна остаётся 8 логических пикселей, до якоря — 4.
При нехватке места `place` меняет сторону и ограничивает размер.

После вывода списка нарисуйте подпись для возвращённого ID с обрезкой
по `bounds`. Для текстового прохода в физических пикселях используйте
`scale.physical_rect(bounds)?` один раз. При движении камеры, прокрутке
или смене DPI пересчитайте якорь. Если текущая цель `tip.target()`
исчезла, сбросьте её через `clear()`.
