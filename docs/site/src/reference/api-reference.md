# API Reference и покрытие

> **Статус** · Experimental

Для выбора модуля и перехода к его Rustdoc откройте
[карту подсистем](subsystems.md). [Таблица Cargo features](features.md)
показывает, какие флаги включают этот модуль. Ниже собраны точки входа
по задачам. Численные бюджеты, границы backend и поведение при превышении
собраны в [ограничениях и совместимости](limits-and-compatibility.md).

## Полный API reference

Из корня репозитория выполните

```powershell
cargo run --locked -p xtask -- docs
```

Откройте `docs/site/book/index.html` и перейдите в
[`yuyib`](../api/yuyib/index.html). Публикуются фасад и его прямые SDK-зависимости
со всеми features. Установку инструментов и быстрый режим описывает
[контракт документации](../wiki/documentation-contract.md).

## Покрытие public API

### Приложение и ресурсы

| Модуль | Точки входа | Руководство | Особенности |
|---|---|---|---|
| `yuyib::prelude` | Общие импорты | [Features](features.md) | Набор зависит от сборки. Специализированные типы импортируйте из именованного модуля |
| `yuyib::core` | `Runtime`, `FrameClock`, `FrameEvents<E>`, `FrameInfo`, `RuntimeEvent` | [Runtime, ECS и события](../concepts/runtime-ecs-events.md) | События доставляются на границе кадра |
| `yuyib::tasks` | `TaskPool`, `TaskPoolConfig`, `Task<T>` | [Tasks](../guides/tasks.md) | Фиксированное число потоков, ограниченная очередь. `Drop` дожидается принятых задач |
| `yuyib::ecs` | `prelude`, `bevy_ecs` | [Runtime, ECS и события](../concepts/runtime-ecs-events.md) | Реэкспорт API закреплённой версии Bevy ECS |
| `yuyib::platform` | `WindowConfig`, `Window` | [Native Application](../guides/application.md) | События и жизненный цикл окна в потоке приложения |
| `yuyib::app` | `Application`, `ApplicationUi`, `ApplicationWebView::with_event_queue`, `ApplicationWebViewHandle` | [Native Application](../guides/application.md) | Для WebView требуется `webview`. Ограниченная очередь FIFO будит окно. Handle используется в потоке UI |
| `yuyib::game` | `Game`, `GameFrame`, `GamePlugin` | [Игра: окно, ECS и кадр](../guides/game-lifecycle.md) | Один `World` и одно окно. Расписания и подсистемы выбирает приложение |
| `yuyib::views` | `SceneView2d`, `SceneView3d` | [Камеры и слои](../guides/scene-views.md) | `app` и соответствующее измерение |
| `yuyib::assets` | `Assets<T>`, `AssetId<T>`, `AssetLoader`, `AssetLoadQueue` | [Assets и импорт](../concepts/assets.md), [загрузка без остановки](../guides/asset-loading.md) | Основной поток публикует данные CPU. Загрузку в GPU и обновление ECS планирует приложение |
| `yuyib::image` | `DecodePolicy`, `ImageFormatPolicy`, `ImageFormat`, `DecodedImage` | [Assets](../guides/assets.md) | PNG, JPEG и WebP. Отдельные бюджеты для входа и RGBA8 |
| `yuyib::audio` | `AudioClip`, `DecodedAudio`, `AudioEngine`, `AudioPlaybackHandle`, `AudioMixer` | [Audio playback](../guides/audio.md) | Поток устройства или микшер в памяти. Ограничивайте размер входа и длительность записи |
| `yuyib::net` | `FrameCodec`, `JsonConnection`, `NetClient`, `NetServer`, `MessageRouter`, `NetworkClient`, `NetworkServer` | [Networking](../guides/networking.md), [лимиты](limits-and-compatibility.md#networking-limits) | Приложение владеет Tokio runtime. ECS получает события, репликацию определяет игра |

### Карты и сцены 2D

| Модуль | Точки входа | Руководство | Особенности |
|---|---|---|---|
| `yuyib::two_d` | `Texture`, `TextureSize`, `TextureRegion`, `SpriteSheet`, `SpriteAnimation`, `SpriteAnimationState`, `PlaybackMode` | [2D-ресурсы](../concepts/two-d.md), [sprites](../guides/sprites-and-animation.md) | Метаданные и проверка границ атласа |
| `yuyib::animation` | `AnimationSet`, `AnimationStateMachine` | [Анимация ECS](../guides/ecs-sprite-animation.md) | Имена и переходы клипов. Воспроизведение синхронизирует профиль |
| `yuyib::game_2d` animation | `AnimatedSprite2d`, `SpriteAnimator2d` | [2D ECS animation](../guides/ecs-sprite-animation.md) | Шаг задаёт приложение. События сообщают о смене кадра и завершении клипа |
| `yuyib::game_2d` sprites | `Sprite2d`, `extract_sprites`, `extract_visible_sprites_2d` | [2D ordinary sprite culling](../guides/sprite-viewport-culling.md) | CPU culling использует ограничивающий AABB повёрнутого спрайта |
| `yuyib::game_2d` scene | `Game2dScene`, `render_lit`, `bind_texture_array` | [High-level 2D scene](../guides/game-2d-scene.md) | Отдельные бюджеты на загрузку и отрисовку, слои и тени от стен |
| `yuyib::game_2d` tilemaps | `TileMap2d`, `TileQueryCache2d`, `TileNavGrid2d`, `TileFog2d`, `KinematicSpriteController2d` | [Карты](../guides/tilemaps.md), [столкновения](../guides/tilemap-kinematic-physics.md) | Индекс клеток на сущности карты или этажа. Лимит кандидатов общий для всех карт |
| `yuyib::tiled` | `ImportedTiledMap`, `cook::decode_map`, `TiledMapStream` | [Слои и карты](../guides/tiled-layers.md) | Пакеты доступны с `two-d-runtime`, импорт исходников с `two-d` |
| `yuyib::render_2d` | `Camera2d`, `SpriteDraw`, `SpriteRenderer`, `SpriteTarget2d` | [Рендеринг 2D](../guides/render-2d-visibility.md) | Пакет с текстурой или совместимыми слоями массива |
| `yuyib::character_2d` | `PlatformerController2d`, `PlatformerInput2d` | [Движение персонажа](../guides/tilemap-kinematic-physics.md) | `character-2d` включает Rapier 2D |
| `yuyib::profile_2d` | `Game2dProfile`, `PlayableLoop2d`, `PlatformerPlayable2d`, `LevelNav2d`, `WorldScene2d` | [Уровни](../guides/levels-2d.md), [карта и видимость](../guides/beacons-2d.md) | Для платформера добавьте `character-2d`, для ZIP используйте `cooked-world` |

### Модели и сцены 3D

| Модуль | Точки входа | Руководство | Особенности |
|---|---|---|---|
| `yuyib::model` | `Model`, `Mesh`, `MeshPrimitive`, `Material` | [3D model assets](../guides/model-assets.md) | Геометрия и привязки материалов на CPU |
| `yuyib::model_assets` | `ModelTextureLoader` | [Lambert lighting](../guides/lit-materials.md) | Загрузка локальных текстур и явное освобождение ресурсов |
| `yuyib::gltf` | `ImportedAsset`, `ImportOptions`, `AnimationCrossFadeMixer`, `split_static_primitives` | [glTF](../guides/gltf-import.md), [переходы](../guides/animation-crossfade.md) | Строгий импорт статический. Для скелетов и морфов выберите `SkeletalPreview` и проверяйте `ImportReport` |
| `yuyib::scene` | `spawn_scene`, `SceneNode`, `SceneCamera`, `SceneDirectionalLight` | [Scene ECS](../guides/scene-ecs-and-interactions.md) | Одна выбранная сцена. Камера и освещение требуют синхронизации |
| `yuyib::game_3d` | `Transform3d`, `Model3d`, `LodGroup3d`, `extract_models` | [3D GPU mesh path](../guides/3d-renderer.md) | Снимок сцены не владеет ресурсами GPU |
| `yuyib::game_3d` lighting | `DirectionalLight3d`, `extract_directional_lights_for_view` | [Освещение](../guides/lit-materials.md) | Снимок источников. Карты теней создаёт PBR renderer |
| `yuyib::game_3d` hierarchy | `Parent3d`, `LocalTransform3d`, `LocalMatrixTransform3d`, `propagate_world_transforms` | [3D transforms](../guides/3d-transforms.md), [Scene ECS](../guides/scene-ecs-and-interactions.md) | `WorldTransform3d` вычисляется по иерархии. Коллайдеры используют отдельный снимок |
| `yuyib::game_3d` static scene collision | `build_static_scene_collider_3d`, `StaticSceneCollider3d` | [Навигация](../guides/static-navigation.md) | Статический BVH. После изменения геометрии обновите снимок |
| `yuyib::character_3d` | `CharacterMotor3d`, `CharacterController3d` | [Движение](../guides/input-character-quests.md), [пример сцены](../guides/streamed-gltf-scene.md) | Fixed step, статические треугольники или пользовательский обработчик столкновений |
| `yuyib::profile_3d` | `Game3dProfile`, `Game3dPlayableLoad`, `PlayableLoop3d`, `CharacterGame3d`, `AnimatedCharacter3d` | [Загрузка glTF](../guides/streamed-gltf-scene.md), [физика](../guides/physics.md) | Динамика Rapier подключается отдельно |

### Рендеринг

| Модуль | Точки входа | Руководство | Особенности |
|---|---|---|---|
| `yuyib::render` | `Renderer`, `RenderFrame`, `RenderGraph`, `OffscreenRenderer`, `GpuTimingMode`, `CookedColorLut` | [Проходы](../guides/custom-render-passes.md), [HDR](../guides/hdr-post-processing.md) | Обрабатывайте `RenderStatus`. GPU timestamps зависят от адаптера |
| `yuyib::render_texture` | `TextureCache`, `TextureUploader`, `PreparedTextureArrayUpload`, `TextureSamplingPreset` | [Сэмплинг](../guides/texture-sampling.md) | RGBA8, mipmaps, массивы и повторное использование sampler на устройстве |
| `yuyib::render_3d` scene | `Game3dScene`, `SceneSnapshot3d`, `SnapshotUploadBudget3d`, `ModelPrefetchZone3d` | [3D-сцена](../guides/game-3d-scene.md), [загрузка](../guides/streamed-gltf-scene.md) | CPU frustum culling, публикация видимых моделей и предзагрузка зон по бюджету |
| `yuyib::render_3d` | `Camera3d`, `PbrLighting3d`, `cook_ggx_specular_ibl`, `DirectionalShadowPolicy`, `SkinnedSceneDraw3d` | [3D GPU](../guides/3d-renderer.md), [лимиты 3D](limits-and-compatibility.md#current-3d-limits) | PBR с IBL, каскадами и скелетными тенями. GPU instancing совместимых соседних примитивов Lambert и PBR |
| `yuyib::render_3d` lit path | `LitMeshRenderer3d::draw_instances_with_depth_load`, `LitSceneRenderer3d`, `LambertLighting3d` | [Lambert](../guides/lit-materials.md) | Направленный свет, ambient и маски. Окружение IBL настраивается в PBR |
| `yuyib::render_3d` standard path | `StandardMaterial3d`, `StandardRenderer3d` | [Стандартный материал](../guides/standard-material-and-scenes.md) | Выбор unlit и Lambert. Для metallic/roughness выбирайте PBR |
| `yuyib::shader` | `ShaderSource`, `ShaderProgram`, `ShaderPrototype` | [3D: scenes, materials и shaders](../guides/3d-and-shaders.md) | Описание WGSL и точек входа. За компиляцию отвечает renderer |

### Физика и игровая логика

| Модуль | Точки входа | Руководство | Особенности |
|---|---|---|---|
| `yuyib::physics` | `TriangleMesh3d`, `DynamicsBackend2d`, `DynamicsBackend3d`, `RapierDynamicsWorld2d`, `RapierDynamicsWorld3d` | [Запросы](../guides/physics.md), [динамика](limits-and-compatibility.md#physics-limits) | Адаптеры требуют `physics-rapier2d` или `physics-rapier` |
| `yuyib::input` | `InputProfile`, `KeyboardActionMap`, `WinitKeyboardAdapter`, `WinitUiAdapter` | [Управление](../guides/input-character-quests.md) | Для геймпада подключите `gamepad-2d` или `gamepad` |
| `yuyib::gameplay::interaction_3d` | `UseRaycast3dConfig`, `InteractionRequested` | [Scene ECS](../guides/scene-ecs-and-interactions.md) | Поиск ближайшей сферы за O(n). Подтверждение действия остаётся за игровой логикой |
| `yuyib::gameplay::interaction_2d` | `PointerInteraction2dConfig`, `InteractionLayer2d` | [2D pointer interaction](../guides/interaction-2d.md) | Проверка AABB за O(n). Передавайте точку в мировых координатах |
| `yuyib::gameplay::world_interaction` | `WorldInteractionState`, `WorldInteractionTarget`, `WorldInteractionEvent` | [World interactions](../guides/world-interactions.md) | Одна выбранная цель и одно действие на состояние. Поддерживаются нажатие и удержание |
| `yuyib::gameplay` | `ActionStates`, `InteractionRequested`, `DialogueGraph`, `DialogueSession` | [Gameplay](../concepts/gameplay.md) | Привязки физических устройств и подтверждение действий остаются за приложением |
| `yuyib::gameplay::quest` | `QuestBook`, `QuestSignal`, `QuestSnapshot` | [Input, character motor и quests](../guides/input-character-quests.md) | Формат сохранений, UI и репликацию определяет игра |
| `yuyib::gameplay::dialogue` | `DialogueSession`, `json::DialogueJsonImporter`, `json::DialogueFile` | [Диалоги](../guides/dialogue-assets.md) | JSON доступен с `dialogue-json`. Состояние диалога хранит игра |

### Интерфейс

| Модуль | Точки входа | Руководство | Особенности |
|---|---|---|---|
| `yuyib::ui` | `UiTree`, `components`, `UiScrollInertia` | [Компоненты](../guides/native-components.md) | Дерево и события. Окно подключается через `app` |
| `yuyib::ui_render` | `UiPaintList`, `UiImages`, `UiImageLimits` | [Native UI](../guides/native-ui.md) | WGPU, отсечение и бюджет загрузки изображений |
| `yuyib::ui_text` | `TextEngine`, `FontSet`, `TextEditor`, `accessibility` | [Ввод текста](../guides/native-text-layout.md) | Явные шрифты. Мост Windows UI Automation подключается отдельно |
| `yuyib::ui_text_render` | `TextRasterizer`, `TextGlyphRenderer::update_atlas` | [Native UI](../guides/native-ui.md) | Явное обновление атласа RGBA8 |
| `yuyib::webview` (feature) | Локальные страницы и типизированные события сессии | [WebView Phase 1](../guides/webview-windows.md) | Windows WebView2 поверх окна. Прямого вывода в GPU-текстуру нет |

### Source 1

| Модуль | Точки входа | Руководство | Особенности |
|---|---|---|---|
| `yuyib::vmf` | `VmfMap`, `VmfBlock` | [Source 1 / Hammer](../guides/source1-vmf.md) | Текстовый VMF. Разбор числовых плоскостей вынесен в `source1` |
| `yuyib::vmf_model` | `compile_brushes`, `compile_brushes_with_texture_sizes` | [Source 1 / Hammer](../guides/source1-vmf.md) | Выпуклые плоские грани. Для вычисления UV передайте размеры текстур |
| `yuyib::source1` | `adapt_map`, `compile_map`, `Source1AnimationPlayer` | [Source 1 / Hammer](../guides/source1-vmf.md) | Сборка VMF и чтение моделей. Для отрисовки анимации используйте `source1_render_3d` |
| `yuyib::source1_scene` | `spawn_entities` | [Source 1 / Hammer](../guides/source1-vmf.md) | Метаданные сущностей и координаты. Игровую логику назначает приложение |
| `yuyib::vmt` | `parse`, `VmtMaterial`, `VmtBlock` | [Source 1 / Hammer](../guides/source1-vmf.md) | Метаданные материала. Файлы текстур разрешает `source1_assets` |
| `yuyib::vtf` | `decode`, `decode_frames`, `VtfLimits` | [Source 1](limits-and-compatibility.md#current-source-1-vmf-limits) | VTF 7.0–7.5, 2D и несколько кадров, результат RGBA8 |
| `yuyib::source1_assets` | `Source1MaterialResolver` | [Материалы](../guides/source1-vmf.md) | Локальные VMT и VTF, включая `Patch` для базовой текстуры |
| `yuyib::bsp` | `Bsp::read`, `Bsp::parse`, `BspLimits` | [Source 1](limits-and-compatibility.md#current-source-1-vmf-limits) | Проверка заголовка VBSP и секций, PAKFILE в памяти |
| `yuyib::source1_bsp` | `Source1BspLoader`, `LoadedSource1Bsp` | [Source 1](limits-and-compatibility.md#current-source-1-vmf-limits) | Статические поверхности и коллизии. Игровую логику объектов задаёт приложение |
| `yuyib::source1_render_3d` | `Source1AnimatedModel3d` | [Source 1](limits-and-compatibility.md#current-source-1-vmf-limits) | Подготовка GPU, выбор клипа и отрисовка StudioModel |

## Проверка покрытия

Для сверки индекса с кодом выполните `cargo run --locked -p xtask -- docs --check`.
Полная сборка дополнительно проверяет опубликованные страницы Rustdoc.
