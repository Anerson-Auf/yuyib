# Профили ввода Yuyib

`InputProfile` связывает клавиши, кнопки и оси с `ActionId`.
`WinitProfileAdapter` объединяет клавиатуру, мышь и один геймпад, затем
передаёт изменения в `ActionStates`. Хост владеет окном, файлом и границей кадра.

## Проверка без окна

```sh
cargo +1.101.0 run --locked -p yuyib-input --example input_profile -j 1
cargo +1.101.0 run --locked -p yuyib-input --example input_profile --release -j 1 -- --bench
cargo +1.101.0 run --locked -p yuyib-input --example input_profile --features gamepad -j 1 -- --poll
```

[Пример](examples/input_profile.rs) сохраняет настройки во временный файл,
загружает их, воспроизводит события и проверяет отказ на оборванной записи.
После переназначения Enter заменяет пробел. `--bench` измеряет разбор файла
в памяти и обработку 0, 4 и 256 изменений за кадр. `--poll` однократно опрашивает
`gilrs`. Пример работает и без подключённого контроллера.

## Клавиатура в Native UI

Передайте `WindowEvent` один раз в `WinitProfileAdapter::route_keyboard_event`.
Хост хранит `ViewState`, одно поле `NativeTextInput` из `yuyib-app` с флагом
`ui-text` и один адаптер на окно. Без поля передайте `&mut ()`. Для уже
разобранной клавиши есть `route_key` с теми же правилами.

```rust
use winit::{event::WindowEvent, keyboard::{KeyCode, ModifiersState}};
use yuyib_app::{NativeTextInput, TextInputResponse};
use yuyib_input::{KeyboardRoute, WinitProfileAdapter};
use yuyib_ui::{UiError, components::{View, ViewState}};

fn route<V: View>(
    event: &WindowEvent,
    input: &mut WinitProfileAdapter,
    view: &mut ViewState<V>,
    field: &mut NativeTextInput,
    save: &V::Action,
) -> Result<KeyboardRoute<TextInputResponse>, UiError> {
    input.route_keyboard_event(event, view, field, |_, key, mods| {
        (key == KeyCode::KeyS && mods == ModifiersState::CONTROL)
            .then(|| save.clone())
    })
}
```

1. Модальное меню `ViewState` забирает клавиатуру и снимает фокус поля.
   Esc закрывает меню и возвращает фокус кнопке. Команды основного слоя
   остаются недоступны до следующего нажатия.
2. В поле с фокусом текст приходит из `KeyEvent::text` и событий IME.
   Esc отменяет композицию, следующий Esc отменяет правку. Tab снимает
   фокус поля. Enter подтверждает однострочный ввод. Даже `Ignored` внутри
   `KeyboardRoute::Text` исключает повторную отправку клавиши приложению.
3. В дереве Tab и Shift+Tab перемещают фокус. Пробел и Enter проходят
   через `ActionMap` активного слоя. Для сочетаний верните команду
   `View::Action` из функции разрешения. Она получает `ViewState` и может
   проверить `view.active().input().focused()` для конкретной строки.
4. Профиль получает клавишу без фокуса UI и без Ctrl, Alt или Super.
   В конце кадра вызовите `emit_frame`. При смене фокуса клавиатура
   отпускает свои действия. Удержание той же команды геймпадом сохраняется.

Только `KeyboardRoute::Other` передавайте дальше, например адаптеру указателя.
Чтобы открыть редактор из команды строки, вызовите `field.set_focused(true)`.
После клика, команды доступности или прямой смены фокуса вызовите
`input.sync_keyboard_focus(&view, &mut field)`, затем `field.sync_ime(window, clip)`.
При `KeyboardRoute::State` обработайте ответ поля на смену фокуса или модификаторов.
Обновляйте область IME после движения каретки и изменения размеров окна.

В отдельном режиме `Application::run_with_text_input` поле само принимает Tab,
ввод текста и IME. Если профиль подключён через `on_window_event`, в обработчике
`on_response` при получении фокуса полем вызовите `input.release_keyboard()`.
Он снимает прежние удержания без сброса других устройств.

Маршрутизация синхронна. На событие приходится не более одной команды.
Фильтр хранит одну клавишу повтора и признак AltGr. Новая очередь событий
не создаётся. У поля по умолчанию 16 КиБ UTF-8 на значение и предварительный
ввод, 256 строк и 64 снимка истории. Действуют также лимиты измерения текста.
При отказе `Rejected` и `LayoutRejected` остаются в ответе поля. Ошибка
`UiError` при перестроении сохраняет прежнее представление. Ни одна из этих
ошибок не передаёт нажатие профилю.

```sh
cargo +1.101.0 run --locked -p yuyib-input --example keyboard_routing --release -j 1 -- --bench
cargo +1.101.0 test --locked -p yuyib-input --test keyboard_routing -j 1
cargo +1.101.0 test --locked -p yuyib-app --lib --features ui-text -j 1 text_input::tests::routing
```

[Пример со списком](examples/keyboard_routing.rs) выбирает строку из 100 000,
вызывает Ctrl+S и возвращает клавиатуру приложению после закрытия панели.
`--bench` измеряет фильтрацию повтора и 10 000 переходов по Tab.
[Сквозной тест Windows](../yuyib-app/src/text_input/tests/routing.rs) добавляет
реальное поле с Segoe UI. Он проверяет ввод Unicode, предварительный текст,
подтверждение и отмену IME без создания окна.

## Сочетания для окна и панели

В [примере плана](examples/plan_shortcuts.rs) Ctrl+K, затем Ctrl+F находит
слой. Enter выбирает найденную строку через `ActionMap`. В списке Ctrl+S
сохраняет снимок выбранного слоя в памяти. Ctrl+K, затем Ctrl+P скрывает
панель. Теперь Ctrl+S сохраняет состояние плана, а S без Ctrl доступна
профилю. Список из 100 000 слоёв создаёт видимые строки и соседей для Tab.

Для такой панели соберите `ShortcutMap<V::Action>` один раз. В обработчике
Winit вызывайте `route_shortcut_event` с этой картой. Он использует тот же
`ViewState::dispatch`, что и команды представления. Время `now` отсчитывайте
от одной точки, например через `start.elapsed()`.

```rust
use std::time::Duration;
use winit::{event::WindowEvent, keyboard::{KeyCode, ModifiersState}};
use yuyib_input::{
    KeyChord, KeyboardRoute, KeyboardTextInput, ShortcutError, ShortcutMap,
    ShortcutScope::{Window, Within}, WinitProfileAdapter,
};
use yuyib_ui::{UiError, WidgetId, components::{View, ViewState}};

#[derive(Clone)]
enum Command { SavePlan, SaveLayer, TogglePanel, Find }

fn bindings(list: WidgetId) -> Result<ShortcutMap<Command>, ShortcutError> {
    let ctrl = |key| KeyChord::new(key, ModifiersState::CONTROL);
    let mut keys = ShortcutMap::new(Duration::from_millis(750))?;
    keys.bind(Window, ctrl(KeyCode::KeyS), Command::SavePlan)?;
    keys.bind(Within(list), ctrl(KeyCode::KeyS), Command::SaveLayer)?;
    let prefix = ctrl(KeyCode::KeyK);
    keys.bind_sequence(Window, [prefix, ctrl(KeyCode::KeyP)], Command::TogglePanel)?;
    keys.bind_sequence(Window, [prefix, ctrl(KeyCode::KeyF)], Command::Find)?;
    Ok(keys)
}

fn route<V: View<Action = Command>, T: KeyboardTextInput>(
    input: &mut WinitProfileAdapter, view: &mut ViewState<V>, field: &mut T,
    keys: &ShortcutMap<Command>, event: &WindowEvent, now: Duration,
) -> Result<KeyboardRoute<T::Response>, UiError> {
    input.route_shortcut_event(event, view, field, keys, now)
}
```

1. У меню, поля и штатной навигации сохраняется приоритет. Нажатия для IME,
   мёртвые клавиши, Ctrl+Alt и правый Alt зарезервированы для системного
   ввода. Привязка использует физический `KeyCode` и точные модификаторы.
   Текст поля приходит из Winit, включая AltGr и составные символы.
   Начало композиции снимает удержания клавиатуры в профиле. Удержания
   мыши и геймпада сохраняются.
2. Для первой клавиши проверяются видимый элемент с фокусом и его предки
   от ближайшего к корню. Затем проверяется `Window`. Первая подходящая
   область владеет всей последовательностью. Если продолжение не совпало,
   вторая клавиша один раз обрабатывается как новое нажатие.
3. Начало последовательности возвращает `KeyboardRoute::Consumed`.
   Повторы и синтетические нажатия не запускают команды и не продлевают
   ожидание. Отдельное нажатие Shift или Ctrl не завершает сочетание.
   Отпускание клавиши по-прежнему снимает удержание профиля.
   При ошибке `UiError` команда не передаётся профилю.
4. `shortcut_deadline()` задаёт время пробуждения. На таймере вызовите
   `expire_shortcut(now)`. При поступлении события время проверяется
   автоматически. На границе таймаута и при ходе часов назад ожидание
   снимается. Первая клавиша повторно не отправляется.
5. Esc без Ctrl, Alt и Super отменяет ожидание. Смена фокуса, событие IME,
   смена ревизии дерева и установка профиля тоже снимают ожидание.
   После внешней смены фокуса вызовите `sync_keyboard_focus`. При замене
   представления с теми же ключами вызовите `cancel_shortcut()`. Замена
   карты или успешное добавление привязки учитывается на следующем событии.

В карте до `MAX_SHORTCUTS` (256) команд. Каждую можно вызвать одним
или двумя нажатиями.
Адаптер хранит одно незавершённое сочетание без введённого текста. Таймаут
от 1 мс до 10 с. `ShortcutError` различает `InvalidTimeout`, `Reserved`,
`Duplicate`, `AmbiguousPrefix` и `Full`. В одной области нельзя одновременно
назначить одиночную команду и начало последовательности на одну клавишу.
Tab, Enter и пробел без Ctrl, Alt и Super остаются у навигации.

Перед `input.replace_profile(next)` вызовите `keys.check_profile(&next)?`.
`ProfileConflict(key)` означает пересечение привязки окна с клавишей
профиля без модификаторов или только с Shift. Проверяются оба нажатия.
Даже при установке без проверки вне фокуса UI выигрывает профиль.
Типизированные команды представления не записываются в `yuyib.input`.

`route_shortcut_key` принимает уже разобранный `KeyStroke`. В этом режиме
хост сам распознаёт логические мёртвые клавиши и служебные клавиши IME.
События IME, фокуса и модификаторов передавайте в `route_shortcut_event`.

```sh
cargo +1.101.0 run --locked -p yuyib-input --example plan_shortcuts -j 1
cargo +1.101.0 run --locked --release -p yuyib-input --example plan_shortcuts -j 1 -- --bench
cargo +1.101.0 test --locked -p yuyib-input --test keyboard_routing -j 1
cargo +1.101.0 test --locked -p yuyib-app --lib --features ui-text -j 1 text_input::tests::routing
```

`--bench` заполняет карту до 256 команд и измеряет 100 000 нажатий Ctrl+S
с отпусканием и 2 000 переключений панели с перестройкой дерева.
Ввод воспроизводится без окна и системной отправки клавиш.

## Сохранение сочетаний панели

[Пример с уровнями](examples/level_shortcuts.rs) запускает два процесса по очереди.
Первый переназначает открытие панели и сохранение уровня, снимает привязку
проекта и выходит. Второй строит интерфейс с другими `WidgetId` и читает файл
при закрытой панели. Ctrl+K, затем Ctrl+L открывает панель. Enter выбирает
«Этаж 3», Ctrl+Shift+S сохраняет выбор в памяти. Снятая привязка Ctrl+S
остаётся отключённой. Пример использует временный каталог и удаляет свой файл.

```sh
cargo +1.101.0 run --locked -p yuyib-input --example level_shortcuts -j 1
cargo +1.101.0 run --locked --release -p yuyib-input --example level_shortcuts -j 1 -- --bench
```

`--bench` измеряет разбор, проверку и установку 256 двухшаговых команд
в памяти. Для обычных и предельно длинных записей выполняется по 1000
циклов. Файловые операции и запуск процессов в замер не входят.

Приложение регистрирует команды по постоянным именам. Каждому имени соответствует
одна привязка. Одно действие можно зарегистрировать под несколькими именами.
В файле хранятся только имена команд и нажатия. Область и действие определяет
реестр приложения. Для ввода передайте `registry.map()` в `route_shortcut_event`.

```rust
use std::{error::Error, path::Path, time::Duration};
use winit::keyboard::{KeyCode, ModifiersState};
use yuyib_input::{KeyChord, ShortcutRegistry, WinitProfileAdapter};
use yuyib_ui::WidgetId;

#[derive(Clone)]
enum Edit { Toggle, SaveLevel, SaveProject }

fn catalog() -> Result<ShortcutRegistry<Edit>, Box<dyn Error>> {
    let mut registry = ShortcutRegistry::new(Duration::from_millis(750))?;
    registry.register("panel.toggle", Edit::Toggle)?;
    registry.register("project.save", Edit::SaveProject)?;
    registry.register_in("levels", "level.save", Edit::SaveLevel)?;
    Ok(registry)
}

fn save_edit(
    registry: &mut ShortcutRegistry<Edit>, input: &mut WinitProfileAdapter,
    path: &Path, levels: WidgetId,
) -> Result<(), Box<dyn Error>> {
    let mut next = registry.profile().clone();
    let ctrl = |key| KeyChord::new(key, ModifiersState::CONTROL);
    next.set("panel.toggle", [ctrl(KeyCode::KeyK), ctrl(KeyCode::KeyL)])?;
    next.set("level.save", KeyChord::new(
        KeyCode::KeyS, ModifiersState::CONTROL | ModifiersState::SHIFT,
    ))?;
    next.unbind("project.save");
    registry.apply_and_save(input, next, path, |name| (name == "levels").then_some(levels))?;
    Ok(())
}

fn restart(
    input: &mut WinitProfileAdapter, path: &Path, new_panel: WidgetId,
) -> Result<ShortcutRegistry<Edit>, Box<dyn Error>> {
    let mut registry = catalog()?;
    registry.load(input, path, |_| None)?;
    registry.remount(input, |name| (name == "levels").then_some(new_panel))?;
    Ok(registry)
}
```

1. `ShortcutProfile` хранит полный набор назначений. Отсутствие команды снимает
   привязку даже при наличии начального значения. Пустой профиль отключает
   все сочетания. Для обмена клавишами измените обе команды в копии до `apply`.
2. `apply` проверяет весь набор, включая конфликты внутри закрытых панелей
   и пересечения с активным `InputProfile`. Успех отменяет ожидание второй
   клавиши, сохраняя состояние IME и устройств. При отказе прежняя карта,
   профиль и ожидание сохраняются. `apply_and_save` сначала проверяет карту,
   затем синхронизирует временный файл, заменяет целевой и применяет команды.
3. Для закрытой панели верните `None`. При открытии, закрытии или смене ID
   вызовите `remount` до передачи событий новому представлению. При ошибке
   оставьте прежнее представление. Две области не могут получить один ID.
4. Для `yuyib.shortcuts` выделите отдельный путь в каталоге приложения.
   `yuyib.input` версии 1 остаётся профилем устройств. Файловые операции
   синхронные. Для фоновой загрузки прочитайте кандидат через `ShortcutProfile::load`
   и передайте его в `apply` на границе кадра. `from_bytes` и `load` у профиля
   проверяют формат. Проверку по реестру выполняет `ShortcutRegistry`.

### Формат и ошибки

- `yuyib.shortcuts 1`, затем по одной строке `имя клавиша [клавиша]`.
  Запись сортируется по имени. Завершение `end число сумма` использует
  восемь строчных шестнадцатеричных цифр FNV-1a по предшествующим байтам.
  Кодировка UTF-8, окончания LF. Сумма выявляет случайную порчу.
- До 32 КиБ, 256 команд, 30 байт на клавишу. Имена команд и областей содержат
  от 1 до 64 байт ASCII. Сначала буква, далее буквы, цифры и `_`, `-`, `.`, `/`.
  Регистр значим. Перед физическим кодом `key.KeyS` допустимы префиксы
  `C+` (Ctrl), `S+` (Shift), `A+` (Alt), `M+` (Super) в этом порядке.
  Например, `C+S+key.KeyS`. Ctrl+Alt остаётся за AltGr.
- `ShortcutProfileError` различает `InvalidCommand`, `InvalidScope`,
  `UnknownCommand`, `DuplicateCommand`, `ScopeCollision`, `InvalidStroke` и
  `UnsupportedKey`. `Binding` указывает имя и причину конфликта в области.
  `Shortcut` передаёт ошибку лимита, резервирования или профиля устройств.
  `File` сохраняет причину ошибки ввода-вывода, версии, размера или целостности.

## Переназначение

Начните с `InputProfile::default()` или перенесите клавиши из
`InputProfile::from_keyboard(&map)?`. Включите в список разрешённых действий
все команды текущего контекста, в том числе команды без начальной привязки.

```rust
use std::path::Path;
use winit::keyboard::KeyCode;
use yuyib_gameplay::ActionId;
use yuyib_input::{InputControl, ProfileError, WinitProfileAdapter};

fn restore(input: &mut WinitProfileAdapter, path: &Path) -> Result<(), ProfileError> {
    let allowed = ["edit.accept", "edit.undo", "view.pan"].map(ActionId::from).into();
    input.load_profile(path, &allowed)
}

fn move_space_to_enter(input: &mut WinitProfileAdapter, path: &Path) -> Result<(), ProfileError> {
    let mut next = input.profile().clone();
    next.rebind(InputControl::Key(KeyCode::Space), InputControl::Key(KeyCode::Enter))?;
    next.save(path)?;
    input.replace_profile(next);
    Ok(())
}
```

`bind` отклоняет занятый источник даже при совпадении действия. `rebind`
переносит назначение целиком, `unbind` удаляет его. Если загрузка не удалась,
остаются прежние назначения, удержания и ожидающие события. Для фоновой
загрузки вызовите `InputProfile::load` на рабочем потоке и передайте готовый
профиль в `replace_profile` на границе кадра. Для существующего
`WinitKeyboardAdapter` достаточно `keyboard.replace_map(profile.keyboard_map())`.

## Кадр и устройства

1. Передайте оконные события в `handle_window_event`. Для декодированных клавиш
   используйте `handle_key_code` и отфильтруйте автоповтор на стороне хоста.
2. Передайте сырые оси через `handle_stick` и кнопки через `handle_gamepad_button`.
   С флагом `gamepad` используйте `GilrsGamepadAdapter2d::pump_into` один раз
   за кадр вместо `pump`. При смене устройства вызовите `disconnect_gamepad`.
3. Вызовите `emit_frame(&mut states, frame)` один раз. Для каждого изменившегося
   действия придёт одно событие. Порядок задаётся `ActionId`.

При совпадении назначений побеждает наибольшее абсолютное значение.
При равенстве сначала учитываются кнопки, затем оси левого и правого стика,
X перед Y. Удержание второй кнопки сохраняет действие после отпускания первой.
Колесо даёт один импульс за кадр в каждом направлении. Положительные X и Y
означают вправо и вверх. Для `VirtualStick2d` положительные оси направлены
вправо и вниз. `pump_into` меняет знак Y и применяет фильтр профиля один раз.
`stick_axis` возвращает отфильтрованную пару и без назначения действия.

Потеря фокуса и замена профиля сбрасывают физический ввод. Следующий кадр
отменяет ранее активные действия, если их не нажали вновь. До возврата
фокуса события устройств игнорируются. Чужие действия в `ActionStates`
сохраняются. Для одного `ActionId` используйте один адаптер.

## Формат `yuyib.input` версии 1

Один файл содержит полную раскладку. Пустая раскладка снимает все назначения.
Строки записаны в UTF-8 без BOM, разделитель полей один пробел, окончание LF.
В первой строке указаны схема и версия, во второй радиальная мёртвая зона.
Затем идут пары источника и действия в порядке строковых кодов источников.

```text
yuyib.input 1
deadzone 0.25
key.KeyW navigation.up
mouse.left accept
pad.south accept
stick.left.x motion.x
wheel.up zoom.in
end 5 0ff7c22a
```

`end` содержит число привязок и восемь строчных шестнадцатеричных цифр
FNV-1a 32 по байтам до `end`, включая последний LF. Сумма помогает обнаружить
повреждение файла. Список разрешённых действий задаёт само приложение.
`InputControl::id` и `from_id` преобразуют коды без сохранения локализованных
названий клавиш и идентификаторов устройств. [Список кодов](src/profile/controls.rs).

| Параметр | Допустимо | Ошибка |
|---|---|---|
| Размер с заголовком и последним LF | До 32 КиБ | `TooLarge` |
| Число назначений | До 256 на профиль | `TooManyBindings` |
| Имя действия | От 1 до 64 байт ASCII, первый знак буква или цифра, далее также `_`, `-`, `.`, `/` | `InvalidAction` |
| Мёртвая зона | Конечное число от 0 включительно до 1 исключительно, по умолчанию 0.15 | `InvalidDeadzone` |
| Источник | Один владелец, известный код | `DuplicateControl`, `UnknownControl` |
| Действие | Из каталога хоста | `UnknownAction` |
| Структура и версия | Версия 1, корректные строки и сумма | `UnsupportedVersion`, `Malformed`, `InvalidUtf8`, `Integrity` |

`save` создаёт соседний файл, записывает данные, вызывает `sync_all`
и заменяет старый файл через `rename`. Выберите существующий каталог
приложения с поддержкой такой замены. Конечный путь должен вести к обычному
файлу. Символические ссылки и каталоги отклоняются. Ошибка записи или
замены возвращается вызывающему коду. Родительские каталоги не создаются.

В профиле нет движения мыши, ввода текста, вибрации и аналоговых курков.
Курки доступны как кнопки. Экран настройки и выбор активного профиля
принадлежат приложению.
