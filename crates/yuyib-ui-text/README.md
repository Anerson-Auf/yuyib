# yuyib-ui-text

`TextEngine` измеряет текст в заданных приложением шрифтах. `TextEditor` хранит значение,
выделение, историю и предварительный ввод IME. Подробности раскладки и
работы с байтами UTF-8 есть в [руководстве](../../docs/site/src/guides/native-text-layout.md).

## Смешанные подписи и поля

Для надписи «Слой א» приложению достаточно передать Consolas и Arial в этом
порядке. При включённой опции `ui-text` у `yuyib-app` один и тот же источник
подходит для `ApplicationUi::with_text` и `NativeTextInput::new`.

```rust
use std::path::Path;
use yuyib_app::NativeUiTextConfig;
use yuyib_ui_text::{FontSet, FontSource, TextError, TextLimits};

fn text_config(primary: &Path, fallback: &Path) -> Result<NativeUiTextConfig, TextError> {
    let sources = [FontSource::file(primary), FontSource::file(fallback)];
    let fonts = FontSet::new(sources, TextLimits::default().max_font_bytes)?;
    Ok(NativeUiTextConfig::new(FontSource::Set(fonts)))
}
```

`FontSet::new` принимает также `FontSource::bytes`. Файлы читаются один раз.
Поиска по системным каталогам нет. Клоны делят неизменяемые данные.
`from_source` с одиночным `File` или `Bytes` сохраняет прежнее поведение,
включая глиф с индексом 0 при отсутствии символа. При полном переборе
вариантов `FontSource` в приложении добавьте ветвь `Set`.

Для каждой графемы движок выбирает первое начертание с полным покрытием.
Если нужен другой шрифт для комбинируемого знака, вместе с ним переходит
базовая буква. Соседние графемы с одним шрифтом формируются вместе.
Переносы, направление письма, каретка и выделение используют ту же раскладку.
При переносе по глифам группа с одним диапазоном байтов остаётся на одной
строке, даже если она шире доступной области. Отсечение задаёт хост.
Наличие глифов само по себе не гарантирует конкретную лигатуру или цветное
представление эмодзи. Предварительный ввод измеряйте по `editor.display_text()`.

`fonts.faces()[glyph.font_index as usize]` даёт номер источника `source_index`,
номер начертания в файле `face_index` и исходное имя семейства `family`.
Индексы начинаются с нуля. Коллекции TTC разворачиваются по порядку,
одинаковые имена и повторные файлы сохраняют отдельные позиции.

- Общий бюджет байтов проверяется до разбора таблиц. По умолчанию у
  движка и растеризатора по 64 МиБ на весь набор. Повторный источник
  учитывается ещё раз. При превышении `FontTooLarge` для файла сообщает
  число прочитанных байтов, чтение останавливается на первом лишнем байте.
- На набор отведено `MAX_FONT_FACES`, 32 начертания с учётом коллекций.
  `FontFaceLimit` отклоняет превышение до загрузки. `InvalidFontFace`
  указывает номер источника и повреждённого начертания. Пустой и вложенный
  наборы дают `EmptyFontSet` и `NestedFontSet`.
- `TextError::MissingGlyph { text_range, face_count }` указывает байты
  непокрытой графемы в исходном UTF-8, включая предшествующие переводы
  строк. Верхняя граница исключена. В поле `LayoutRejected` сохраняет
  предыдущее значение и выделение.
- Для повторяющихся графем вне основного шрифта сохраняются до 256 решений
  в пределах одного абзаца. Дальше поиск продолжается без пополнения кэша.
  По умолчанию запрос ограничен 1 МиБ текста, 10 000 строк и 1 000 000 глифов.

В [примере растеризации](../yuyib-ui-text-render/README.md#два-шрифта-в-одном-атласе)
показаны повторное использование атласа и проверка пикселей на GPU.

## Обмен текстом между полями

При включённой опции `ui-text` у `yuyib-app` приложение само подключает
`TextClipboard`. Два поля могут разделять один `MemoryClipboard`. Он хранит
только последнее значение в памяти процесса. Системный буфер Windows не
открывается. Вызов `set_clipboard(None)` отключает адаптер у одного поля.

```rust
use std::sync::Arc;
use yuyib_app::{NativeTextInput, TextInputResponse};
use yuyib_ui_text::clipboard::{ClipboardAction, MemoryClipboard};

fn connect(source: &mut NativeTextInput, target: &mut NativeTextInput) {
    let clipboard = Arc::new(MemoryClipboard::new(16 * 1024));
    source.set_clipboard(Some(clipboard.clone()));
    target.set_clipboard(Some(clipboard));
    target.set_clipboard_export_allowed(false);
}

fn paste_from_menu(active: &mut NativeTextInput) -> TextInputResponse {
    active.clipboard_action(ClipboardAction::Paste)
}
```

Действие принимает поле в фокусе активного окна. Команду меню можно вызвать
через `clipboard_action`, если меню сохранило фокус поля. Во время композиции
IME, при попытке скопировать или вырезать пустое выделение и при вставке
пустой строки поле возвращает `Ignored`. Клавиши определяются по физической
позиции.

| Действие | Сочетания и отдельные клавиши |
| --- | --- |
| Копировать | Ctrl+C, Ctrl+Insert, `Copy` |
| Вырезать | Ctrl+X, Shift+Delete, `Cut` |
| Вставить простой текст | Ctrl+V, Ctrl+Shift+V, Shift+Insert, `Paste` |

В `Application::run_with_text_input` события передаёт само приложение.
Собственный хост отправляет каждое событие один раз через `handle_window_event`
или `WinitProfileAdapter::route_shortcut_event`. Во втором случае после смены
фокуса вне маршрутизации вызовите `sync_keyboard_focus`. Синтетические
нажатия и повторы не выполняют перенос. Для `handle_key` хост сам отбирает
первое нажатие. AltGr остаётся доступным для ввода. Win+V не вызывает адаптер.

- Успех копирования даёт `Copied`. Вырезание и вставка дают `Updated`.
  Выделение передаётся в логическом порядке UTF-8 с LF. Вырезание сначала
  проверяет будущую раскладку, затем записывает выделение и только после
  успешной записи меняет поле. При включённой истории одно изменение занимает
  один шаг. В полном `match` по `TextInputResponse` добавьте ветви `Copied` и
  `ClipboardRejected`.
- `ClipboardRejected` сообщает `Unavailable`, `ExportDisabled`, `ReadFailed`,
  `WriteFailed`, `TooManyBytes` или `InvalidUtf8`. Собственный адаптер должен
  проверить лимит до выделения памяти, вернуть весь текст без усечения и
  подтвердить запись целиком. Вызовы синхронные. Занятый `MemoryClipboard`
  сразу возвращает `Unavailable`. Запрет экспорта блокирует запись через
  адаптер, поле остаётся доступным приложению и средствам доступности.
- Поле повторно проверяет размер и UTF-8. Лимит `TextEditLimits::max_bytes`
  действует отдельно на вход до преобразования CRLF в LF и на результат
  замены. По умолчанию это 16 КиБ, 256 логических строк и 64 состояния
  истории. Лимит `MemoryClipboard::new` задаётся отдельно. Нарушение
  ограничений редактора даёт `Rejected`, ошибка измерения даёт
  `LayoutRejected`. Хост с UI Automation проверяет предел в 255 байт на
  графему до записи в буфер, в том числе при удалении разделителя. При
  отказе сохраняются текст, выделение, каретка и история.

[Пример с двумя полями](../yuyib/examples/native_text_input_clipboard.rs)
работает без окна. Опция `--gpu` сверяет отдельные части кадров до правок,
после отмены и повтора. Опция `--bench` измеряет вырезание, вставку и
повторное выделение без отрисовки.

```powershell
$font = Join-Path $env:WINDIR 'Fonts/segoeui.ttf'
cargo +1.101.0 run --release --locked -j 1 -p yuyib --no-default-features --features ui --example native_text_input_clipboard -- $font --gpu --bench
```

## Системный буфер Windows

Включите `windows-clipboard` у `yuyib-app`. Опция включает `ui-text`.
Укажите, какие поля могут обмениваться данными с другими приложениями.
Подключение адаптера само по себе не читает и не меняет буфер.

```rust
use yuyib_app::NativeTextInput;

fn connect(title: &mut NativeTextInput, private_note: &mut NativeTextInput) {
    title.use_windows_clipboard();
    private_note.set_clipboard_export_allowed(false);
    private_note.use_windows_clipboard();
}
```

Для отключения вызовите `field.set_clipboard(None)`. Замена адаптера
сохраняет запрет экспорта. Действуют те же сочетания клавиш и команды
меню, что и у `MemoryClipboard`. Для ручной работы в окне запустите
[пример](../yuyib-app/examples/native_text_input.rs) с явным флагом.
В этом режиме копирование и вырезание заменяют содержимое буфера Windows.

```powershell
cargo +1.101.0 run --locked -j 1 -p yuyib-app --features windows-clipboard --example native_text_input -- --windows-clipboard
```

### Ограничения

- Поддерживается простой текст [`CF_UNICODETEXT`](https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats).
  На выходе используются UTF-16, CRLF и завершающий ноль. При вставке
  поле преобразует CRLF в LF. Встроенный ноль при записи, непарный
  суррогат и отсутствие конца строки при чтении приводят к отказу.
- На одну команду действует меньший из двух лимитов, бюджет поля и 1 МиБ
  UTF-8. Учитываются оба байта CRLF. Если добавление CR превысит лимит,
  вырезание сохранит выделение и прежний буфер. Адаптер просматривает
  максимум `limit + 1` кодовых единиц UTF-16. При записи временный массив
  и блок Windows занимают до `2 × (limit + 1)` байт каждый без округления
  аллокатора.
- Вызов синхронный на потоке ввода. Приложение не опрашивает буфер
  в фоне. При занятости буфера или отсутствии текста поле возвращает
  `ClipboardRejected(Unavailable)` без повторных попыток. Другой владелец
  может задержать чтение, если формирует данные по запросу.
- При ошибке чтения или записи поле сохраняет текст и историю. Если
  [`SetClipboardData`](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setclipboarddata)
  завершается ошибкой после `EmptyClipboard`, прежние форматы Windows
  уже могут быть потеряны. Буфер и история поля независимы.
- Для собственного хоста есть `yuyib_platform::clipboard::read_text(limit)`
  и `write_text(text, limit)` с опцией `windows-clipboard` у `yuyib-platform`.
  Эти функции работают напрямую. Проверки фокуса, IME и политики поля
  выполняет `NativeTextInput`.

### Проверка без системного буфера

В тестах платформы используются настоящие блоки памяти Windows и
невидимое окно для сообщений. Все операции обмена выполняются на
тестовых данных в памяти процесса. Тесты приложения проверяют команды
полей с заданными ответами адаптера. Пример с `--headless` отклоняет
сочетание с `--windows-clipboard`.

```powershell
cargo +1.101.0 test --locked -j 1 -p yuyib-platform -p yuyib-app -p yuyib-ui-text --features yuyib-app/windows-clipboard,yuyib-app/windows-accessibility --lib -- clipboard initial_editor_focus --test-threads=2
cargo +1.101.0 run --locked -j 1 -p yuyib-app --features windows-clipboard --example native_text_input -- --headless
```

## Одно поле в Windows

У `yuyib-app` включите `windows-accessibility`. Эта опция включает `ui-text`
и одноимённую возможность `yuyib-ui-text`. Обычный `run_with_text_input`
по-прежнему работает без системного провайдера.

```rust
use yuyib_app::{Application, ApplicationError, NativeTextInput, WindowsTextAccess};
use yuyib_ui::{Point, Rect};

fn run(field: NativeTextInput) -> Result<(), ApplicationError> {
    let access = WindowsTextAccess::new("Заметка")
        .on_rejected(|error| eprintln!("{error}"));
    Application::new().run_with_accessible_text_input(
        field,
        access,
        |size| Rect { origin: Point::new(0, 0), size },
        |editor, response| {
            println!("{response:?}  {:?}", editor.selection().range());
        },
    )
}
```

`Application` создаёт окно скрытым, подключает `WindowsTextAdapter`
к тому же HWND, что и WGPU, затем показывает окно. Повторный `resumed`
сохраняет провайдер. Размеры поля, прокрутка, координаты каретки и
обрезка заданы в физических пикселях клиентской области. При смене DPI
повторно применять коэффициент масштаба к ним не нужно.

Для каждого поля Windows предоставляет `TextPattern` и `ValuePattern`.
Клиент может читать текст, перемещать каретку, выделять графемы
и менять всё значение. `ReplaceSelectedText` доступен в API AccessKit.
По умолчанию провайдер публикует только поля этого окна. UI Automation
видит отображаемое значение вместе с предварительным вводом IME.
Не включайте провайдер для секретных данных.

В обычном окне действия требуют системного фокуса. Во время композиции
IME изменения текста и выделения отклоняются. Потеря фокуса отменяет
предварительный ввод. Приостановка приложения завершает сеанс редактирования.
Позицию каретки можно читать как пустое выделение через `GetSelection`.
Адаптер не предоставляет `GetCaretRange`, `GetVisibleRanges`, `FindText`
и отдельные события композиции `TextEditPattern`.

## Группа полей в одном окне

Для свойств слоя зарегистрируйте по одному `NativeTextInput` на значение.
Ключ становится `AutomationId`. Название можно переводить и повторять.
Перед запуском можно вызвать `focus`, чтобы выбрать первое поле.

```rust
use yuyib_app::{Application, NativeTextGroup, NativeTextInput, WindowsTextAccess};
use yuyib_ui::{Point, Rect, Size};

fn properties(name: NativeTextInput, note: NativeTextInput) -> Result<(), Box<dyn std::error::Error>> {
    let mut group = NativeTextGroup::new();
    group.insert("layer.name", "Имя слоя", name)?;
    group.insert("layer.note", "Заметка", note)?;
    group.focus("layer.name")?;
    Application::new().run_with_accessible_text_group(
        group,
        WindowsTextAccess::new("Слои").on_rejected(|e| eprintln!("{e}")),
        |key, size, scale| {
            let height = (64.0 * scale).round() as u32;
            let y = if key == "layer.name" { 0 } else { height as i32 };
            Rect { origin: Point::new(0, y), size: Size::new(size.width, height) }
        },
        |fields, key, response| {
            if let Some(field) = fields.get(key) {
                println!("{key} {response:?} {:?}", field.editor().selection().range());
            }
        },
    )?;
    Ok(())
}
```

При изменении DPI или размера окна функция раскладки получает физический
размер окна и текущий масштаб. Возвращайте границы в физических пикселях.
Полностью обрезанное поле покидает дерево и теряет фокус. Щелчок выбирает
верхнее поле. Tab и Shift+Tab обходят поля в порядке регистрации и обратно.
`set_state` с `TextFieldState::Disabled` оставляет текст доступным для чтения,
`Hidden` исключает поле из отрисовки и дерева. `remove` возвращает редактор.
Повторная регистрация с тем же ключом получает новый идентификатор узла.

За раз редактируется одно поле. У каждого свои выделение, прокрутка и история.
Запрос `Focus` от UI Automation работает только в активном окне. Смена поля
отменяет композицию. До нового `Ime::Enabled` поздний `Commit` игнорируется.
Оба конца диапазона должны принадлежать этому полю и лежать на границах
графем. `select_utf16` принимает смещения UTF-16, `editor().selection()`
возвращает байтовые смещения UTF-8.

Для своего цикла Winit создайте `WindowSnapshot::new` и добавьте через `push`
снимки `Arc::new(editor.access_field(identity, label, layout, clip, scale)?)`.
В `FieldIdentity` сохраняйте `key` и ненулевой `instance` до удаления поля.
При новой регистрации выделите новый номер. Передайте снимок окна в
`WindowsTextAdapter::attach`. Разбирайте `next_checked_request` на потоке окна,
проверяйте фокус, обновляйте нужный редактор и вызывайте `publish` до следующей
команды. Повторно используйте `Arc` неизменённых полей для частичного обновления.

Группу задаёт приложение в коде. Встроенный Inspector пока не создаёт
такие поля. Статус `yuyib.application` в Editor остаётся `Unavailable`.

## Кнопки и переключатели ApplicationUi

Для панели без полей вызовите `Application::run_with_accessible_ui`.
В окне с редакторами передайте `WindowsTextAccess::new("Слои").with_ui_controls()`
в метод запуска поля или группы. Оба варианта используют один провайдер
на HWND. Он берёт подписи и значения из `UiTree`, а границы из того же
`UiLayout`, что и отрисовка. При `UiDpiPolicy::PhysicalPixels` масштаб
равен единице. При `LogicalPixels` провайдер использует `ApplicationUi::scale`
и округляет края так же, как рендерер. Границы текстовых полей и клиентской
области уже заданы в физических пикселях.

`Invoke` кнопки и `Toggle` флажка или переключателя попадают в обычный
обработчик `UiResponse`. В `with_rebuilding_input` обновите модель и верните
дерево для отрисовки. Сначала разберите весь пакет ответов через `ActionMap`
исходного дерева, затем обновите привязки. Фокус и смещения прокрутки
сохраняются по `WidgetId`.

```rust
use yuyib_app::{Application, ApplicationUi, NativeUiTextConfig, WindowsTextAccess};
use yuyib_input::{UiDpiPolicy, WinitUiAdapter};
use yuyib_ui::{WidgetId, components::{checkbox, column}};

fn panel(font: NativeUiTextConfig) -> Result<(), Box<dyn std::error::Error>> {
    let view = |grid| column(WidgetId::new(1))
        .child(checkbox(WidgetId::new(2), "Сетка", grid, |value| value))
        .build();
    let (tree, mut actions) = view(false)?;
    let adapter = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels)?;
    let ui = ApplicationUi::new(tree).with_text(font)?
        .with_rebuilding_input(adapter, move |events, _, _| {
            let Some(grid) = events.iter().rev().find_map(|e| actions.resolve(e))
                else { return Ok(None) };
            let (next, bindings) = view(grid)?;
            actions = bindings;
            Ok(Some(next))
        });
    Application::new().ui(ui).run_with_accessible_ui(
        WindowsTextAccess::new("Вид").on_rejected(|e| eprintln!("{e}"))
    )?;
    Ok(())
}
```

`ApplicationUi::automation_id(id)` возвращает `ui:` и 16 шестнадцатеричных
цифр. Выбирайте ключ записи независимо от подписи и позиции. Пока видны
тот же ключ и роль, `RuntimeId` сохраняется. Смена роли, удаление,
полное отсечение и отключение панели выводят старый узел из дерева.
Частично видимые границы обрезаются по окну и области прокрутки.
Для `UniformList` передавайте в `rows` состояние ввода из обработчика.
Размер в `with_rebuilding_input` задан в единицах раскладки. При `Scrolled`
возвращайте дерево с текущими строками, включая кадры инерции. Вне области
просмотра строка недоступна для UI Automation. При возврате фокус клавиатуры
восстанавливается по ключу, а объект UI Automation получает новый `RuntimeId`.

Провайдер публикует плоский список полей, кнопок, флажков и переключателей.
В Windows роль `Switch` представлена кнопкой с `TogglePattern`. Подписи,
изображения, пользовательские виджеты, полосы прокрутки и дочерние окна
отдельных узлов не получают. Действия сохраняют выделение редактора.
Лишь явный `Focus` в активном окне переводит фокус на элемент. Во время
композиции IME элементы временно недоступны. Обычная клавиатурная навигация
по группе полей остаётся отдельной.

Для своего цикла добавьте в `WindowSnapshot` поля, затем листовые узлы
через `push_control` с уникальным номером от 1 до 2 147 483 647.
После удаления выдайте новый номер. Читайте `next_window_request` на потоке
окна и различайте `WindowRequest::Text` и `WindowRequest::Control`.
После каждого изменения публикуйте новый снимок до следующей команды.

## Ошибки и ограничения

- Пустое имя, имя из пробелов или имя с NUL возвращает `InvalidLabel`
  до запуска цикла. Ошибки установки и построения дерева доступны через
  `ApplicationUiError::TextAccess`. Одна графема AccessKit занимает не более
  255 байт UTF-8. До запуска хост проверяет также значения, которые вернутся
  при отмене композиции или нажатии Escape. При превышении лимита во время ввода
  `on_rejected` сообщает `Action(GraphemeTooLong)`. Значение, выделение и
  история сохраняются.
- По умолчанию `TextEditLimits` разрешает 16 КиБ UTF-8, 256 логических строк
  и 64 состояния истории. Переполнение при измерении даёт `LayoutRejected`
  с сохранением прежнего значения.
- Группа вмещает 8 полей, включая скрытые. Ключ содержит от 1 до 64
  латинских букв, цифр или знаков `.`, `_`, `-`. Метка поля занимает до
  256 байт UTF-8. Лимиты редактора не должны превышать значения по умолчанию.
  `TextGroupError` различает `InvalidId`, `DuplicateId`, `UnknownId`, `FieldLimit`,
  `BudgetExceeded`, `FocusConflict`, `Unavailable` и `Snapshot(error)`.
- Панель ограничена 4096 смонтированными виджетами, в том числе контейнерами,
  и 256 видимыми элементами управления. Непустая подпись без NUL занимает
  до 256 байт UTF-8. `WindowsTextError::Control` содержит `UiAccessError`
  с причиной отказа. `MissingUi` и `MissingInput` указывают на настройку
  приложения. `LogicalCoordinates` означает выход за пределы координат
  при текущем масштабе. `TreeLimit`, `ControlLimit`,
  `InvalidLabel(id)` и `IdentityExhausted` прерывают построение снимка.
  `InputPending` означает, что сначала нужно обработать ввод Winit.
  `InactiveWindow` сообщает об отсутствии системного фокуса в обычном
  режиме или о запросе фокуса в скрытом тестовом окне.
- Поля и элементы управления делят 16 мест в очереди. За одно пробуждение хост
  разбирает до 16 запросов. `on_rejected` получает `Dropped(n)` при переполнении,
  отсутствии цели или слишком большом значении. `Action(StaleSnapshot)` означает
  смену снимка поля. Для фокуса и команд панели важен весь снимок окна.
  `Action(InvalidPosition)` сообщает о неверной границе, `Action(Composing)`
  о занятом IME выделении. Ответ UIA асинхронный.
  Подтверждайте результат повторным чтением.
- Для собственного цикла Winit передайте в `WindowsTextAdapter::attach`
  ещё не показанное и не активированное окно или его `Arc`, первый снимок
  и функцию пробуждения. На одном HWND допускается один провайдер.
  При попытке повторной установки или сбое регистрации Win32 сам AccessKit
  может вызвать `panic!`. Хост сохраняет адаптер между вызовами `resumed`.

## Проверка

```powershell
cargo +1.101.0 run --locked -p yuyib-app --features windows-accessibility --example native_text_access -j 1
cargo +1.101.0 run --locked -p yuyib-app --features windows-accessibility --example native_text_access -j 1 -- --ime
cargo +1.101.0 run --locked -p yuyib-app --features windows-accessibility --example native_text_group -j 1
cargo +1.101.0 run --locked -p yuyib-app --features windows-accessibility --example native_text_group -j 1 -- --ime
cargo +1.101.0 run --locked -p yuyib-app --features windows-accessibility --example native_ui_access -j 1
cargo +1.101.0 run --locked -p yuyib-app --features windows-accessibility --example native_ui_access -j 1 -- --text
cargo +1.101.0 run --locked -p yuyib-app --features windows-accessibility --example native_ui_access -j 1 -- --ime
cargo +1.101.0 test --locked --release -p yuyib-app --features windows-accessibility --lib -j 1 control_update_cost -- --ignored --nocapture
cargo +1.101.0 run --locked -p yuyib-ui-text --features windows-accessibility --example windows_text_access -j 1
cargo +1.101.0 test --locked -p yuyib-app --features windows-accessibility --lib -j 1 selection_paints_only_its_field -- --ignored
cargo +1.101.0 test --locked --release -p yuyib-app --features windows-accessibility --lib -j 1 selection_snapshot_cost -- --ignored --nocapture
cargo +1.101.0 test --locked --release -p yuyib-app --features windows-accessibility --lib -j 1 group_update_cost -- --ignored --nocapture
```

`native_text_access` использует `with_hidden_window` и проверяет окно
`Application` с WGPU. `windows_text_access` показывает подключение к Winit
вручную. Нужны Windows PowerShell, разрешённый `Add-Type` и шрифт Segoe UI.

Клиент сверяет HWND и PID до чтения поля и отключает
[автофокус UI Automation](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomation2-get_autosetfocus).
В скрытом режиме разрешены выделение и замена в заранее открытом сеансе
с синтетическим текстом. Запрос фокуса отклоняется. Проверка охватывает
эмодзи, кириллицу с комбинируемым знаком, иврит, очистку и ввод японского
текста. Пример `Application` дополнительно меняет ширину окна и проверяет
отказ для 65 байт при лимите 64. В режиме `--ime` редактор стартует с
синтетической композицией. Клиент проверяет режим чтения и сохранение
выделения после отклонённой команды и изменения размера окна. Системный
IME в скрытом окне не включается. На клиент отводится 20 секунд.

`native_text_group` находит два поля с одинаковой меткой по `AutomationId`.
Клиент проверяет отклонение выделения в неактивном поле, геометрию после
изменения ширины, выделение и замену в каждом поле. Старые ссылки на скрытое
и удалённое поля возвращают `ElementNotAvailableException`. После повторной
регистрации ключа клиент сверяет новый `RuntimeId` и неизменный `RuntimeId`
соседнего поля. Между правками приложение явно переключает сеанс.
`--ime` проверяет защиту предварительного ввода в первом поле.
`selection_paints_only_its_field` сверяет пиксели на отдельной текстуре WGPU
после выделения, смены фокуса, скрытия и удаления полей.
`group_update_cost` измеряет выделение и переходы по Tab вместе с обновлением
дерева на восьми полях по 64 байта и по 16 КиБ без вызовов COM и отрисовки.

`native_ui_access` вызывает `Invoke` и два `Toggle`, сверяет размер кнопки
после изменения ширины и доступность трёх строк из 100 000 после прокрутки.
В режиме `--text` клиент проверяет сохранение текста и выделения.
В режиме `--ime` команда `Toggle` возвращает `UIA_E_ELEMENTNOTENABLED`.
`control_update_cost` измеряет перестроение списка, раскладку и обновление
снимка для десяти видимых строк без COM и GPU.
