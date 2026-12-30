# yuyib-ui-text

`TextEngine` измеряет текст из заданного шрифта. `TextEditor` хранит значение,
выделение, историю и предварительный ввод IME. Подробности раскладки и
работы с байтами UTF-8 есть в [руководстве](../../docs/site/src/guides/native-text-layout.md).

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

На Windows доступны `TextPattern` и `ValuePattern` для одного именованного
поля. Клиент может читать текст, перемещать каретку, выделять графемы
и менять всё значение. `ReplaceSelectedText` доступен в API AccessKit.
Остальные виджеты и дочерние окна в это дерево не входят. UI Automation
видит отображаемое значение вместе с предварительным вводом IME.
Не включайте провайдер для секретных данных.

В обычном окне действия требуют системного фокуса. Во время композиции
IME изменения текста и выделения отклоняются. Потеря фокуса отменяет
предварительный ввод. Приостановка приложения завершает сеанс редактирования.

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
- Очередь вмещает 16 запросов. За одно пробуждение хост разбирает до 16.
  `on_rejected` получает `Dropped(n)` для переполнения или слишком большого
  значения, `Action(error)` для отклонённой команды. Ответ UIA асинхронный.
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
cargo +1.101.0 run --locked -p yuyib-ui-text --features windows-accessibility --example windows_text_access -j 1
cargo +1.101.0 test --locked --release -p yuyib-app --features windows-accessibility --lib -j 1 selection_snapshot_cost -- --ignored --nocapture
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
