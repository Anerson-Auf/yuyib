# Yuyib

Native-first Rust runtime for Windows: desktop applications, 2D/3D games, and optional WebView.

Yuyib exposes high-level facades (`Application`, `Game`, `Game2dScene`, `Game3dScene`) on top of explicit low-level boundaries: ECS (`bevy_ecs`), a WGPU render graph, typed assets/importers, and bounded background work. The Editor is a separate consumer of public contracts, not a second runtime.

> **Status:** Experimental / foundation. The public API and capabilities are still changing. Check [Limits & Compatibility](docs/site/src/reference/limits-and-compatibility.md) and [KNOWN_ISSUES.md](KNOWN_ISSUES.md) before relying on a surface.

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

Requirements: Windows, Rust toolchain (edition 2024), a GPU supported by WGPU.

```powershell
cargo run -p yuyib --example clear_window
```

More runnable examples: [examples catalog](docs/site/src/reference/examples.md). Minimal code:

```rust
use yuyib::{
    app::{Application, RenderLoop},
    platform::WindowConfig,
};

fn main() -> Result<(), yuyib::app::ApplicationError> {
    Application::new()
        .window(WindowConfig {
            title: "My application".to_owned(),
            ..Default::default()
        })
        .render_loop(RenderLoop::Continuous)
        .run()
}
```

Details: [Getting started](docs/site/src/getting-started.md) (Russian wiki).

For 2D map authoring, build the standalone [TMX editor and mapcheck CLI](tools/maps/README.md) from `tools/maps`.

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

Native-first Rust runtime для Windows: desktop applications, 2D/3D games и optional WebView.

Yuyib даёт high-level facades (`Application`, `Game`, `Game2dScene`, `Game3dScene`) поверх явных low-level границ: ECS (`bevy_ecs`), WGPU render graph, typed assets/importers и bounded background work. Editor — отдельный consumer публичных contracts, не второй runtime.

> **Статус:** Experimental / foundation. Public API и capabilities ещё меняются. Перед использованием сверяйте [Limits & Compatibility](docs/site/src/reference/limits-and-compatibility.md) и [KNOWN_ISSUES.md](KNOWN_ISSUES.md).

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

Требования: Windows, Rust toolchain (edition 2024), GPU с поддержкой WGPU.

```powershell
cargo run -p yuyib --example clear_window
```

Другие runnable examples — в [каталоге примеров](docs/site/src/reference/examples.md). Минимальный код:

```rust
use yuyib::{
    app::{Application, RenderLoop},
    platform::WindowConfig,
};

fn main() -> Result<(), yuyib::app::ApplicationError> {
    Application::new()
        .window(WindowConfig {
            title: "Моё приложение".to_owned(),
            ..Default::default()
        })
        .render_loop(RenderLoop::Continuous)
        .run()
}
```

Больше деталей: [Начало работы](docs/site/src/getting-started.md).

Для подготовки 2D-карт доступны [редактор и mapcheck](tools/maps/README.md). Они работают с ограниченным профилем TMX и собираются отдельно в `tools/maps`.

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
| [Wiki (mdBook)](docs/site/src/index.md) | Пользовательские guides и reference |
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
