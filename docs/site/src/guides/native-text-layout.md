# Каретка и выделение в Native UI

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

## Ограничения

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
