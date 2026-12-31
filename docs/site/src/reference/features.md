# Cargo features и выбор API

> **Статус** · Experimental, `yuyib` 0.1.0

В [карте подсистем](subsystems.md) найдите нужный модуль. В таблице ниже
перечислены флаги, которые открывают его напрямую. Cargo добавляет их
зависимости и объединяет наборы всех потребителей одной версии пакета.
[Встроенный Rustdoc](../api/yuyib/index.html) показывает API со всеми флагами.

## Выбор сборки

Обычное приложение получает `desktop-full`. Для сервера, отдельной панели
или поставки готовых карт сначала отключите defaults. Например, для игры
с [готовыми этажами в ZIP](../guides/levels-2d.md#запуск-2d-сцены-из-zip)
и нативным HUD в соседнем проекте используйте

```toml
[dependencies.yuyib]
path = "../yuyib/crates/yuyib"
default-features = false
features = ["cooked-world", "ui"]
```

| Feature | Модули напрямую | Зависимости внутри фасада | Назначение |
|---|---|---|---|
| `default` | — | `desktop-full` | Обычная установка |
| `desktop-full` | — | `game`, `two-d`, `three-d`, `audio`, `net`, `source1`, `ui`, `gameplay` | Desktop с импортом карт, без WebView, Rapier и ZIP |
| `headless` | — | `core`, `ecs`, `tasks`, `assets`, `physics`, `gameplay`, `net` | Симуляция и сеть без окна и GPU |

## Базовые возможности

Названия модулей в таблицах указаны относительно `yuyib::`.
Третий столбец содержит только прямые зависимости между флагами фасада.

| Feature | Модули напрямую | Зависимости внутри фасада | Назначение |
|---|---|---|---|
| `core` | `core` | — | Время и события |
| `ecs` | `ecs` | — | Мир и системы Bevy ECS |
| `tasks` | `tasks` | — | Пул CPU-задач |
| `assets` | `assets` | `tasks` | Хранилище, импорт и фоновая загрузка |
| `platform` | `platform` | — | Окно и события ОС |
| `render` | `render` | `platform` | WGPU, граф проходов, захват кадра |
| `app` | `app` | `core`, `platform`, `render` | Цикл приложения |
| `game` | `game` | `app`, `ecs` | Игровой цикл и расписания |
| `audio` | `audio` | — | Воспроизведение и микшер |
| `net` | `net` | — | TCP, JSON, клиент и сервер. Включает `yuyib-net/ecs`. Для импорта `yuyib::ecs` добавьте `ecs` |
| `gameplay` | `gameplay` | `ecs`, `physics` | Действия, взаимодействия и квесты |
| `dialogue-json` | — | `gameplay`, `assets` | [Импорт диалогов](../guides/dialogue-assets.md) |

## Сцены и карты

| Feature | Модули напрямую | Зависимости внутри фасада | Назначение |
|---|---|---|---|
| `two-d-runtime` | `two_d`, `animation`, `tiled`, `game_2d`, `image`, `render_2d`, `render_texture`, `profile_2d` | `assets`, `ecs`, `physics`, `render` | Спрайты, уровни, YPACK и `profile_2d::world_maps` без чтения исходников |
| `two-d` | — | `two-d-runtime` | Добавляет `yuyib-tiled/source-import` и `yuyib-profile-2d/world-maps` |
| `profile-2d` | — | `two-d` | Псевдоним с импортёрами. Сам `Game2dProfile` доступен с `two-d-runtime` |
| `cooked-world` | — | `two-d-runtime` | ZIP из YPACK, `world_bundle`, `WorldScene2d` |
| `world-bundle` | — | `two-d`, `cooked-world` | Импорт исходников и загрузка ZIP вместе |
| `three-d` | `character_3d`, `game_3d`, `gltf`, `image`, `input`, `model`, `model_assets`, `profile_3d`, `render_3d`, `scene`, `shader` | `assets`, `ecs`, `physics`, `render` | 3D, glTF и камеры `yuyib-input/render-3d` |
| `profile-3d` | — | `three-d` | Псевдоним для примеров с `Game3dProfile` |
| `source1` | `bsp`, `source1`, `source1_assets`, `source1_bsp`, `source1_scene`, `source1_render_3d`, `vmf`, `vmf_model`, `vmt`, `vtf` | `three-d` | Source 1, включая BSP и анимированные модели |

Для [нескольких камер](../guides/scene-views.md) модуль `yuyib::views`
требует `app` и хотя бы один из `two-d-runtime`, `three-d`.
Модуль `yuyib::prelude` доступен всегда, его содержимое зависит от сборки.

Для поставки без импортёров Tiled и LDtk проверьте весь граф. Любой
потребитель с `two-d` или с defaults у `yuyib-tiled` снова включит их.

```powershell
cargo tree --locked -p yuyib --no-default-features --features cooked-world,ui -e features -i yuyib-tiled
```

## Физика и управление

| Feature | Модули напрямую | Зависимости внутри фасада | Назначение |
|---|---|---|---|
| `physics` | `physics` | `ecs` | Запросы, кинематика AABB, статический BVH и интерфейсы backend |
| `physics-rapier` | — | `physics` | `RapierDynamicsWorld3d`. Включает Rapier в профиле 3D, если он подключён |
| `physics-rapier2d` | — | `physics` | `RapierDynamicsWorld2d` без обязательного 2D-рендерера |
| `character-2d` | `character_2d` | `physics-rapier2d` | Контроллер платформера. Для `PlatformerPlayable2d` добавьте `two-d-runtime` |
| `gamepad-2d` | `input` | — | gilrs без 3D, окна и HUD |
| `gamepad` | — | `three-d`, `gamepad-2d` | Геймпад с 3D |

У прямой зависимости `yuyib-game-2d` адаптер `TileRapier2d` включается
отдельным флагом `rapier2d`. У `yuyib-input` опция `render-3d` включена
по умолчанию. При её отключении методы, возвращающие `Camera3d`, недоступны.

## Окно и интерфейс

| Feature | Модули напрямую | Зависимости внутри фасада | Назначение |
|---|---|---|---|
| `ui` | `input`, `ui`, `ui_render`, `ui_text`, `ui_text_render` | `app` | [Панель в Application](../guides/native-components.md#панель-в-application), WGPU и текст без 3D |
| `windows-accessibility` | — | `ui` | [Windows UI Automation](../guides/native-text-layout.md#windows-ui-automation) |
| `windows-clipboard` | — | `ui` | `NativeTextInput::use_windows_clipboard` для выбранного поля |
| `webview` | `webview` | `app` | [WebView2](../guides/webview-windows.md) на Windows |

Для [миникарты и HUD](../guides/beacons-2d.md) достаточно `two-d-runtime,ui`.
Для одной панели без 3D и карт выберите `ui`. Обе конфигурации предполагают
`default-features = false`. [Совместимость и лимиты](limits-and-compatibility.md)
зависят также от платформы и устройства.
