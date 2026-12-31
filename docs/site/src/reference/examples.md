# Каталог запускаемых примеров

Запускайте команды из корня репозитория. Большинство примеров находится
в `crates/yuyib/examples`. Для них подставьте имя из таблицы.

```powershell
cargo run -p yuyib --example <name>
```

## Поиск по слоям в Windows

Пример [`native_layers`](../guides/native-components.md#поиск-по-слоям-в-windows)
входит в `crates/yuyib-app/examples`. Он показывает поиск по 100 000 слоёв,
избранное и перемещение фокуса с клавиатуры.

```powershell
cargo run --locked -p yuyib-app --features windows-accessibility --example native_layers
```

Для [проверки через UI Automation](../guides/native-text-layout.md#windows-ui-automation)
добавьте `-- --probe`. В этом режиме окно остаётся скрытым.

## Приложение, интерфейс и инфраструктура

| Example | Что показывает | Feature / ресурсы |
|---|---|---|
| `clear_window` | минимальное native WGPU window | default или `app` |
| `game_plugin_schedule` | `GamePlugin`, startup/update/fixed schedules | `game` |
| `render_graph_phases` | порядок custom render phases | `app` |
| `native_ui_gallery` | native widgets, layout, input and text | `ui` + локальный font/assets |
| `application_webview` | local WebView page and typed bridge | `webview`, Windows WebView2 |
| `asset_server_streaming` | background load/publication state | `assets` |
| `custom_importer` | registration/probe/import diagnostics | `assets` |
| `world_interaction_flow` | headless Enter/Stay/Exit, hold progress and authority request | `gameplay`, no fixtures/window |

## 2D

| Example | Что показывает | Feature / ресурсы |
|---|---|---|
| `sprite_atlas_ecs` | atlas, ECS sprite and animation | `two-d` |
| `offline_sprite_atlas` | typed bounded offline atlas import and runtime binding (headless) | `two-d` |
| `two_d_tile_playground` | tilemap + `PlayableLoop2d` (WASD, camera follow, walls) | `two-d` |
| [`beacons_2d`](../guides/beacons-2d.md) | Мини-карта, подсказки, разведка и загрузка на ходу. `-- --check` проходит игру без окна. `-- --slot <файл>` хранит прогресс между запусками | `--no-default-features --features two-d-runtime,ui` |
| [`dialogue_board`](../guides/dialogue-board.md) | Редактор реплик, ответов, переходов и правил. `-- --check` проверяет ветвление и историю без окна | `--no-default-features --features dialogue-json,ui` |
| [`map_edits_2d`](../guides/map-edits-2d.md) | Заливка, обход, Undo и Redo со сверкой по полной сетке. `-- --bench` измеряет p50 и p95 времени на CPU | `cargo run --locked -p yuyib-game-2d --example map_edits_2d`, без окна |
| `two_d_platformer_playable` | HL Rapier platformer (`PlatformerPlayable2d`, A/D + Space) | `--features "app,two-d,character-2d"` |
| `two_d_playable_hud` | Deep 2D C: `PlayableLoop2d` + Esc pause overlay | `--features "app,two-d,ui"` |
| `two_d_animator_playable` | Deep 2D D: AnimationSet + SM + `play` + velocity/facing (Space=attack) | `--features "app,two-d"` |
| `two_d_tiled_playable` | M7: Tiled farm from `for_tests/2d` + 4-dir walk | `--features "app,two-d"` + local `for_tests/2d` |
| `physics_rapier2d_smoke` | M4.13 Rapier 2D facade: platformer settle + top-down kinematic/trigger | `--features physics-rapier2d` |
| `physics_platformer2d_smoke` | M4 platformer controller: land/jump/one-way/wall via Rapier KCC | `--features character-2d` |
| `game2d_profile_smoke` | M5.1 `Game2dProfile`: World + Game2dScene shell | `--features profile-2d` |
| `playable_loop_2d_smoke` | Deep 2D A `PlayableLoop2d`: kinematic step + camera follow | `--features profile-2d` |
| `platformer_playable_2d_smoke` | Deep 2D B `PlatformerPlayable2d`: land + sprite/camera sync | `--features "two-d,character-2d"` |
| `playable_hud_2d_smoke` | Deep 2D C pause overlay tree + `with_active_flag` | `--features "app,ui"` |
| `sprite_animator_2d_smoke` | Deep 2D D `SpriteAnimator2d`: play/walk + facing + on_finished | `--features two-d` |
| `tiled_map_2d_smoke` | M7 Tiled JSON → bind `TileMap2d`/`TileCollision2d` | `--features two-d` |

## 3D и glTF

| Example | Что показывает | Feature / ресурсы |
|---|---|---|
| `game_3d_scene` | procedural model, light and high-level renderer | `app`, `three-d` |
| `gltf_material_policy` | high-level `ModelMaterialPolicy` on `GltfSceneLoad`, diagnostics summary, left/right repaired panels | `app`, `three-d`, **no external fixtures** |
| `gltf_material_usage` | material usage inventory + remap all users of `material_0` by name (no mesh indices) | `app`, `three-d`, **no external fixtures** |
| `gltf_unbound_material_fallback` | explicit unbound-primitive fallback via `ModelMaterialPolicy` (no silent white material) | `app`, `three-d`, **no external fixtures** |
| `gltf_texture_diagnostics` | texture usage inventory + unused/external/missing-UV-set importer diagnostics | `app`, `three-d`, **no external fixtures** |
| `frame_capture_smoke` | headless `OffscreenRenderer` + fixed `Camera3d` cube draw + PNG capture | `three-d`, `two-d`, **no window / no external fixtures** |
| `street_city_m1_smoke` | asset-backed M1 smoke: street city + grounded spawn + walk-clip animation + skinned draw + fixed-camera PNG with soft reference metrics | `three-d`, `two-d`, **no window**, needs street city + character GLBs |
| `static_navigation_queries` | headless static collider, walkable graph, nearest/reachability/path queries and typed no-path telemetry | `three-d` |
| `gltf_map_static_scene` | import and ECS materialization of static map | test GLB path |
| `gltf_map_loading_screen` | responsive load screen and bounded GPU publication | test GLB path |
| `gltf_pbr_lab` | textured PBR material path and diagnostics | `sci-fi_lab.glb` fixture |
| `animation_crossfade` | fixture-free clip transition, mid-fade retarget and pose output | `three-d`, no window/assets |
| `animated_girl_preview` | imported animation preview | animated GLB fixture |
| `velina_skeletal_preview` | skeletal rendering path | matching character GLB |
| `playable_vertical` | input + character motor vertical slice | 3D test assets |
| `cyberpunk_city_playable` | streamed street city + character; optional Rapier props overlay | street city + character GLB; `--features physics-rapier` for overlay |
| `playable_dynamics_overlay_smoke` | M5.2 `DynamicsOverlay3d`: solid trimesh + two-way reaction | `--features "three-d,physics-rapier"` |
| `equirect_hdr_smoke` | CPU Radiance/linear equirect ingest + hemisphere sample check | `three-d`, synthetic |
| `ggx_ibl_cook_smoke` | CPU GGX cook equirect → cube mips + BRDF LUT + `Game3dScene` probe/sky queue | `three-d`, `for_tests/` |
| `asset_cook_cache_smoke` | M3 disk cook cache: second glTF import is a hit (parse skipped) | none (synthetic) |
| `physics_rapier_smoke` | M4.1 Rapier facade: dynamic sphere settles on fixed cuboid | `--features physics-rapier` |
| `physics_rapier_kinematic_smoke` | M4.3 kinematic platform + trigger overlap + CCD | `--features physics-rapier` |
| `physics_rapier_joints_smoke` | M4.4 fixed/revolute joints + collision groups | `--features physics-rapier` |
| `physics_rapier_convex_smoke` | M4.5 convex hull + limited prismatic joint | `--features physics-rapier` |
| `physics_rapier_contacts_smoke` | M4.6 contact pairs + rope + `DynamicsFixedStepper3d` | `--features physics-rapier` |
| `physics_rapier_window` | M4.2–M4.6 Rapier window: full dynamics lab | `--features "app,three-d,physics-rapier"` |
| `physics_3d_showcase` | M4 3D high-level tour: mesh character slope+platform + Rapier facade | `--features "three-d,physics-rapier"` |
| `physics_3d_lowlevel` | M4 3D low-level escapes: one-way `step_with_collision`, mesh queries, groups | `--features "three-d,physics-rapier"` |
| `game3d_profile_smoke` | M5.1 `Game3dProfile`: shared pool + glTF load to Ready | `--features profile-3d` |
| `animated_character_smoke` | M5.2 `AnimatedCharacterLoad3d`: skeletal import + walk advance | `--features profile-3d` |
| `skybox_smoke` | fullscreen cubemap skybox from cooked outdoor mip0 (+Y vs −Y luma) | `three-d`, `two-d` (synthetic) |
| `directional_shadow_smoke` | orthographic directional shadow map darkens occluded ground (factor PBR) | `three-d`, `two-d` |
| `pbr_alpha_mask_smoke` | PBR `MASK` discards occluder shading + shadow cutout vs opaque | `three-d`, `two-d` |
| `specular_ibl_smoke` | factor-only prefiltered specular IBL probes (headless PNG) | `three-d`, `two-d` |

Пути к ресурсам указаны в начале исходного файла каждого примера.
При отсутствии файла проверьте путь из сообщения об ошибке.

## От задачи к объяснению

| После example прочитайте | Guide |
|---|---|
| `clear_window`, `render_graph_phases` | [Application](../guides/application.md), [custom passes](../guides/custom-render-passes.md) |
| `asset_server_streaming`, `custom_importer` | [Asset loading](../guides/asset-loading.md), [custom importers](../guides/custom-importers.md) |
| `two_d_tile_playground` | [Game2dScene](../guides/game-2d-scene.md), [tilemap physics](../guides/tilemap-kinematic-physics.md) |
| `offline_sprite_atlas` | [offline atlas manifest](../guides/offline-sprite-atlas.md), [custom importers](../guides/custom-importers.md) |
| `game_3d_scene` | [Game3dScene](../guides/game-3d-scene.md), [3D transforms](../guides/3d-transforms.md) |
| `gltf_material_policy` | [3D objects](../guides/3d-objects-transforms.md), [Streamed glTF](../guides/streamed-gltf-scene.md) |
| `gltf_material_usage` | [3D objects](../guides/3d-objects-transforms.md), [Streamed glTF](../guides/streamed-gltf-scene.md) |
| `static_navigation_queries` | [Static navigation queries](../guides/static-navigation.md) |
| glTF loading examples | [Streamed glTF](../guides/streamed-gltf-scene.md) |
| `animation_crossfade` | [Animation cross-fade](../guides/animation-crossfade.md) |
| playable examples | [Input and character](../guides/input-character-quests.md) |
| `world_interaction_flow` | [World interactions](../guides/world-interactions.md) |

## Ограничения

- Каждый пример показывает отдельный сценарий.
- Пути и количество диагностических сообщений могут зависеть от данных в `for_tests`.
- Для минимальной сборки выберите зависимости по [таблице возможностей](features.md).
- Чтобы проверить компиляцию без запуска окна, замените `cargo run` на
  `cargo check`, сохранив пакет, флаги и имя примера.
