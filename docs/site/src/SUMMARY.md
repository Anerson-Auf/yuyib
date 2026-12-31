# Summary

[Yuyib Wiki](index.md)

# Введение

- [Начало работы](getting-started.md)
- [Учебный путь](tutorials/learning-path.md)
- [Что вы хотите сделать?](wiki/use-case-index.md)
- [Cargo features](reference/features.md)
- [Запускаемые примеры](reference/examples.md)

# Учебные tutorials

- [1. Первое окно (`Application`)](tutorials/first-window.md)
- [2. Первая игра (`Game` + ECS)](tutorials/first-game.md)
- [3. High-level загрузка glTF](tutorials/load-gltf-scene.md)
- [4. Первый 2D playable](tutorials/first-2d-playable.md)

# Основы (concepts)

- [Архитектура для пользователя API](concepts/architecture.md)
- [Runtime, ECS и события](concepts/runtime-ecs-events.md)
- [Assets и импорт](concepts/assets.md)
- [2D-ресурсы и animation](concepts/two-d.md)
- [Gameplay: actions, interactions и triggers](concepts/gameplay.md)
- [WebView architecture](concepts/webview-architecture.md)
- [Ограничения и совместимость](reference/limits-and-compatibility.md)

# Application и UI

- [Native Application](guides/application.md)
- [Один мир и несколько камер 2D и 3D](guides/scene-views.md)
- [Загрузка текстур в SceneView2d](guides/scene-2d-uploads.md)
- [Как выбрать API для Native UI](guides/native-ui-decisions.md)
- [Native UI foundation](guides/native-ui.md)
- [Компоненты и виртуальные списки](guides/native-components.md)
- [Подсказки поверх Native UI и мира](guides/native-tooltips.md)
- [Ввод и выделение текста](guides/native-text-layout.md)
- [Текстовое поле поверх Native UI](guides/native-text-overlay.md)
- [WebView: Windows Phase 1](guides/webview-windows.md)

# Game и ECS

- [Игра: окно, ECS и кадр](guides/game-lifecycle.md)
- [Background tasks](guides/tasks.md)
- [Input, character motor и quests](guides/input-character-quests.md)
- [Scene ECS, world transforms и interactions](guides/scene-ecs-and-interactions.md)

# 2D

- [От рисунка карты до 3D-сцены](guides/map-studio.md)
- [High-level Game2dScene](guides/game-2d-scene.md)
- [Исследование острова и мини-карта](guides/beacons-2d.md)
- [Стоимость правок карты и поиска пути](guides/map-edits-2d.md)
- [Sprites и animation](guides/sprites-and-animation.md)
- [Offline atlas manifest](guides/offline-sprite-atlas.md)
- [ECS atlas](guides/ecs-sprite-atlas.md)
- [ECS animation](guides/ecs-sprite-animation.md)
- [Sprite viewport culling](guides/sprite-viewport-culling.md)
- [Tilemaps и culling](guides/tilemaps.md)
- [Импорт слоёв Tiled](guides/tiled-layers.md)
- [Выбор и редактирование уровней](guides/levels-2d.md)
- [Видимость и освещение карты](guides/render-2d-visibility.md)
- [Tilemap kinematic collision](guides/tilemap-kinematic-physics.md)
- [2D pointer / touch interaction](guides/interaction-2d.md)

# 3D: сцены и камера

- [High-level Game3dScene](guides/game-3d-scene.md)
- [Streamed glTF (полный surface)](guides/streamed-gltf-scene.md)
- [Объект, transform и material](guides/3d-objects-transforms.md)
- [Hierarchy, размер и collision](guides/3d-transforms.md)
- [Animation: cross-fade и retarget](guides/animation-crossfade.md)
- [Static navigation queries](guides/static-navigation.md)
- [Свободная камера](guides/free-camera.md)

# 3D: materials и renderer

- [Model assets](guides/model-assets.md)
- [glTF / Blender import](guides/gltf-import.md)
- [Первый GPU mesh path](guides/3d-renderer.md)
- [Textured unlit materials](guides/textured-materials.md)
- [Lambert lighting и textures](guides/lit-materials.md)
- [StandardMaterial и glTF scene data](guides/standard-material-and-scenes.md)
- [Scenes, materials и shaders](guides/3d-and-shaders.md)
- [Texture sampling: mipmaps](guides/texture-sampling.md)
- [HDR post-processing](guides/hdr-post-processing.md)
- [Custom render passes](guides/custom-render-passes.md)
- [Source 1 / Hammer VMF](guides/source1-vmf.md)

# Assets и cook

- [Typed asset handles](guides/assets.md)
- [Загрузка без остановки окна](guides/asset-loading.md)
- [Свой importer plugin](guides/custom-importers.md)
- [Диалоги из JSON](guides/dialogue-assets.md)
- [Редактор графа диалогов](guides/dialogue-board.md)

# Physics и gameplay

- [Physics: быстрый prototype](guides/physics.md)
- [World interaction lifecycle](guides/world-interactions.md)

# Audio и networking

- [Audio](guides/audio.md)
- [Networking: bounded TCP](guides/networking.md)

# Справочник

- [Карта подсистем](reference/subsystems.md)
- [API Reference и покрытие](reference/api-reference.md)
- [Каталог crates](reference/crates.md)
- [Troubleshooting](reference/troubleshooting.md)
- [Статус API и versioning](reference/api-stability.md)
- [Глоссарий](reference/glossary.md)

# Документация (maintainers)

- [Как устроена эта документация](wiki/documentation-contract.md)
- [Глобальные темы](wiki/global-topics.md)
- [Шаблон страницы](wiki/page-template.md)
