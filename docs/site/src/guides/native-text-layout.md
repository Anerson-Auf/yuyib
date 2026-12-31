# Ввод и выделение текста в Native UI

## Поле ввода

Запустите пример из корня проекта. В Windows он открывает Segoe UI.
Для другого шрифта передайте путь к файлу после `--headless`.

```sh
cargo +1.101.0 run --locked -p yuyib-app --features ui-text --example native_text_input -j 2 -- --headless
```

С `--headless` пример воспроизводит события и проверяет пиксели пяти
кадров без окна. В последнем кадре поле подсвечивает графему, выделенную
через AccessKit. Уберите этот флаг для интерактивного режима.

- Щелчок или Tab даёт полю фокус. Тяните мышь или удерживайте Shift
  со стрелками для выделения. Ctrl со стрелками влево и вправо
  перемещает каретку по словам. Home и End учитывают переносы.
- Ctrl+A выделяет всё. Backspace и Delete удаляют выделение или одну
  графему. Ctrl+Z отменяет правку, Ctrl+Y и Ctrl+Shift+Z возвращают её.
- Enter добавляет строку. Ctrl+Enter подтверждает ввод. В однострочном
  поле достаточно Enter. Esc сначала сбрасывает композицию IME,
  затем возвращает значение на момент получения фокуса.
  Потеря фокуса сохраняет правки и убирает неподтверждённый текст.

В `yuyib-app` включите `ui-text`. Передайте `TextEditor`, настройки
`NativeUiTextConfig` и границы поля в `NativeTextInput::new`.
`Application::run_with_text_input` принимает одно поле, функцию расчёта
границ по размеру окна и обработчик `TextInputResponse`. Границы, позиция
мыши и область подсказки IME заданы в физических пикселях клиентской области.
Для вставки из своего буфера используйте `NativeTextInput::replace_selection`.

## Windows UI Automation

В Windows запустите системную проверку из корня проекта.

```sh
cargo +1.101.0 run --locked -p yuyib-ui-text --features windows-accessibility --example windows_text_access -j 2
```

Пример создаёт скрытое окно Winit. Отдельный клиент Windows PowerShell
читает текст через `TextPattern`, двигает каретку, выделяет две графемы,
находит эмодзи по экранной точке и выделяет строку на иврите. Затем
клиент очищает поле и вставляет японский текст через `ValuePattern.SetValue`.
Для другого шрифта добавьте `--` и путь к файлу.

Для своего цикла Winit включите `ui-text` у `yuyib-app` и
`windows-accessibility` у `yuyib-ui-text`. Создайте окно с
`with_visible(false)` и `with_active(false)`. В потоке окна передайте его,
первый `field.access_snapshot("Note", clip)?` и функцию пробуждения цикла
в `WindowsTextAdapter::attach`. Функция может вызвать
`EventLoopProxy::send_event`. Окно доступно через `adapter.window()`.
Показывайте его после установки адаптера.

Обработчик события от адаптера может выглядеть так.

```rust
use yuyib_app::{NativeTextInput, TextInputResponse};
use yuyib_ui::Rect;
use yuyib_ui_text::accessibility::{AccessError, windows::WindowsTextAdapter};

fn dispatch(
    field: &mut NativeTextInput,
    adapter: &mut WindowsTextAdapter,
    clip: Rect,
) -> Result<(), Box<dyn std::error::Error>> {
    while let Some((view, action)) = adapter.next_request() {
        match field.handle_access_action(&view, &action) {
            Err(AccessError::StaleSnapshot) => continue,
            Err(error) => return Err(error.into()),
            Ok(TextInputResponse::LayoutRejected(error)) => return Err(error.into()),
            Ok(_) => {
                field.sync_ime(adapter.window(), clip);
                adapter.publish(field.access_snapshot("Note", clip)?);
                adapter.window().request_redraw();
            }
        }
    }
    Ok(())
}
```

Передавайте в `clip` видимую часть клиентской области в физических
пикселях. После ввода, прокрутки, смены фокуса, размера или DPI обновите
границы поля, вызовите `sync_ime` и опубликуйте свежий снимок. В
`TextEditor::access_snapshot` можно передать логические координаты и
масштаб окна. Для физических координат масштаб равен `1.0`.

`selection_utf16` возвращает неподвижный и активный концы выделения в единицах
UTF-16. `select_utf16` отклоняет позицию внутри суррогатной пары или
графемы. `composition_utf16` показывает диапазон предварительного ввода.
Во время композиции поле доступно для чтения. Потеря фокуса отменяет
предварительный ввод. Команда для устаревшего снимка возвращает
`StaleSnapshot`. Лимит очереди равен 16 запросам, число отброшенных
запросов возвращает `take_dropped`. Графема длиннее 255 байт UTF-8
не помещается в `character_lengths` AccessKit и даёт `GraphemeTooLong`.

Действия AccessKit включают `Focus`, `Blur`, `SetTextSelection`, `SetValue`
и `ReplaceSelectedText`. В Windows выделение задаёт `TextPatternRange.Select`,
а `ValuePattern.SetValue` заменяет значение целиком. Замена только выделенной
части доступна через API AccessKit.

Адаптер обслуживает одно поле и одно выделение. Фокус окна остаётся
под управлением приложения. `Application::run_with_text_input` сам
не устанавливает провайдер UI Automation. Каретка доступна через
вырожденное выделение `GetSelection`. В этой версии нет `GetCaretRange`,
`GetVisibleRanges`, `FindText` и отдельных событий `TextEditPattern`
для композиции IME.

## Модель редактирования

```rust
use yuyib_ui_text::{TextEditError, TextEditLimits, TextEditor};

fn main() -> Result<(), TextEditError> {
    let mut field = TextEditor::new("Ёж", TextEditLimits::default())?;
    field.set_focused(true);
    field.select_all()?;
    field.set_preedit("е\u{301}", Some((4, 4)))?;
    assert_eq!(field.text(), "Ёж");
    field.replace_selection("е\u{301}")?;
    field.backspace()?;
    assert_eq!(field.text(), "");
    assert!(field.undo());
    assert_eq!(field.text(), "е\u{301}");
    Ok(())
}
```

По умолчанию поле вмещает 16 КиБ, 256 логических строк и 64 шага
истории. `max_lines = 1` отключает переносы, `max_history = 0` отключает
историю. Поле приводит разрывы строк к LF. Лимиты ввода и раскладки
проверяются до применения правки. Превышение лимита оставляет прежнее
значение и выделение.

Измеряйте `display_text()` вместе с предварительным вводом IME.
`text()` содержит подтверждённое значение. Индексы выделения считаются
в байтах UTF-8 по границам графем. Позиции IME отсчитываются от начала
композиции. `TextEditor::layout_at` сохраняет графему целой, даже когда
шрифт разбивает её на несколько кластеров. Внутри лигатуры он делит
ширину поровну между графемами, чтобы поставить каретку между буквами.

## Измеренный текст

Передайте в `ShapedText::layout_at` то же начало области, что и в
`TextDrawList::translated`. Учтите отступы и прокрутку. Все координаты
заданы в логических пикселях. При прокрутке можно менять начало области
без повторного вызова `shape`.

Пример принимает путь к шрифту первым аргументом. Он находит каретку
по щелчку и выделяет первое слово.

```rust
use yuyib_ui_text::{FontSource, TextEngine, TextLayoutOptions, TextLimits};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("Укажите файл шрифта")?;
    let mut engine = TextEngine::from_source(FontSource::file(path), TextLimits::default())?;
    let text = engine.shape("Ёж идёт домой", TextLayoutOptions {
        max_width: Some(80.0),
        ..Default::default()
    })?;
    let layout = text.layout_at(24.0, 12.0).unwrap();
    let hit = layout.hit_test(30.0, 18.0).unwrap();
    let caret = layout.caret(hit.caret.byte_index, hit.caret.affinity);
    assert_eq!(caret, Some(hit.caret));
    let rects = layout.selection_rects(0.."Ёж".len());
    println!("{rects:?}");
    Ok(())
}
```

На границе переноса одному смещению могут соответствовать две позиции.
`TextAffinity::Before` ставит каретку в конец предыдущей строки,
`TextAffinity::After` ставит её в начало следующей.
При смене направления письма эти стороны тоже могут расходиться.
Сохраняйте индекс вместе с `affinity`.

Для обычного `ShapedText::layout_at` действуют следующие правила.

- Индексы считаются в байтах UTF-8 исходной строки. Каретка возможна
  на границе измеренного кластера или на пустой строке. Внутри лигатуры,
  пары CRLF или LFCR, серии скрытых при переносе пробелов и за пределами
  текста `caret` возвращает `None`.
- `selection_rects` включает целиком каждый кластер, который пересекает
  диапазон. При смешанном направлении письма на строке возможны несколько
  прямоугольников. Пустой диапазон и разрывы строк не дают подсветки.
- За пределами текста и на пустой строке `hit_test` возвращает ближайшую
  каретку с `inside = false`. Это позволяет продолжать выделение мышью.
  Границы видимой области проверяет приложение. Для бесконечных координат
  и `NaN` методы `layout_at` и `hit_test` возвращают `None`.
