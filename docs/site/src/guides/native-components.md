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

После сортировки найдите новый индекс выбранной записи и вызовите `list.reveal(&mut state, index)` перед `rows`. После фильтрации `rows` ограничит смещение новой длиной. При изменении размера заново задайте высоту списка. Элементы целиком за границей окна недоступны для активации. Суммарная высота строк ограничена `i32::MAX`.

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
