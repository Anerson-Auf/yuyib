# Yuyib

Yuyib is an experimental Rust runtime for Windows applications and 2D and 3D games. `Application` owns the window and GPU surface. `Game` adds an ECS world and update schedules.

[Quick start](#quick-start) · [Examples](docs/site/src/reference/examples.md) · [API limits](docs/site/src/reference/limits-and-compatibility.md) · [Русский](#yuyib-ru)

## What's included

| Area | Summary |
|---|---|
| Application / Game | Window, WGPU surface, frame callbacks, ECS world |
| Assets | Typed handles, importer registry, cook cache (glTF) |
| 2D | Sprite atlases, animated tilemaps, lighting, visibility and dynamic routes |
| Native UI | Components, virtual lists, text input and interactive minimaps |
| 3D | glTF/GLB import, PBR (IBL, shadows, bloom, FXAA, SSAO), character motor |
| Editor | Project/scene, hierarchy, Inspector, gizmo, process-isolated Play |
| Optional | WebView2, audio, networking, Source 1 VMF slice |

## Quick start

Install stable Rust with MSVC, the C++ build tools and Windows SDK. Update your GPU driver, then run this command from the repository root.

```powershell
cargo run --locked -p yuyib --no-default-features --features app --example clear_window
```

The window closes automatically at frame index 600. See the [source](crates/yuyib/examples/clear_window.rs) or the [Windows setup guide](docs/site/src/getting-started.md).

The standalone [TMX editor and mapcheck CLI](tools/maps/README.md) require Rust 1.101 or later.

Explore an island and light three beacons with a [native minimap and dynamic routes](docs/site/src/guides/beacons-2d.md). Use F5/F9 for a quick save or restore. Pass `-- --slot <file>` to keep progress between sessions. Append `-- --check` to complete the route without a window or GPU.

```powershell
cargo run --locked -p yuyib --no-default-features --features two-d-runtime,ui --example beacons_2d
```

For [controller navigation](docs/site/src/guides/beacons-2d.md#геймпад) and positional effects, add `,gamepad-2d,audio` to the feature list and append `-- --gamepad --sound`. Both are opt-in.

On Windows, try [search and keyboard navigation across 100,000 layers](docs/site/src/guides/native-components.md#поиск-по-слоям-в-windows).

```powershell
cargo run --locked -p yuyib-app --features windows-accessibility --example native_layers
```

Write dialogue and play through branches in the [native graph editor](docs/site/src/guides/dialogue-board.md). The example includes a short story in Russian. Press `F5` to play and `Backspace` to undo a choice and its effects. Add `-- --check` to exercise the story without opening a window.

```powershell
cargo run --locked -p yuyib --no-default-features --features dialogue-json,ui --example dialogue_board
```

## Documentation

| Document | Purpose |
|---|---|
| [Wiki (mdBook)](docs/site/src/index.md) | User guides and reference (primarily Russian) |
| [Native UI](docs/site/src/guides/native-ui-decisions.md) | Widget state, keyboard focus and input handling |
| [TCP networking](docs/site/src/guides/networking.md) | Connection lifecycle, queue limits and ECS polling |
| [Architecture / ADR](docs/architecture/README.md) | Decisions and invariants for maintainers |
| [Roadmap](docs/architecture/ROADMAP.md) | Milestones toward Engine MVP |
| [Editor integration](docs/editor/ENGINE_INTEGRATION.md) | Authoring contract and workflow |
| [Editor status](docs/editor/ENGINE_HANDOFF.md) | Current Editor/engine slice |
| [Known issues](KNOWN_ISSUES.md) | Limits and open defects |
| [Contributing](CONTRIBUTING.md) | How to contribute |

Build the wiki locally (via `xtask` when needed):

```powershell
cargo run -p xtask -- docs
```

Output lands in `docs/site/book/`.

## Repository layout

```text
crates/          Runtime, content, gameplay, authoring, editor
docs/
  architecture/  ADR + roadmap
  editor/        Editor contracts and status
  site/          mdBook wiki
editor-ui/       WebView shell (Monaco, hierarchy, Inspector)
editor_tests/    Fixture projects
for_tests/       Shared assets for examples/smokes
xtask/           Docs/tooling helpers
```

## License

MIT OR Apache-2.0. See [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).

---

# Yuyib (RU)

Yuyib — экспериментальный движок на Rust для приложений и игр под Windows. `Application` управляет окном и выводом на GPU. `Game` добавляет мир ECS и расписание систем.

[Быстрый старт](#быстрый-старт) · [Примеры](docs/site/src/reference/examples.md) · [Ограничения API](docs/site/src/reference/limits-and-compatibility.md)

## Что уже есть

| Область | Кратко |
|---|---|
| Application / Game | Window, WGPU surface, frame callbacks, ECS world |
| Assets | Typed handles, importer registry, cook cache (glTF) |
| 2D | Атласы спрайтов, анимированные карты, свет, видимость и перестроение маршрутов |
| Native UI | Компоненты, виртуальные списки, ввод текста и интерактивная мини-карта |
| 3D | glTF/GLB import, PBR (IBL, shadows, bloom, FXAA, SSAO), character motor |
| Editor | Project/scene, hierarchy, Inspector, gizmo, process-isolated Play |
| Optional | WebView2, audio, networking, Source 1 VMF slice |

## Быстрый старт

Понадобятся стабильный Rust для MSVC, инструменты сборки C++, Windows SDK и драйвер видеокарты с поддержкой WGPU. Из корня репозитория запустите первое окно.

```powershell
cargo run --locked -p yuyib --no-default-features --features app --example clear_window
```

Окно автоматически закроется на кадре с индексом 600. [Код примера](crates/yuyib/examples/clear_window.rs) · [Установка и запуск](docs/site/src/getting-started.md).

Для [редактора карт TMX и утилиты mapcheck](tools/maps/README.md) нужен Rust 1.101 или новее.

Исследуйте остров и зажгите три маяка в [«Дальнем свете»](docs/site/src/guides/beacons-2d.md). Сохраняйтесь и загружайтесь через F5 и F9. Для сохранения между запусками добавьте `-- --slot <файл>`. Пройти маршрут без окна и GPU можно с `-- --check`.

Чтобы увидеть [закат и свет маяков](docs/site/src/guides/beacons-2d.md#время-суток), добавьте `-- --time 18:45 --cycle`. В пути нажмите `V` для обзора маршрута, `F` для возврата к герою или `M` для обзора острова. На паузе `P` время можно менять ползунком.

Чтобы [посетить все маяки за один рейс](docs/site/src/guides/beacons-2d.md#маршрут-через-несколько-точек), нажмите `1`, `Q`, `2`, `Q`, `3`. Клавиша `Q` останавливает героя на время выбора. Для быстрого добавления точек используйте `Shift` с кликом, для удаления последней точки — `Backspace`.

```powershell
cargo run --locked -p yuyib --no-default-features --features two-d-runtime,ui --example beacons_2d
```

Для [управления с геймпада](docs/site/src/guides/beacons-2d.md#геймпад) и позиционного звука дополните список флагов `,gamepad-2d,audio` и передайте игре `-- --gamepad --sound`. Обе возможности можно включать отдельно.

На Windows попробуйте [поиск и навигацию с клавиатуры по 100 000 слоёв](docs/site/src/guides/native-components.md#поиск-по-слоям-в-windows).

```powershell
cargo run --locked -p yuyib-app --features windows-accessibility --example native_layers
```

Откройте [граф диалога](docs/site/src/guides/dialogue-board.md), чтобы изменить реплику и пройти новую ветку. Нажмите `F5` для прохождения. `Backspace` отменяет ответ и его последствия. Для проверки истории без окна добавьте `-- --check`.

```powershell
cargo run --locked -p yuyib --no-default-features --features dialogue-json,ui --example dialogue_board
```

## Документация

| Документ | Назначение |
|---|---|
| [Wiki (mdBook)](docs/site/src/index.md) | Руководства и справочник API |
| [Native UI](docs/site/src/guides/native-ui-decisions.md) | Состояние виджетов, фокус и обработка ввода |
| [Сеть TCP](docs/site/src/guides/networking.md) | Подключение, лимиты очередей и события ECS |
| [Architecture / ADR](docs/architecture/README.md) | Решения и invariants для maintainers |
| [Roadmap](docs/architecture/ROADMAP.md) | Milestones до Engine MVP |
| [Editor integration](docs/editor/ENGINE_INTEGRATION.md) | Authoring contract и workflow |
| [Editor status](docs/editor/ENGINE_HANDOFF.md) | Фактическое состояние Editor/engine slice |
| [Known issues](KNOWN_ISSUES.md) | Ограничения и открытые дефекты |
| [Contributing](CONTRIBUTING.md) | Как вносить изменения |

Сборка wiki локально:

```powershell
cargo run -p xtask -- docs
```

Собранный book — в `docs/site/book/`.

## Структура репозитория

```text
crates/          Runtime, content, gameplay, authoring, editor
docs/
  architecture/  ADR + roadmap
  editor/        Editor contracts и status
  site/          mdBook wiki
editor-ui/       WebView shell (Monaco, hierarchy, Inspector)
editor_tests/    Fixture projects
for_tests/       Shared assets для examples/smokes
xtask/           Docs/tooling helpers
```

## Лицензия

MIT OR Apache-2.0. См. [LICENSE-MIT](LICENSE-MIT) и [LICENSE-APACHE](LICENSE-APACHE).
