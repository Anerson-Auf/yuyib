# Нативные компоненты

`yuyib_ui::components` собирает обычное [дерево интерфейса](native-ui.md) и таблицу команд приложения. Модель и состояние ввода остаются у приложения.

## Панель действий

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

## Ввод и фокус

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

В дерево попадут видимые строки и по одной соседней с каждой стороны. Полоса прокрутки учитывает всю коллекцию. После `UiAction::Scrolled` от колеса, перетаскивания или Tab пересоберите строки и раскладку до следующего ввода. При обычной прокрутке оставляйте состояние без `reconcile`, чтобы сохранить ключ временно скрытой строки. Скрытая строка не получает команду активации.

После сортировки найдите новый индекс выбранной записи и вызовите `list.reveal(&mut state, index)` перед `rows`. После фильтрации `rows` ограничит смещение новой длиной. При изменении размера заново задайте высоту списка. Элементы целиком за границей окна недоступны для активации. Суммарная высота строк ограничена `i32::MAX`.

## Пример без окна

```text
cargo run --locked -p yuyib-ui --example native_components
```

При ширине 280 пикселей элементы стоят в колонке. Пробел включает сетку. При ширине 720 пикселей элементы выстраиваются в ряд, фокус остаётся на сетке. Клик по кнопке «Применить» возвращает `Edit::Apply`.
