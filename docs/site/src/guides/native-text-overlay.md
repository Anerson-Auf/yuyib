# Текстовое поле поверх Native UI

В `dialogue_board` слой `ApplicationUiLayer` обрабатывает ввод и рисует
[поле поиска](native-text-layout.md#поле-ввода) поверх графа. Через
`NativeTextOverlay` хост получает то же поле, включает системный ввод
(IME) при фокусе и размещает окно вариантов у каретки.

Откройте пример из корня репозитория.

```sh
cargo run --locked -p yuyib --no-default-features --features dialogue-json,ui --example dialogue_board
```

## Свяжите поле с окном

В `dialogue_board/fields.rs` сессия хранит открытое поле в `Option<Active>`.
При создании `Active` пример копирует `self.b.revision` в `generation`.
Можно использовать свой счётчик `u64`. Увеличивайте его при замене поля,
даже если имя и текст совпадают. При вводе и смене DPI сохраняйте номер.
Так отложенная команда для прежнего поля не изменит новое.

```rust
use yuyib::app::{NativeTextInput, NativeTextOverlay, TextInputResponse};

impl NativeTextOverlay for Session {
    fn active_input(&mut self) -> Option<(u64, &str, &mut NativeTextInput)> {
        if self.b.exit || !self.visible || self.b.confirm.is_some() {
            return None;
        }
        let active = self.active.as_mut()?;
        if self.b.field != Some(active.kind) {
            return None;
        }
        let name = modal::field_label(active.kind);
        Some((active.generation, name, &mut active.input))
    }

    fn on_text_response(&mut self, response: TextInputResponse) {
        self.respond(response, None);
    }
}
```

Пока поле скрыто или поверх него открыто подтверждение, возвращайте `None`.
Видимое поле оставьте доступным под именем «Поиск» даже без фокуса.
Тогда Windows UI Automation (UIA) сможет вернуть ему фокус.

В `dialogue_board.rs` слой `editor` уже хранит сессию в `editor.state`.
Скопируйте ссылку на неё перед передачей слоя приложению. В Windows
с feature `windows-accessibility` хост публикует поле вместе с кнопками.

```rust
use std::{cell::RefCell, rc::Rc};
use yuyib::app::Application;

let overlay: Rc<RefCell<Session>> = Rc::clone(&editor.state);
let app = Application::new().ui_layer(editor);

#[cfg(all(windows, feature = "windows-accessibility"))]
app.run_with_accessible_text_overlay(
    overlay,
    yuyib::app::WindowsTextAccess::new("Диалоги"),
)?;

#[cfg(not(all(windows, feature = "windows-accessibility")))]
app.run_with_text_overlay(overlay)?;
```

## Обработайте ввод и нарисуйте поле

1. В `window_event` передайте событие видимому полю через
   `input.handle_window_event(event)` один раз. В примере `text_event`
   и `on_text_response` вызывают общий обработчик `Session::respond`.
   При `Updated` он сравнивает `input.editor().text()` с запросом поиска,
   потому что перемещение каретки тоже даёт `Updated`.
   Если поле обработало клавишу, пропустите соответствующую команду графа.
   Для перерисовки верните `true` из `window_event`.
2. В `update_ui` после расчёта раскладки переведите границы в физические
   пиксели через `ui.scale().physical_rect(...)`. При переходе между
   мониторами обновите существующее поле вызовом
   `input.set_metrics_and_bounds(16.0 * factor, 23.0 * factor, bounds)?`,
   где `factor` равен `ui.scale().factor() as f32`. Так сохранятся выделение
   и история правок.
3. В `draw_ui` сначала вызовите `ui.render_to_frame(frame)?` или
   `ui.render_with_tooltip(frame, tip)?`, затем `input.draw(frame)?`
   для видимого поля. Хост сам синхронизирует IME после работы слоя.

При `Rejected` или `LayoutRejected` оставьте поле открытым и предложите
сократить текст. При `ClipboardRejected` сообщите, что буфер недоступен.

## Проверка в Windows

Для проверки UI Automation в скрытом окне запустите `--probe`.

```powershell
cargo run --locked -p yuyib --no-default-features --features dialogue-json,windows-accessibility,windows-clipboard --example dialogue_board -- --probe
```

Для ручной проверки уберите `-- --probe` и откройте поиск.
В [дереве UIA](native-text-layout.md#windows-ui-automation) найдите поле
с `AutomationId` `overlay`. Проверьте имя, значение и выделение. Закройте
поиск и убедитесь, что поле исчезло из дерева.

Если одна графема, например буква с множеством комбинируемых знаков,
занимает больше 255 байт в UTF-8, AccessKit не может её представить.
Это касается и предварительного текста IME. Поле временно исчезает из UIA,
а локальный ввод и кнопки остаются доступны. После исправления текста
найдите поле заново. UIA также видит предварительный текст, поэтому
не публикуйте через этот интерфейс пароли.
