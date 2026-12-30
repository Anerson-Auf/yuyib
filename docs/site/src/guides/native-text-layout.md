# Ввод и выделение текста в Native UI

## Поле ввода

Запустите пример из корня проекта. В Windows он открывает Segoe UI.
Для другого шрифта передайте путь к файлу после `--headless`.

```sh
cargo +1.101.0 run --locked -p yuyib-app --features ui-text --example native_text_input -j 2 -- --headless
```

С `--headless` пример воспроизводит события и проверяет пиксели четырёх
кадров без окна. Уберите этот флаг для интерактивного режима.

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
