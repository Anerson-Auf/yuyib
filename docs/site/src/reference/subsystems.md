# Карта подсистем и public API

> **Статус:** Current public capability map  
> **Для кого:** пользователи, которым нужен путь от задачи к crate и API

Yuyib предоставляет один facade crate `yuyib`. Его named modules re-export
специализированные crates; `yuyib::prelude` содержит только частые entry
points и намеренно не является полным API.

## Как читать карту

| Слой | Ответственность | Примеры |
|---|---|---|
| Host | event loop, window, frame lifecycle | `app`, `game`, `platform` |
| World | ECS state и gameplay simulation | `ecs`, `game_2d`, `game_3d`, `gameplay` |
| Content | CPU assets, import, validation | `assets`, `image`, `gltf`, `model`, Source 1 crates |
| Presentation | GPU/audio/UI output | `render`, `render_2d`, `render_3d`, `audio`, `ui_*` |
| Services | background work и transport | `tasks`, `net` |

## Application foundation

| Module | Когда использовать | Guide | Полный API |
|---|---|---|---|
| `yuyib::prelude` | Часто используемые типы активной сборки | [Выбор features](features.md) | [`prelude`](../api/yuyib/prelude/index.html) |
| `yuyib::views` | Адаптеры сцен для нескольких камер | [Scene views](../guides/scene-views.md) | [`views`](../api/yuyib/views/index.html) |
| `yuyib::core` | frame clock, runtime events | [Runtime and events](../concepts/runtime-ecs-events.md) | [`yuyib_core`](../api/yuyib_core/index.html) |
| `yuyib::ecs` | entities, components, systems, resources | [Runtime and ECS](../concepts/runtime-ecs-events.md) | [`yuyib_ecs`](../api/yuyib_ecs/index.html) |
| `yuyib::platform` | window config and low-level window boundary | [Application](../guides/application.md) | [`yuyib_platform`](../api/yuyib_platform/index.html) |
| `yuyib::render` | WGPU surface, render frame and graph | [Low-level renderer](../guides/custom-render-passes.md) | [`yuyib_render`](../api/yuyib_render/index.html) |
| `yuyib::app` | standard native application loop | [Application](../guides/application.md) | [`yuyib_app`](../api/yuyib_app/index.html) |
| `yuyib::game` | ECS game lifecycle and schedules | [Game lifecycle](../guides/game-lifecycle.md) | [`yuyib_game`](../api/yuyib_game/index.html) |

## Assets and import

| Module | Когда использовать | Guide | Полный API |
|---|---|---|---|
| `yuyib::assets` | typed storage, importer registry and background publication | [Assets](../concepts/assets.md) | [`yuyib_assets`](../api/yuyib_assets/index.html) |
| `yuyib::image` | bounded PNG/JPEG/WebP decode | [Assets](../guides/assets.md) | [`yuyib_image`](../api/yuyib_image/index.html) |
| `yuyib::model` | validated CPU mesh/material model | [Model assets](../guides/model-assets.md) | [`yuyib_model`](../api/yuyib_model/index.html) |
| `yuyib::gltf` | glTF/GLB parsing, scene and animation data | [glTF import](../guides/gltf-import.md) | [`yuyib_gltf`](../api/yuyib_gltf/index.html) |
| `yuyib::model_assets` | model texture resolution/preparation | [Model assets](../guides/model-assets.md) | [`yuyib_model_assets`](../api/yuyib_model_assets/index.html) |
| `yuyib::scene` | imported scene to ECS entities | [Scene ECS](../guides/scene-ecs-and-interactions.md) | [`yuyib_scene`](../api/yuyib_scene/index.html) |

## 2D

| Module | Когда использовать | Guide | Полный API |
|---|---|---|---|
| `yuyib::two_d` | texture metadata, regions, sheets, animation | [2D concepts](../concepts/two-d.md) | [`yuyib_2d`](../api/yuyib_2d/index.html) |
| `yuyib::profile_2d` | Игровой цикл, уровни, YPACK и ZIP | [Профиль карты](../guides/levels-2d.md) | [`yuyib_profile_2d`](../api/yuyib_profile_2d/index.html) |
| `yuyib::character_2d` | Платформер на Rapier, прыжки и контакты | [Варианты физики](limits-and-compatibility.md#physics-limits) | [`yuyib_character_2d`](../api/yuyib_character_2d/index.html) |
| `yuyib::animation` | Именованные клипы и переходы по завершении | [Анимация ECS](../guides/ecs-sprite-animation.md) | [`yuyib_animation`](../api/yuyib_animation/index.html) |
| `yuyib::game_2d` | Спрайты, `TileQueryCache2d`, уровни, видимость и освещение | [Game2dScene](../guides/game-2d-scene.md) | [`yuyib_game_2d`](../api/yuyib_game_2d/index.html) |
| `yuyib::tiled` | Пакеты карт и атласы, опциональный импорт Tiled и LDtk | [Импорт Tiled](../guides/tiled-layers.md) | [`yuyib_tiled`](../api/yuyib_tiled/index.html) |
| `yuyib::render_2d` | low-level sprite GPU upload/draw | [Sprites](../guides/sprites-and-animation.md) | [`yuyib_render_2d`](../api/yuyib_render_2d/index.html) |
| `yuyib::render_texture` | shared sampled GPU textures | [Textured materials](../guides/textured-materials.md) | [`yuyib_render_texture`](../api/yuyib_render_texture/index.html) |

## Инструменты и просмотр

| Точка входа | Задача | Проверка | Граница |
|---|---|---|---|
| `Application::view_layers`, `Game::view_layers` | Один мир с несколькими камерами | [scene_views](../guides/scene-views.md) | До 16 видов на окно |
| `LevelNav2d` | Кратчайший путь по связанным сеткам | [Поиск по этажам](../guides/levels-2d.md#маршруты-по-нескольким-этажам) | 32 этажа, 1 024 направленные связи |
| `LevelNav2d::flow_to` | Один выход для многих объектов | [level_flow](../guides/levels-2d.md#один-выход-для-многих-объектов), [mapcheck reach](../guides/map-studio.md#проверить-доступность-цели) | До 1 048 576 достижимых клеток |
| `LevelFlow2d::update_obstacles` | Одновременное изменение нескольких проходов | [Закрыть дверь](../guides/levels-2d.md#закрыть-дверь-и-снова-её-открыть) | Временные препятствия действуют только в данном поле. При превышении бюджета сохраняются прежние пути |
| `scene_views` и YWORLD | Переходы между планами в 2D и 3D | [Обход стены](../guides/scene-views.md#маршрут-между-этажами) | До 8 карт, 256 переходов, все этажи в памяти |
| `world_maps::LoadedWorld`, `world_bundle::load` | Загрузить проверенные карты, атласы и путь из памяти | [Комплект этажей](../guides/scene-views.md#открыть-zip-без-распаковки) | `cooked-world` или `world-bundle`, ZIP до 96 МиБ, только метод Store |
| `WorldScene2d` | Открыть ZIP в одном профиле и сменить этаж после проверки места прибытия | [cooked_world](../guides/levels-2d.md#запуск-2d-сцены-из-zip) | До 8 этажей, один набор тайлов на карту, один слот кэша на уникальный атлас. [При отказе](../guides/levels-2d.md#если-место-прибытия-занято) этаж сохраняется |
| `MapCamera2d` | Приближение под указателем, сдвиг и выбор точки на плане | [Камера плана](../guides/scene-views.md#координаты-ввод-и-видимость) | Непустые границы, масштаб от 1 до заданного предела |
| `Camera3d::viewport_ray`, `ViewportRay3d::hit_box` | Выбор модели в 3D и переход к клетке на плане | [Выбор объекта](../guides/scene-views.md#найти-объект-под-указателем) | Перспектива, пересечение луча с параллелепипедом |
| `mapkit::Map::route`, `mapcheck route` | Проверка проходимости в редакторе и CLI | [Измерить путь](../guides/map-studio.md#измерить-путь) | Четыре направления, до 128 × 128 клеток, без радиуса |
| `world_file::Manifest`, `mapkit::world::WorldDocument` | Создание переходов и сборка ZIP с картами YPACK | [Редактор этажей](../guides/map-studio.md#связать-этажи) | До 8 карт в одной папке, 256 переходов, 64 КиБ на описание проекта |
| `yuyib-map-studio`, `mapcheck` | Рисование стен и экспорт GLB с текстурами | [load_blockout](../guides/map-studio.md) | Карта от 3 × 3 до 128 × 128, статические поверхности |
| `cook::atlas`, `scene_views --pack` | Подготовка и загрузка плана с плитками | [Пакет YPACK](../guides/scene-views.md#передать-карту-одним-файлом) | Один встроенный набор тайлов, загрузка без исходных файлов |
| `yuyib-ui-layout`, `register_sprite_atlas_importer` | Панели Native UI и клипы спрайтов | [load_design](../guides/map-studio.md) | Форматы YUI и YSPRITE версии 1, обработка событий в приложении |
| `DialogueJsonImporter`, `DialogueFile` | Развилки и кнопки по условиям | [dialogue_asset](../guides/dialogue-assets.md) | Опция `dialogue-json`, до 256 КиБ и 512 узлов, состояние хранит приложение |

У инструментов отдельный workspace в `tools/maps`. Для сборки приложения
с несколькими камерами подключать редактор не требуется.

## 3D

| Module | Когда использовать | Guide | Полный API |
|---|---|---|---|
| `yuyib::profile_3d` | Загрузка сцены, персонаж, игровая петля и динамика | [Загрузка glTF](../guides/streamed-gltf-scene.md) | [`yuyib_profile_3d`](../api/yuyib_profile_3d/index.html) |
| `yuyib::game_3d` | models, transforms, hierarchy, bounds, LOD | [3D transforms](../guides/3d-transforms.md) | [`yuyib_game_3d`](../api/yuyib_game_3d/index.html) |
| `yuyib::render_3d` | PBR, IBL, instancing, каскады теней, glTF | [Game3dScene](../guides/game-3d-scene.md) | [`yuyib_render_3d`](../api/yuyib_render_3d/index.html) |
| `yuyib::character_3d` | fixed-step character movement/collision | [Character](../guides/input-character-quests.md) | [`yuyib_character_3d`](../api/yuyib_character_3d/index.html) |
| `yuyib::input` | Клавиатура, указатель, камеры и опциональный геймпад | [Free camera](../guides/free-camera.md) | [`yuyib_input`](../api/yuyib_input/index.html) |
| `yuyib::shader` | renderer-neutral WGSL contract | [Shaders](../guides/3d-and-shaders.md) | [`yuyib_shader`](../api/yuyib_shader/index.html) |

## Gameplay, physics and services

| Module | Когда использовать | Guide | Полный API |
|---|---|---|---|
| `yuyib::physics` | Запросы к BVH, кинематика AABB, опциональная динамика Rapier 2D и 3D | [Physics](../guides/physics.md) | [`yuyib_physics`](../api/yuyib_physics/index.html) |
| `yuyib::gameplay` | actions, interactions, triggers, quests | [Gameplay](../concepts/gameplay.md) | [`yuyib_gameplay`](../api/yuyib_gameplay/index.html) |
| `yuyib::tasks` | bounded background CPU pool | [Tasks](../guides/tasks.md) | [`yuyib_tasks`](../api/yuyib_tasks/index.html) |
| `yuyib::audio` | decode and default-device playback | [Audio](../guides/audio.md) | [`yuyib_audio`](../api/yuyib_audio/index.html) |
| `yuyib::net` | TCP/JSON, клиент и сервер, маршрутизация и ECS | [Networking](../guides/networking.md) | [`yuyib_net`](../api/yuyib_net/index.html) |

## Native UI and WebView

| Module | Когда использовать | Guide | Полный API |
|---|---|---|---|
| `yuyib::ui` | retained widget tree, layout and input | [Native UI](../guides/native-ui.md) | [`yuyib_ui`](../api/yuyib_ui/index.html) |
| `yuyib::app::ApplicationUi` | Команды, ввод, фокус и списки по ключу | [Нативные компоненты](../guides/native-components.md#панель-в-application) | [`yuyib_app`](../api/yuyib_app/index.html) |
| `NativeTextInput`, `NativeTextGroup`, `WindowsTextAccess` | Поля ввода, IME и UI Automation в окне Windows | [Ввод текста](../guides/native-text-layout.md) | [`yuyib_app`](../api/yuyib_app/index.html) |
| `yuyib::ui_render` | Прямоугольники, изображения и отсечение | [Native UI](../guides/native-ui.md) | [`yuyib_ui_render`](../api/yuyib_ui_render/index.html) |
| `yuyib::ui_text` | bounded shaping and measurement | [Native UI](../guides/native-ui.md) | [`yuyib_ui_text`](../api/yuyib_ui_text/index.html) |
| `yuyib::ui_text_render` | glyph rasterization/atlas/rendering | [Native UI](../guides/native-ui.md) | [`yuyib_ui_text_render`](../api/yuyib_ui_text_render/index.html) |
| `yuyib::webview` | optional local WebView2 surface | [WebView](../guides/webview-windows.md) | [`yuyib_webview`](../api/yuyib_webview/index.html) |

## Source 1 content

| Module | Responsibility | Полный API |
|---|---|---|
| `yuyib::bsp` | Чтение VBSP, проверка секций и встроенного PAKFILE | [`yuyib_bsp`](../api/yuyib_bsp/index.html) |
| `yuyib::source1_bsp` | Импорт статического мира, материалов, коллизий и props | [`yuyib_source1_bsp`](../api/yuyib_source1_bsp/index.html) |
| `yuyib::source1_render_3d` | Подготовка и отрисовка анимированной StudioModel | [`yuyib_source1_render_3d`](../api/yuyib_source1_render_3d/index.html) |
| `yuyib::vmf` | bounded VMF parser | [`yuyib_vmf`](../api/yuyib_vmf/index.html) |
| `yuyib::vmf_model` | convex brush to model compiler | [`yuyib_vmf_model`](../api/yuyib_vmf_model/index.html) |
| `yuyib::source1` | high-level VMF selection/compile adapter | [`yuyib_source1`](../api/yuyib_source1/index.html) |
| `yuyib::source1_scene` | VMF entity metadata to ECS | [`yuyib_source1_scene`](../api/yuyib_source1_scene/index.html) |
| `yuyib::vmt` | bounded VMT metadata parser | [`yuyib_vmt`](../api/yuyib_vmt/index.html) |
| `yuyib::vtf` | Декодирование двухмерных VTF 7.0–7.5 в RGBA8 | [`yuyib_vtf`](../api/yuyib_vtf/index.html) |
| `yuyib::source1_assets` | safe material/texture resolver | [`yuyib_source1_assets`](../api/yuyib_source1_assets/index.html) |

Общий workflow описан в [Source 1 / Hammer](../guides/source1-vmf.md).

## Полнота reference

Сверьте [точки входа API](api-reference.md) и [флаги сборки](features.md).
Здесь каждая строка модуля ведёт в его Rustdoc. Список для публикации
получается из прямых SDK-зависимостей `yuyib` и проверяется против
реэкспортов фасада при [сборке документации](../wiki/documentation-contract.md).
