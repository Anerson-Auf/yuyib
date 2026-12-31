# Нативные компоненты

`yuyib_ui::components` собирает обычное [дерево интерфейса](native-ui.md) и таблицу команд. Для локального состояния и автоматической пересборки используйте `ViewState`. Если приложение уже управляет деревом, достаточно `Element::build`.

## Модель, вкладки и меню

Реализуйте `View` для локальной модели и передайте её в `ViewState`. В `update` изменяйте поля, в `render` собирайте дерево. Для больших неизменяемых коллекций используйте `Arc`, чтобы копирование модели оставалось дешёвым.

```rust
use yuyib_ui::{KeyboardInput, Size, UiError, UiInputState, WidgetId, handle_keyboard_input};
use yuyib_ui::components::{Choice, Element, Navigation, View, ViewState, column, menu_button, tabs};

#[derive(Clone, PartialEq)]
struct Panel {
    palette: bool,
    step: u32,
}

#[derive(Clone)]
enum Edit { Palette(bool), Step(u32) }

const FIELD: WidgetId = WidgetId::new(1);
const PALETTE: WidgetId = WidgetId::new(2);
const STEP: WidgetId = WidgetId::new(3);

impl View for Panel {
    type Action = Edit;

    fn update(&mut self, edit: Edit) {
        match edit {
            Edit::Palette(open) => self.palette = open,
            Edit::Step(step) => self.step = step,
        }
    }

    fn render(&self, _: Size, _: &mut UiInputState) -> Result<Element<Edit>, UiError> {
        let root = WidgetId::from_key("panel");
        let page = if self.palette { PALETTE } else { FIELD };
        let pages = tabs(root.child("pages"), page, [
            Choice::new(FIELD, "Поле", Edit::Palette(false)),
            Choice::new(PALETTE, "Палитра", Edit::Palette(true)),
        ]);
        let steps = menu_button(STEP, format!("Шаг {} px", self.step), [
            Choice::new(STEP.child("16"), "16 px", Edit::Step(16)),
            Choice::new(STEP.child("32"), "32 px", Edit::Step(32)),
        ]);
        Ok(column(root).child(pages).child(steps))
    }
}

let panel = Panel { palette: false, step: 32 };
let mut view = ViewState::new(panel, Size::new(480, 320))?;
assert!(view.focus(FIELD));
view.navigate(Navigation::Right)?;
assert!(view.model().palette);
assert!(view.focus(STEP));
view.navigate(Navigation::Down)?;
view.route::<UiError>(|tree, layout, state| {
    Ok(vec![handle_keyboard_input(tree, layout, state, KeyboardInput::Enter)?])
})?;
assert_eq!(view.model().step, 16);
assert_eq!(view.active().input().focused(), Some(STEP));
assert!(!view.dispatch(Edit::Step(16))?);
# Ok::<(), UiError>(())
```

`dispatch` применяет команду. Через `view.update(|model| ...)` можно поменять несколько полей за одну пересборку. Если модель осталась равной прежней, дерево и `revision()` сохраняются. При ошибке сборки остаётся последняя рабочая версия. Перенос фокуса и наведение требуют только перерисовки.

1. Передавайте в `route` по одному событию. С Winit вызывайте `adapter.emit_frame(tree, layout, state)` внутри обработчика сразу после `handle_window_event`. Команды применяются автоматически. Для перетаскивания используйте возвращённые `UiResponse`.
2. Направляйте стрелки, Home, End и Esc в `navigate`. Влево и вправо переключают вкладки. На кнопке меню стрелки вниз и вверх открывают первый или последний доступный пункт. Enter и пробел подтверждают выбор. Esc отменяет его. Фокус возвращается на кнопку.
3. Рисуйте `view.layers()` по порядку, вместе с подписями каждого слоя. Пока меню открыто, ввод получает только оно. Нажатие за его пределами закрывает меню. Для собственного рисования берите `visible_bounds` с учётом прокрутки и границ окна.
4. Передайте новый размер в `view.resize(size)`. Метод закрывает меню и отменяет захват указателя. В `View::resized` можно проверить, была ли строка видна, и вызвать `list.reveal` для неё перед сужением списка.

## Панель в Application

Для одного слоя с кнопками и длинным списком включите `ui` у `yuyib`.
Приложение хранит данные, а `ApplicationUi::from_components` связывает
дерево с командами, вводом и измерением текста. Начальный размер и размер
в callback заданы в логических единицах выбранного `UiDpiPolicy`.

```rust
use std::num::NonZeroU32;
use yuyib::{
    app::ApplicationUi,
    input::{UiDpiPolicy, WinitUiAdapter},
    ui::{Size, WidgetId, components::{ListKeys, UniformList, button, column}},
};

let root = WidgetId::from_key("panel");
let list_id = root.child("layers");
let keys = ListKeys::new((1..=100_000).map(WidgetId::new).collect())?;
let adapter = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels)?;
let ui = ApplicationUi::from_components(adapter, Size::new(480, 320),
    move |command, state, size| {
        if let Some(id) = command {
            println!("Выбран слой {id:?}");
        }
        let row_height = NonZeroU32::new(32).unwrap();
        let list = UniformList::new(list_id, keys.len(), row_height, size.height)?;
        let rows = list.keyed_rows(state, &keys, |_, id| {
            button(id, format!("Слой {}", id.get()), id)
        })?;
        Ok(column(root).child(rows))
    })?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Для отрисовки подписей подключите [явный шрифт](native-ui.md#текст-в-готовом-application-ui)
через `ui.with_text(config)?`. Передайте результат в `Application::ui`.
Активация даёт `Some(command)`. Первая сборка, прокрутка, изменение размера
и обновление извне дают `None`. Для движения указателя внутри той же панели
повторная сборка не нужна. Если за кадр пришли колесо и клик, координаты
клика проверяются уже на новых строках.

До передачи панели в приложение получите `ui.component_refresh()`. После
внешнего изменения данных, например при вводе в поле поиска, вызовите
`request()` у полученного `ComponentRefresh`. Несколько уведомлений до
ближайшей раскладки объединятся. В режиме `OnDemand` запросите также кадр.
Хост текстового поля делает это сам при обработке изменения текста.
Устаревшие клики отбрасываются при замене данных и изменении размера.

При ошибке проверки или измерения сохраняются последнее успешно собранное
дерево и его команды. За изменения во внешней модели отвечает приложение.
`replace_tree` и установка другого обработчика ввода отсоединяют команды
слоя и его `ComponentRefresh`. Для нескольких слоёв и меню используйте
`ViewState`.

## Панель с ручной обработкой команд

```rust
use yuyib_ui::{UiError, UiTree, WidgetId};
use yuyib_ui::components::{ActionMap, button, column, toggle};

#[derive(Clone)]
enum Edit {
    Grid(bool),
    Apply,
}

fn panel(grid: bool) -> Result<(UiTree, ActionMap<Edit>), UiError> {
    let root = WidgetId::from_key("viewport");
    column(root)
        .child(toggle(root.child("grid"), "Сетка", grid, Edit::Grid))
        .child(button(root.child("apply"), "Применить", Edit::Apply))
        .build()
}
```

Для повторяемой группы реализуйте `Component<Edit>`. Метод `render` возвращает `Element<Edit>`. В `child` можно передать компонент или готовый `Widget`. Для небольшой группы есть `children`. Метод `map` переводит локальные команды в команды родителя.

Привязывайте `WidgetId::child` к ключу записи. Перевод подписи и смена порядка сохранят идентичность. Повтор идентификатора в дереве даёт `UiError::DuplicateWidgetId`.

### Ввод и фокус без ViewState

1. Рассчитайте `layout_with_input_state` с тем же `UiInputState`, который получит ввод. Передайте результат в `handle_input`, `handle_keyboard_input` и `handle_scroll_input`.
2. В дереве компонентов нажатие мыши переводит фокус, клик по пустому месту снимает его. Tab и Shift+Tab обходят доступные элементы. Enter и пробел активируют выбранный элемент. Для явного перехода есть `state.focus(&layout, id)`.
3. Обрабатывайте каждый `UiResponse` через `actions.resolve(&response)` от того же дерева. Для переключателя придёт одна команда с новым значением. Обновите модель и соберите дерево вместе с таблицей команд заново.
4. После замены данных вызовите `state.reconcile(&layout)` с новой раскладкой. Удалённые и отключённые элементы потеряют фокус. Для сохранения фокуса нужен прежний объект состояния. `ApplicationUi::replace_tree` очищает фокус и состояние указателя.

## Подписи и состояния кнопок

Для плотной панели задайте локальный размер шрифта и высоту строки в
логических пикселях. Один и тот же `CaptionStyle` применяется через
`Widget::with_caption` и `Element::with_caption`.

```rust
use yuyib::ui::{CaptionAlign, CaptionStyle, Color, Widget, WidgetId};
use yuyib::ui_render::UiVisualStyle;

let caption = CaptionStyle::new(15, 20).unwrap()
    .with_alignment(CaptionAlign::Center)
    .ellipsized();
let label = Widget::label(WidgetId::new(8), "Бухта на северном берегу")
    .with_caption(caption);
let style = UiVisualStyle::default().with_control_tints(
    Color::rgba(121, 230, 218, 40),
    Color::rgba(0, 8, 24, 52),
);
```

Оба размера должны быть положительными. `CaptionStyle::default()`
наследует метрики слоя. `Left`, `Center` и `Right` задают выравнивание
внутри области с учётом отступов, `End` учитывает направление абзаца.
Для многоточия ограничьте ширину элемента. `ellipsized()` оставляет
одну строку, заменяет переносы пробелами и обрезает вывод по границе
контента и родительского скролла. Полный текст остаётся в модели
и доступен ассистивным технологиям.

Передайте стиль в `ApplicationUi::with_visual_style`. Первый цвет
подмешивается к заливке при наведении, второй при нажатии. Прозрачность
исходной заливки сохраняется. Кнопки, флажки и переключатели реагируют
без дополнительного прямоугольника и перестроения дерева. Для клавиатуры
задайте рамку через `with_focus_outline`. При включённых `control_tints`
слой текста больше не накладывает вторую полупрозрачную заливку.
У собственного виджета остаются его собственные состояния наведения.

Для [подсказок поверх контролов и игрового мира](native-tooltips.md)
используйте `ApplicationUi::render_with_tooltip`. Фокус и клики остаются
в основном дереве, а подпись использует тот же атлас глифов.

## Управление фокусом из приложения

После `ui.update_input(size, delta)?` можно отправить команду и без
события Winit. В обоих вызовах передавайте физический размер окна.

- `ui.focus_control(size, id)?` переводит фокус на доступный видимый
  элемент. Активации не происходит.
- `ui.control_input(size, key)?` отправляет `KeyboardInput::Tab`,
  `ShiftTab`, `Enter` или `Space`. Обработчики, изменение флажков и
  пользовательские события совпадают с обычным вводом. После каждой
  команды следующая видит обновлённое дерево.

Результат `true` означает, что действие доставлено. Например, если
цель исчезла при перестроении, активация не переходит к соседу.
Пока есть очередь ввода или пользователь удерживает кнопку мыши
на элементе либо ползунке, методы возвращают `false`. Провайдер
UI Automation в этих условиях отклоняет команду с `InputPending`.

## Ползунок

`Slider::new(id, steps)` принимает число интервалов. При `steps = 96`
доступно 97 позиций, включая оба края. Для времени суток одно деление
равно 15 минутам. В [игре с маяками](beacons-2d.md#время-суток) значение
меняет свет ещё до отпускания ручки.

```rust,ignore
use std::{cell::RefCell, rc::Rc};
use yuyib::prelude::{Slider, UiSliderStyle};
use yuyib::ui::{UiBehaviorRegistry, WidgetId};
use yuyib::ui_render::UiCustomPaintRegistry;

let id = WidgetId::new(37);
let mut time = Slider::new(id, 96).unwrap();
time.set_value(48);
let time = Rc::new(RefCell::new(time));
let mut behavior = UiBehaviorRegistry::default();
let mut painters = UiCustomPaintRegistry::default();

let pointer = time.clone();
behavior.on_event(id, move |event| {
    let _ = pointer.borrow_mut().handle(event);
});
let numeric = time.clone();
behavior.on_slider_value(id, move |value| {
    numeric.borrow_mut().set_value(value);
});
let display = time.clone();
painters.on_paint(id, move |ctx, canvas| {
    UiSliderStyle::default().paint(&display.borrow(), ctx, canvas);
});

// Внутри сборки дерева задайте ширину и высоту через with_constraints.
let widget = time.borrow().widget().with_accessible_label("Время суток");
```

Установите оба реестра через `with_behaviors` и `with_custom_paint`.
В обработчике `SliderAction::Changed` показывайте предварительное значение,
при `Committed` запоминайте его. Потеря фокуса, смена размеров и `Esc`
должны отменять жест через `cancel_pointer()` и сбрасывать захват ввода
слоя. Во время перетаскивания читайте модель в painter. Запросите обновление
компонентов после отпускания, чтобы заменить подпись и снимок диапазона.
Вызов `ComponentRefresh::request` во время захвата отменяет старый жест.

После обработки событий окна передавайте стрелки, `Home`, `End`,
`Page Up` и `Page Down` в `ApplicationUi::navigate_slider` вместе с физическим
размером окна. Возвращаемое `true` означает, что фокус принадлежит
ползунку и клавиша обработана, в том числе у границ. Метод передаёт новое
значение в `on_slider_value`. Для дерева компонентов следующий ввод уже
видит ответ приложения. В обычном дереве диапазон обновляется на месте.

Для колеса храните `SliderWheel` рядом с состоянием ввода. После `update_input`
вызовите `ui.scroll_slider(size, &mut wheel, lines)?` до передачи прокрутки
родительскому списку. Укажите физический размер окна и число вертикальных
строк. После обновления списка метод заново проверит, какой элемент находится
под курсором. Даже если фокус перешёл на соседнюю строку, это событие
не изменит её значение. При ручном управлении моделью используйте
`wheel.apply(&mut slider, state, lines)`.

Один шаг вверх прибавляет деление. Оба метода возвращают `true`
только при одновременном наведении и фокусе, когда нет захвата указателя.
Он потребляет также дробь шага и вращение за границей диапазона.
В остальных случаях можно прокрутить родительский список. Сбросьте
остаток через `wheel.clear()` при потере фокуса или наведении на другой
элемент. Пример с тачпадом и масштабом окна есть
в [настройке времени суток](beacons-2d.md#время-суток).

Если после перемонтирования обновлённой подписи курсор не двигался,
`ApplicationUi::refresh_hover(size)` повторит проверку по новой раскладке.
Она сохраняет фокус, не отправляет нажатий и пропускает ввод при активном
перетаскивании или необработанных событиях окна.

Для собственного оформления `UiSliderStyle::paint_with_track` принимает
функцию, которой передаются `SliderProjection` и `UiPaintCanvas`.
Геометрия общая для отрисовки и захвата. Рисуйте дорожку в полных
логических границах. Видимая часть ограничивается автоматически,
ручка и её рамка появляются поверх дорожки.

## Подписи для Windows UI Automation

У `Widget` и `Element` есть `with_accessible_label`. Передавайте имя
без декоративных значков и сокращений. Например, визуальная надпись
«→ Лисья бухта» может звучать как «Лисья бухта. Текущая цель».
Кнопки, флажки и переключатели без явной подписи используют свой текст.

- У собственного виджета без дочерних узлов и диапазона подпись включает роль кнопки.
  Обрабатывайте `UiCustomEvent::Activated` для клавиатуры и вызова через
  UI Automation. Подписывать так следует только доступное действие.
- Именованный `Slider` публикует диапазон через `RangeValue`. Указывайте
  в подписи понятную единицу или текущее время. `SetValue` принимает
  целые позиции от нуля до `steps`. Изменение значения сохраняет фокус.
  Пока нет обработчика `on_slider_value`, доступно только чтение.
- Подписанная текстовая метка вне списка публикуется как `Status`
  с режимом объявления `Live::Polite`. Сообщение не забирает
  фокус. Меняйте его при смене цели или результата, а не каждый кадр.
- Подписанные элементы учитываются в общем [лимите окна](../reference/limits-and-compatibility.md#нативные-компоненты-и-windows).
  Обновляйте подпись, сохраняя `WidgetId` и роль элемента.

[Пример с мини-картой](beacons-2d.md#игровой-слой-и-windows-ui-automation)
показывает, как подключить дерево через `Application::ui_layer`.
Действия UI Automation и обычный ввод управляют одной игрой.

## Изображения в собственном виджете

У `UiImages` можно менять прямоугольник существующего изображения.
Для карты удобно отвести по одному пикселю на клетку.

```rust
use yuyib::ui::{Point, Rect, Size, UiImageId};
use yuyib::ui_render::UiImages;

let images = UiImages::default();
let chart = UiImageId::new(1);
images.insert_rgba8(chart, Size::new(4, 2), &[0; 32]).unwrap();
let area = Rect { origin: Point::new(2, 1), size: Size::new(1, 1) };
let color = [111, 233, 201, 255];
assert!(images.patch_rgba8(chart, area, &color).unwrap());
assert!(!images.patch_rgba8(chart, area, &color).unwrap());
let cells = [(Point::new(0, 0), color), (Point::new(3, 1), color)];
assert_eq!(images.patch_pixels_rgba8(chart, &cells).unwrap(), 2);
```

- Зарегистрируйте изображения через `ApplicationUi::with_images`. Клоны
  `UiImages` видят один и тот же каталог. Для другой геометрии повторите
  `insert_rgba8`. Для `patch_rgba8` передайте непустую область внутри
  изображения и ровно `width × height × 4` байт RGBA8 сверху вниз без
  отступов. Неверные границы дают `UiImageError::InvalidRegion` до записи.
- Для разнесённых точек передайте срез пар «координата и цвет» в
  `patch_pixels_rgba8`. Метод проверяет все координаты перед первой
  записью, применяет правки по порядку и возвращает число записей,
  изменивших цвет. Повторные правки одной точки учитываются отдельно.
  Весь пакет занимает одну запись истории. Если цвета совпали,
  история остаётся прежней.
- В `UiCustomPaintRegistry::on_paint` вызовите `canvas.image(bounds, chart)`.
  Последующие заливки и рамки рисуются поверх изображения. При обрезке
  виджетом, прокруткой или областью прохода остаётся соответствующая
  часть исходной картинки, без растяжения.
- Если пиксели совпали, `patch_rgba8` вернёт `false`. Каждый renderer
  независимо объединяет изменения в группы, до восьми прямоугольников
  на изображение. Если появляется девятая область, выбирается пара,
  объединение которой дешевле всего по объёму записи.
  При первой отрисовке, пропуске более 16 изменений
  или правке уже нарисованной в этом кадре текстуры нужна полная загрузка.
  Если история закончилась, но та же текстура ещё не использовалась
  в этом кадре, renderer обновляет все пиксели без пересоздания текстуры.
  `UiPaintStats::uploads` считает обновлённые изображения, а
  `uploaded_bytes` учитывает байты всех отправленных участков.

Например, после первой загрузки карты 1024 × 1024 изменение двух пикселей
в противоположных углах требует 8 байт данных. Две области по 16 × 16
в тех же углах требуют 2048 байт. Это объём переданных текселей, без
внутреннего выравнивания драйвера. На Windows с DX12 или Vulkan результат
можно воспроизвести вместе с попиксельной проверкой

```powershell
cargo test --locked -p yuyib-ui-render --lib -- gpu_sparse_corners --ignored --test-threads=1
```

Для проверки отставшего окна задайте лимит в 4 МиБ + 4 КиБ на кадр.
На карте 1024 × 1024 измените восемь точек с координатами `x = 0, 260,
520, 780` и `y = 0, 260`, затем точку `(1023, 1023)`. В следующем кадре
покажите карту и вторую текстуру такого же размера. Первая потребует
1 072 байта, вторая 4 194 304 байта. Проверка сравнивает каждый пиксель
обеих текстур с ожидаемым цветом.

```powershell
cargo test --locked -p yuyib-ui-render --lib -- gpu_ninth_edit --ignored --test-threads=1
```

Если приложение само вызывает `update_input` и `render_to_frame`, передайте
значение `WindowEventContext::scale_factor()`, когда оно доступно, в
`ApplicationUi::change_scale` до обработки события. Размер поверхности
задаётся в физических пикселях, границы UI в логических. Для отмены
жеста используйте `ApplicationUi::discard_pointer_input`. Он удаляет
все ожидающие события указателя, сохраняя фокус и очередь клавиатуры.
Отдельно очистите состояние собственного виджета. Пример такого слоя
с камерой и маркерами есть в [«Дальнем свете»](beacons-2d.md).

## Длинные списки

Создайте `UniformList::new(id, count, row_height, height)`. Высота строки имеет тип `NonZeroU32`. Высоту видимой области задавайте по месту, оставшемуся в родителе.

```rust
use std::num::NonZeroU32;
use yuyib_ui::{UiError, UiInputState, UiTree, WidgetId};
use yuyib_ui::components::{ActionMap, UniformList, button, column};

fn items(records: &[(u64, String)], height: u32, state: &mut UiInputState)
    -> Result<(UiTree, ActionMap<u64>), UiError>
{
    let root = WidgetId::from_key("items");
    let row_height = NonZeroU32::new(32).unwrap();
    let list = UniformList::new(root.child("list"), records.len(), row_height, height)?;
    let rows = list.rows(state, |index| {
        let (id, name) = &records[index];
        button(list.row_id(&id.to_string()), name, *id)
    });
    column(root).child(rows).build()
}
```

В дерево попадут видимые строки и по одной соседней с каждой стороны. Полоса прокрутки учитывает всю коллекцию. После `UiAction::Scrolled` от колеса, перетаскивания или Tab `ViewState` сам пересоберёт строки и раскладку. При ручном управлении сделайте это до следующего ввода. При обычной прокрутке оставляйте состояние без `reconcile`, чтобы сохранить ключ временно скрытой строки. Скрытая строка не получает команду активации.

В `ApplicationUi::from_components` переход по Tab и Shift+Tab проверяет
видимость и доступность новой строки после измерения списка. Если она
исчезла, смещение и фокус сохраняются. Ожидающие Enter и пробел из того
же пакета ввода не активируют подменённую строку. При программном переходе
через `control_input` дождитесь `Ok(true)` перед активацией.

В варианте `rows` после сортировки найдите индекс записи и вызовите
`list.reveal(&mut state, index)` до сборки. После фильтрации `rows`
ограничит смещение новой длиной. Суммарная высота строк ограничена `i32::MAX`.

### Сохранение позиции по ключу

Для строк с одним активным корнем используйте `keyed_rows`. Постройте
`ListKeys` один раз для каждого порядка данных. Храните стабильные
`WidgetId` записей независимо от индексов и переводов подписей.
Повтор ключа даже за пределами окна даёт `DuplicateWidgetId`. Корень
строки должен быть доступным интерактивным элементом с переданным ключом.

При изменении высоты, сортировке или фильтрации сохраняются первая
видимая запись и доля строки над верхней границей. Если фокус и эта
запись больше не помещаются вместе, приоритет получает видимый фокус.
При удалении выбранной записи ищется следующий уцелевший ключ в старом
порядке, затем предыдущий. Если таких ключей нет, фокус снимается.

В собственном цикле приложения передайте `Navigation` и физический размер
окна в `ui.navigate_list(list_id, key, size)?`. Для ручной раскладки
`state.list_navigation(&tree, &layout, list_id, key)?` предлагает ключ
и новое состояние. При изменении смещения перестройте строки и измерьте их.
Сохраните результат только после успешного `next.focus(&layout, id)`.
У `WinitUiAdapter` метод `emit_next` позволяет пересчитать раскладку между
двумя событиями. `state.visible_list_rows(&layout, list_id)` исключает
полностью обрезанные строки и соседей за границами области прокрутки.

## Поиск по слоям в Windows

В окне `native_layers` есть 100 000 слоёв. Введите «Фонари» или номер
`91857`, проверьте фильтр «Избранное» и смените порядок по номеру.
Tab обходит поле, переключатель, сортировку и список. Внутри именованного
списка используйте ↑ и ↓, Page Up и Page Down, Home и End. Пробел или
Enter меняет отметку избранного. Измените высоту окна после End и
проверьте, что та же строка осталась видимой. Shift+Tab идёт в обратном
направлении. Данные примера хранятся в памяти.

```text
cargo run --locked -p yuyib-app --features windows-accessibility --example native_layers
cargo run --locked -p yuyib-app --features windows-accessibility --example native_layers -- --probe
cargo test --locked -p yuyib-app --features windows-accessibility --example native_layers -- --include-ignored --skip cjk_preedit --test-threads=1
```

Интерактивный пример подключает системный буфер обмена, если добавить
`windows-clipboard` к списку features. Режим `--probe` запускает отдельный
клиент [UI Automation](native-text-layout.md#windows-ui-automation)
для скрытого окна и проверяет фильтрацию без захвата системного фокуса.
Тест с чтением пикселей требует WGPU и шрифты Segoe UI и Segoe UI Symbol.

### Поиск с IME

Для ввода символов за пределами Segoe UI передайте путь к резервному
шрифту поля. Например, на Windows с установленным MS Gothic выполните
в PowerShell

```powershell
cargo run --locked -p yuyib-app --features windows-accessibility --example native_layers -- --fallback-font "$env:WINDIR\Fonts\msgothic.ttc"
cargo test --locked -p yuyib-app --features windows-accessibility --example native_layers -- cjk_preedit --ignored --test-threads=1
```

Первая команда открывает окно. Наберите запрос через системную IME.
До подтверждения меняется только текст поля. При отмене восстанавливается
предыдущий запрос. При подтверждении обновляется список. С резервным
шрифтом поле проверяет покрытие каждой графемы. Если её нет в обоих
шрифтах, остаётся последняя корректная строка и появляется подсказка.

Вторая команда воспроизводит события Winit программно. Тест сравнивает
пиксели «東» и «京», диапазон композиции в AccessKit и положение точки
привязки окна кандидатов после сужения поля. Системные языки не меняются.

## Пример без окна

```text
cargo run --locked -p yuyib-ui --example native_components
```

При ширине 280 пикселей элементы стоят в колонке. Пробел включает сетку. При ширине 720 пикселей элементы выстраиваются в ряд, фокус остаётся на сетке. Клик по кнопке «Применить» возвращает `Edit::Apply`.

## Окно WGPU на Windows

```text
cargo run --locked -p yuyib-app --features ui-text --example native_components_window
```

Пример использует системный Segoe UI. На вкладке «Поле» перетащите спрайт, переключите сетку и привязку, выберите шаг в меню. В «Палитре» прокрутите 100 000 образцов. Стрелки вверх и вниз перемещают фокус, Home и End переходят к краям списка, Enter применяет цвет. Сузьте окно и вернитесь к предыдущей вкладке. Цвет и позиция прокрутки сохранятся.

Для проверки без окна выполните команду ниже. Она включает чтение пикселей из текстуры WGPU на размерах 360×320 и 800×560. Для этого теста нужен адаптер Vulkan или DX12.

```text
cargo test --locked -p yuyib-app --features ui-text --example native_components_window -- --include-ignored
```
