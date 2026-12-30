# Roadmap Yuyib до Engine MVP

Проверки 2D, 3D и инструментов обновлены 2026-12-30. Остальные разделы
сохраняют оценку от 2026-08-02. Этот файл измеряет готовность продукта. ADR рядом
описывают принятые решения, но наличие ADR или отдельного типа Rust не означает,
что пользовательский milestone завершён.

## Правило завершения этапа

Этап закрывается только когда одновременно существуют:

1. рабочий vertical use-case через high-level API;
2. документированный low-level escape hatch;
3. limits, diagnostics и failure behaviour;
4. scoped tests и runnable example;
5. wiki-guide и актуальная capability matrix;
6. согласованный performance/correctness gate там, где он применим.

Новый разрозненный API не считается продвижением этапа сам по себе.

## Текущее состояние

| Область | Состояние | Главный остаток |
|---|---|---|
| Windows application | partial | multi-window, device-loss recovery, production diagnostics |
| Game/ECS lifecycle | M5.1, `PlayableLoop2d`, `ViewLayers<World>` | Состояние мира между запусками |
| Tasks/assets/importers | strong foundation | hot reload UI, eviction, shipping without importers |
| 2D | Deep 2D A–I, редактирование уровней, свет и тени, потоковая загрузка Tiled | Восстановление правок, работа с большими картами при изменении препятствий |
| 3D/glTF/animation | strong partial | compatibility tail, material overrides, animation authoring |
| 3D rendering | usable MVP | validated CSM, TAA/GTAO, GPU instancing, timestamps |
| Shader API | not as planned | high-level effects/material templates |
| Physics | Rapier 2D и 3D, контроллер платформера | Настройка физики в редакторе, [проверка кэша тайлов](https://github.com/Anerson-Auf/yuyib/pull/16) |
| Navigation | A* в сетке, `LevelNav2d` и [расстояния до общей цели](../site/src/guides/levels-2d.md#один-выход-для-многих-объектов) | Навигационные сетки, проверка [зазора для круга и подвижных препятствий](https://github.com/Anerson-Auf/yuyib/pull/16) |
| Gameplay | Интерактивные объекты, задания, [ветвление из JSON](../site/src/guides/dialogue-assets.md) | Сохранение активного сеанса, проверка действий на сервере |
| Native UI | Компоненты, виртуальные списки, текстовое поле и ввод IME | Системная доступность окна, интеграция с приложением |
| WebView | partial | facade decision, focus/accessibility/composition |
| Audio | partial | spatial audio, buses, streaming and device policy |
| Networking | early partial | TLS/auth, replication, prediction and observability |
| Source 1 | early partial | BSP/VPK/lightmaps/displacements/props/material integration |
| Source 2 | missing/research | format/version/legal matrix and importer plugin |
| Editor/authoring | E1 in progress | cook + ypack export/hydrate + LSP closed; cooked-only strip / shadow intents open |
| Documentation/release | partial | book freshness, golden tests, stable policy; Actions foundation CI landed |

## Критический путь

### Проверяемый путь между 2D и 3D

1. [Создать карту](../site/src/guides/map-studio.md), нарисовать стену и
   оставить проём. F5 передаёт несохранённый снимок отдельному процессу.
   [Два вида](../site/src/guides/scene-views.md) показывают один план через
   `Application::view_layers` или `Game::view_layers`.
2. Экспортировать GLB через Ctrl+E или `mapcheck`. Пример
   [load_blockout](../../tools/maps/studio/examples/load_blockout.rs)
   проверяет импорт через `Game3dProfile`, высоту статических коллайдеров
   по клеткам и освещение прохода двумя каскадами теней в 1920 × 1080.
   Набор сцен и таймеры для M2 проверяются в [PR №18](https://github.com/Anerson-Auf/yuyib/pull/18).
   Бюджет времени кадра на целевой видеокарте требует согласования.
3. [Собрать панель и клип](../../tools/maps/studio/docs/DESIGN.md).
   Пример `load_design` меняет ширину панели, проверяет фокус и выбирает
   кадр анимации через API движка. Привязка событий к действиям остаётся
   в приложении. Границы форматов собраны в [матрице](../site/src/reference/subsystems.md).

4. Для передачи без исходников собрать `mapcheck export plan.tmx plan.ypack`.
   [Просмотрщик](../site/src/guides/scene-views.md#передать-карту-одним-файлом)
   открывает пакет без соседних файлов. F5 использует тот же формат.
   Путь задаётся заново по двум клеткам и виден в обеих камерах.
5. [Открыть два этажа](../site/src/guides/scene-views.md#маршрут-между-этажами)
   из `tools/maps/examples/levels.yworld`. Короткий путь между комнатами
   проходит через тоннель за 35 шагов. В обеих камерах маршрут обрывается
   у стены. Нажатие Enter следует выбранной связи. Поиск по сеткам без
   окна показан в [level_route](../../crates/yuyib-profile-2d/examples/level_route.rs).
6. [Изменить связи](../site/src/guides/map-studio.md#связать-этажи) через
   Ctrl+Shift+L. После удаления второго выхода обход пропадает. Отменить
   удаление и собрать ZIP. Проверить исходный проект, сам архив и проект
   после распаковки. Во всех трёх случаях `mapcheck world --json` должен
   вернуть 35 шагов и те же три участка пути. С возможностью `world-bundle`
   [обе камеры](../site/src/guides/scene-views.md#открыть-zip-без-распаковки)
   принимают ZIP напрямую.
7. Проверить направление перехода через [mapcheck reach](../site/src/guides/map-studio.md#проверить-доступность-цели).
   При цели слева на верхнем этаже правая комната изолирована.
   Пример `level_flow` запрашивает следующий шаг для 1 024 объектов
   на четырёх этажах и сверяет выбранные пути с `find_path`.
8. Открыть тот же ZIP через [cooked_world](../site/src/guides/levels-2d.md#запуск-2d-сцены-из-zip)
   с `--no-default-features --features cooked-world`. Флаг `--gpu` после имени
   архива проверяет смену этажей без повторной загрузки текстур.

В [Windows CI](../../.github/workflows/map-tools.yml) отдельно проверяется
workspace `tools/maps`. Проверки окна просмотра, рендера интерфейса и теней
требуют локального GPU. Этот путь покрывает только работу с картой, панелью
и клипами. Критерии готовности основного Editor остаются ниже.

### E1 — Первый полезный Editor vertical slice

Editor — отдельный strategic development-tool track и consumer runtime, а не
новый владелец Engine lifecycle. Начало track не означает клон Unreal/Unity и
не закрывает недостающий runtime capability через UI.

Порядок реализации:

1. ~~Project/Asset Browser~~ — **partial closed:** open/create `project.yuyib`,
   scene list, asset browser shell; track `.yasset` + GUID-preserving rename for
   glTF. Открыто: GUID move across folders, file-watcher conflict, dependency
   graph;
2. production importer diagnostics и non-destructive reimport — **partial:**
   `yuyib-gltf-authoring` PreviewAdapter + settings → `ImportOptions`, Editor
   non-destructive reimport. Открыто: selection/overlays, full Asset DoD
   (`yuyib.gltf-import` / `yuyib.gltf-preview` = `Asset`);
3. ~~asset preview через общий importer/cooker/renderer path~~ — **partial:**
   production `GltfSceneLoad` path + host-registered adapter; overlays +
   mesh/material/**animation** selection. Открыто: full Asset DoD / material
   override;
4. ~~scene hierarchy, Inspector, commands и transform gizmo~~ — **closed:**
   hierarchy, Inspector, undo/redo, Move/Rotate/Scale gizmo, Model3d
   place/spawn;
5. ~~GUID/versioned scene save/load с opaque unknown preservation~~ — **closed**
   для foundation schemas (`.yscene` round-trip);
6. ~~process-isolated Play Mode~~ — **closed** для first playable slice:
   `yuyib-play` pins `--project` / `--scene` / `--scene-revision` /
   `--scene-file-revision` (blake3), Player motor + mesh collider, authored
   light, dark PBR fallback; `host.process` возвращает pin + exit code.
   Apply-Play reverse-sync отключён;
7. source/system navigation — **partial closed** (file tree + coverage systems /
   runtime/authoring jump); LSP diagnostics + completion + hover + rename +
   code actions + allowlisted `workspace/executeCommand` (`rust-analyzer.*`) shipped.

Evidence (closed items): Transform gizmo; Player motor; mesh physics;
DirectionalLight transform/cone; dark Play fallback. Full E1 DoD ниже не
закрыт: Asset import/preview evidence, coverage CI, cooked-only Play.

Definition of Done: реальный 3D asset проходит bounded/cancellable import,
material/mesh/animation selection и geometry/material diagnostics; preview имеет
collision/normals/tangents/UV/bounds overlays и совпадает с Play renderer route;
asset можно разместить, изменить, сохранить и открыть без компиляции; runner
crash не роняет Editor; selected component ведёт к adapter-у, owning plugin и
читающим/пишущим systems. Capability coverage machine-readable и проверяется CI.

Normative contract: [RFC 0011](0011-editor-authoring-contract.md) и
[Editor engine integration](../editor/ENGINE_INTEGRATION.md).

### M1 — Correct playable 3D vertical slice

**Status: closed** (street-city playable/smoke path). Дальнейшая 3D-работа —
M2 и ниже по ROADMAP.

Definition of Done:

- importer публикует mesh/material/texture diagnostics;
- source geometry не скрывается эвристиками по node name/index;
- partial PBR materials и emissive strength сохраняются;
- missing source material получает явный fallback или override manifest;
- loading, grounded spawn, collision, animation и camera проходят smoke scenario;
- фиксированный camera pose имеет reference screenshot;
- asset-specific glue вынесен из example в reusable policy/cooker boundary.

Evidence:

| DoD item | Evidence |
|---|---|
| importer diagnostics | glTF codes + `LoadedGltfScene::diagnostics`; `gltf_texture_diagnostics` |
| no hide-by-name heuristics | semantic collision selectors; materials via `ModelMaterialPolicy` |
| partial PBR / emissive | PBR channel-wise UV fallback; night/street policies |
| missing material fallback | `ModelMaterialPolicy` + unbound/factor-only diagnostics |
| smoke: load/spawn/collision/animation/camera | `street_city_m1_smoke` |
| reference screenshot | headless PNG + soft `Rgba8ReferenceMetrics` in `street_city_m1_smoke`; `frame_capture_smoke` |
| asset glue boundary | `examples/support/street_city.rs`, `playable_character.rs`; `ModelMaterialPolicy` |
| spawn selection diagnostics | `CharacterSpawnReport3d` / `spawn_on_surface_mesh_with_report` |

Known material gap (deferred, не блокирует закрытие M1): `sci-fi_girl` использует
`KHR_materials_pbrSpecularGlossiness`; корректный read — через SG→MR conversion
или M2 IBL, не через metallic patches на skeletal diffuse path.

### M2 — Standard rendering baseline

**Status: usable MVP** по пунктам ниже. Полный DoD (visual regression, 1080p
budget) ещё открыт.

Порядок реализации:

1. ~~mipmaps, sampler policy, anisotropic filtering и color-space correctness~~ —
   **done:** `TextureSampler` / `TextureMipmapPolicy`, CPU mip generation
   (sRGB→linear), anisotropy fallback, model-to-PBR sampler binding
   (`yuyib-render-texture`, `yuyib-model-assets`). Остаток: array-texture mips,
   sampler dedupe, visual goldens;
2. environment lighting / IBL и BRDF LUT — **usable MVP:** L2 SH diffuse;
   factor-only prefiltered specular cube/LUT (`specular_ibl_smoke`);
   CPU Radiance HDR / equirect ingest (`PreparedEquirectEnvironment3d`,
   `equirect_hdr_smoke`); CPU GGX cook equirect → cube mips + BRDF LUT
   (`cook_ggx_specular_ibl`, `ggx_ibl_cook_smoke`); street-city / playable
   outdoor probe + skybox (`Game3dScene::with_environment`, `skybox_smoke`);
   `for_tests/outdoor_probe.hdr` via `street_city::load_outdoor_equirect`.
   Открыто: authored high-res probe capture;
3. directional shadow maps — **usable MVP** (street = 1 cascade): depth-only
   pass, ortho map, factor/textured PBR 3×3 PCF, texel-stable focus, MASK
   cutouts (`directional_shadow_smoke`, `pbr_alpha_mask_smoke`). 2-cascade API
   есть, для playable parked после nested-ortho regressions. Открыто:
   validated CSM, skinned casters;
4. alpha mask и transparency policy — **usable MVP:** PBR MASK (factor +
   textured) + shadow cutout (`pbr_alpha_mask_smoke`). Открыто: factor-only
   Blend, unlit MASK, A2C;
5. bloom для emissive — **usable MVP:** HDR bright-pass + 4-level
   downsample/upsample before ACES (`BloomConfig`,
   `ColorPostProcess::with_bloom`; street / `yuyib-play` —
   `BloomConfig::street_city()`). Открыто: dirty-lens, dirt mask, adaptive
   threshold, Offscreen HDR smoke;
6. FXAA/TAA — **usable MVP (FXAA):** LDR FXAA after ACES (`FxaaConfig` /
   `ColorPostProcess::with_fxaa`; playable / `yuyib-play` —
   `FxaaConfig::street_city()`). Открыто: TAA, SMAA;
7. SSAO/GTAO и color grading LUT — **usable MVP (SSAO + parametric grade):**
   half-res depth-only SSAO (`Game3dScene::with_ssao`); `ColorGradeConfig`
   after ACES (`ColorPostProcess::with_color_grade`). Открыто: GTAO, bilateral
   blur, cooked 3D LUT;
8. instancing, GPU timings и allocation/draw diagnostics — **usable MVP
   (diagnostics + textured PBR UBO ring):** `SceneDrawStats` /
   `Game3dSceneStats::summary_line`; 8-slot UBO ring for textured PBR;
   `YUYIB_RENDER_GRAPH_TIMINGS`. Примеры измерений на GPU, пакетной отрисовки
   и сравнения с эталоном перечислены ниже. Расширение кольцевых буферов
   и утверждение целевого времени кадра остаются открытыми задачами.

Definition of Done: outdoor, indoor PBR и transparent/emissive reference scenes,
visual regression, resize/resource lifecycle tests и согласованный 1080p budget
на reference Windows GPU.

#### Проверки рендера в отдельных ветках

| Направление | Проверка | Граница |
| --- | --- | --- |
| [2D и текстуры](https://github.com/Anerson-Auf/yuyib/pull/16) | `visual_regression_2d`, `tile_array_2d`, `sprite_array_2d` | Свет после изменения размера, выбор слоя и уровня детализации, объединение тайлов и спрайтов |
| [Сцены и таймеры](https://github.com/Anerson-Auf/yuyib/pull/18) | `render_reference_3d`, `gpu_timings`, `ssao_bilateral`, `color_lut`, `hdr_bloom`, `fxaa_views` | Улица, интерьер, стекло, изоляция камер, переход из 3D в 2D с SSAO, свечение и сглаживание на DX12 и Vulkan |
| [Геометрия и тени](https://github.com/Anerson-Auf/yuyib/pull/19) | `mesh_instancing`, `pbr_instancing`, `skinned_shadows`, `shadow_cascades` | Сравнение с одиночными вызовами, анимированные меши, движение камеры между каскадами на тестовой улице |

Эти проверки дополняют M2. Для приёмки нужны повторяемые замеры на выбранной
конфигурации и согласованные пороги.

### M3 — Cooked asset pipeline

**Status: M3.1 + M3.2 usable MVP.** Next critical path: **M4** physics facade.
Static mesh + kinematic character остаются для corridor playable до M4.

Evidence:

- `AssetCooker` / `CookKey` / `CookManifest` / `CookCache` (`yuyib-assets`);
- glTF imported-asset cooker (`import_scene_bytes_cached`,
  `import_scene_bytes_cached_at`, schema-prefixed bincode);
- source-only cache key (skip-parse); external buffer/image fingerprints
  invalidate dependents (`dependency_fingerprints_match`);
- `GltfSceneLoadConfig::with_cook_cache`; street-city / playable —
  `for_tests/.yuyib_cook`;
- `asset_cook_cache_smoke`, `yuyib-gltf` cook tests (incl. external buffer miss).
- [Подготовленные карты](../../crates/yuyib-tiled/src/cook/README.md).
  `cooked_map` и `ldtk_world` разделяют сборку и загрузку на два процесса.
  Для карты Tiled с одним атласом `cook_atlas_pack` и `decode_atlas_pack`
  связывают YMAP и PNG в одном YPACK. Для нескольких атласов в
  [PR №15](https://github.com/Anerson-Auf/yuyib/pull/15) есть
  `pack_maps --atlases` и `load_maps --atlases`. Читатель возвращает
  отдельные изображения и соответствие тайлсетов дескрипторам.
- `WorldScene2d::from_bundle` загружает отдельный набор одноатласных карт
  в один `Game2dProfile`. Для одинаковых размеров и пикселей достаточно одной
  текстуры. Первая загрузка обслуживает этаж начала маршрута.

**Deferred to v2.0 / post-core (не блокирует M4–M5):**

- full reverse dependency graph + editor hot-reload UI / file watchers;
- Сборка без импортёров исходников для всех форматов. Для карт 2D уже есть
  `two-d-runtime` и `cooked-world`. В графе зависимостей этого варианта
  отсутствует `yuyib-tiled/source-import`. Отдельная проверка в Windows CI
  сверяет путь через два перехода с результатом `mapcheck`.
- [PR №19](https://github.com/Anerson-Auf/yuyib/pull/19) проверяет сохранение `ImportReport` через `cook_report write` и `cook_report read` в двух процессах.
- В том же PR `split_static` и `streamed_split` проверяют деление статической
  геометрии до создания коллизий. Укажите `with_static_mesh_split` при
  загрузке. Пример `snapshot_residency --bench` распределяет общий бюджет
  загрузки между несколькими камерами. Выгрузку моделей и политику выбора
  бюджета определяет приложение.
- TAA/SMAA, GTAO, сборка 3D LUT для поставки и расширение кольцевых буферов.
  Инстансинг и запросы временных меток GPU проверяются в PR №18 и №19.
- Editor post-process knob persistence / HUD diagnostics polish.

Definition of Done (core): неизменённый GLB повторно не парсится (**done**);
изменение external buffer/image invalidates только зависимый cook entry
(**done**); shipping-without-importer + mesh-split + hot-reload UI → v2.0.

### M4 — Physics facade над mature backend

**M4.1–M4.13 usable MVP slice:** Rapier 3D facade + playable side-by-side overlay
(`DynamicsOverlay3d` in `yuyib-profile-3d`, feature `rapier` / `physics-rapier`):
local solid **map trimesh**, props, kinematic character sphere, soft two-way
reaction, **configurable walkable slope**, and **kinematic moving platforms** on
the mesh character path
(`CharacterController3d::step_on_triangle_mesh_with_platform` + carry). Character
locomotion still uses `TriangleMesh3d` queries — no motor rewrite onto Rapier.
**M4.13:** Rapier 2D facade (`RapierDynamicsWorld2d`, feature `physics-rapier2d`)
mirrors early 3D surface — fixed/dynamic box/ball/capsule, kinematic platforms,
triggers, collision groups, CCD, contacts, joints, `DynamicsFixedStepper2d`,
platformer + top-down configs; smoke `physics_rapier2d_smoke`.

Собственные static queries/BVH сохраняются. General-purpose rigid-body solver
не следует разрабатывать внутри Yuyib: dynamic bodies, broadphase, CCD, sleeping,
joints и determinism должны прийти через заменяемый mature backend adapter
(**Rapier #1**; Avian #2 later).

**Still open (M4 DoD remainder / v2.0):** editor physics UI; replacing 3D character
mesh queries with backend mesh queries.

**3D examples (done):** `physics_3d_showcase` (high-level mesh character + Rapier
facade tour) and `physics_3d_lowlevel` (custom `step_with_collision`, direct mesh
queries, collision groups / contacts).

**2D examples (done for facade + platformer MVP):** `physics_rapier2d_smoke`
(platformer settle + top-down kinematic/trigger) and `physics_platformer2d_smoke`
(`PlatformerController2d`: gravity/jump/coyote/buffer, walls, one-way platforms via
Rapier KCC — separate from top-down `KinematicSpriteController2d`).

В [PR №16](https://github.com/Anerson-Auf/yuyib/pull/16) пример `convex_tiles_2d`
проверяет выпуклые препятствия, датчик и точный луч на наклонной поверхности.
Для этого примера включите `rapier2d` в пакете `yuyib-physics`.
В том же PR `shape_cast_2d` проверяет прохождение круга и капсулы через
проём, его расширение, отмену и повтор. В `circle_nav_2d` малый круг идёт
прямо, большой обходит стену. Проверка радиуса оперирует клетками сетки,
для сопоставления с физическим кругом нужны квадратные клетки.
В [PR №19](https://github.com/Anerson-Auf/yuyib/pull/19)
пример `physics_3d_lowlevel --query-bench` измеряет перемещение капсул.
Для управления через `RapierCharacter3d` включите `rapier` в `yuyib-profile-3d`.

**v2.0 polish (do not block):** editor physics UI, replacing character mesh
queries with backend mesh queries.

Definition of Done: static/kinematic/dynamic bodies, box/sphere/capsule/convex,
triggers/contacts, filters, CCD, joints, moving platforms и slope-aware character
controller; simulation изменяется только в `FixedUpdate`; существуют 2D
top-down, 2D platformer и 3D physics examples.

### M5 — Ergonomic high-level profiles

**M5.1 usable MVP slice:** composition profiles that collapse repeated owner
wiring without hiding budgets/errors:

- `Game3dProfile` (`yuyib-profile-3d`, feature `profile-3d`) — shared `TaskPool`,
  `Game3dScene`, one `GltfSceneLoad`/`LoadedGltfScene` lifecycle, prepare/render
  helpers; smoke `game3d_profile_smoke`.
- `CharacterGame3d` — opt-in mesh character spawn/step on profile layers or raw
  meshes (not folded into the base profile).
- `Game2dProfile` (`yuyib-profile-2d`, feature `profile-2d`) — `World` +
  `Game2dScene`, animation step + render helpers; smoke `game2d_profile_smoke`.

**Deferred / explicit decisions:**

- `NativeApplicationProfile` — low ROI while `Application` already is the native
  builder; revisit when ≥2 repeated app compositions exist.
- Standalone `Web` facade / `yuyib-web` — **deferred**. Keep
  `Application::webview(...)` behind `webview` until a first-class `WebSurface`
  lifecycle (non-overlay placement, focus/accessibility) exists. A thin alias
  now would fossilize an underspecified API (RFC 0001 gap).

Definition of Done (remaining): migrate more playables onto profiles where
policy is stable (`cyberpunk_city_playable` uses `Game3dProfile` +
`AnimatedCharacter3d` + `PlayableLoop3d` + `DynamicsOverlay3d`). **Current:**
Deep 2D A/B/C/D (`PlayableLoop2d` / `PlatformerPlayable2d` / pause HUD /
`SpriteAnimator2d`) + M7 Tiled objects / locations / composer (`yuyib-tiled`
object layers, `LocationStack2d`, `TileMapComposer2d`).
[TopDownPlayable2d](https://github.com/Anerson-Auf/yuyib/pull/16) связывает
Rapier, управление сверху, камеру и ECS в фиксированном такте 60 Гц.
Пример `top_down_profile_2d` при `character-2d` сравнивает движение круга
и капсулы при 30 и 120 кадрах в секунду. Аудио и взаимодействия остаются
отдельными адаптерами.

## Ближайший порядок работ

1. M6. Проверить ввод и перемещение фокуса в окне Windows, в том числе
   с системной IME и экранным диктором. Для длинного списка проверить
   сохранение фокуса и позиции после изменения размеров.
2. **High-Level composition (M5.2)** — engine-owned playable loop, не helpers в
   `examples/support`:
   - `AnimatedCharacter3d` / `AnimatedCharacterLoad3d` (**done**, smoke
     `animated_character_smoke`);
   - `EnvironmentPreset` / `Game3dProfile::with_environment` (**done**, street-city
     IBL/shadows/SSAO);
   - `Game3dPlayableLoad` co-load map+character (**done**);
   - `PlayableLoop3d` (controls+camera+step+draw) (**done**, playable migrated);
   - `DynamicsOverlay3d` (**done**, feature `rapier` / `physics-rapier`; smoke
     `playable_dynamics_overlay_smoke`).
   **DoD:** `cyberpunk_city_playable` ≈ 150–250 строк без glue-support для
   avatar/IBL/input/step/dynamics (остаётся window Application glue + street knobs).
3. **Deep 2D** — HL-паттерны как M5.2 3D:
   - A. `PlayableLoop2d` + `CameraFollow2d` (**done**, smoke
     `playable_loop_2d_smoke`; `two_d_tile_playground` migrated);
   - B. `PlatformerPlayable2d` (**done**, feature `character-2d`; smoke
     `platformer_playable_2d_smoke`; windowed `two_d_platformer_playable`);
   - C. thin UI pause/HUD (**done**: `ApplicationUi::with_active_flag` +
     `pause_overlay_tree`; smoke `playable_hud_2d_smoke`; windowed
     `two_d_playable_hud`);
   - D. AnimationSet + State Machine + `play("walk")` + velocity/facing
     (**done**: `yuyib-animation`, `SpriteAnimator2d`; smoke
     `sprite_animator_2d_smoke`; windowed `two_d_animator_playable` — playground
     not rewritten);
   - E. Tiled JSON/TMX + LDtk → `TileMap2d` (**done**: objects point/rect/
     ellipse/polygon, `.tsj`/`.tsx`, flips, multi visual layers, multi-tileset,
     TMX/TSX, bounded LDtk, parallax, world layout).
   - F. Location stack + map composer (**done slice**).
   - G. Camera world bounds + zoom/pan/shake + cinematic + cuts (**done**:
     `CameraFollowRuntime2d`, `CameraDirector2d` / `CameraCut2d`).
   - H. InteractionPrompt2d (**done**: cursor/label/highlight from
     `WorldInteractionState`).
   - I. Tile region animation + TileNavGrid2d + gilrs adapter (**done**:
     Tiled `animation` → `TileRegionAnimation2d`; A* nav; feature `gamepad`).
   - Следующие проверки охватывают доступность и звуковые шины.
  Rapier2D facade / `PlatformerController2d` / `Game2dProfile` smokes уже есть.

Пункты A–I составляют базовый набор Deep 2D. Проверка сохранения состояния
и работы с большими картами ведётся отдельно.
[Диалоги из JSON](../site/src/guides/dialogue-assets.md) подключаются
через `dialogue-json`. Импортёр проверяет версию, условия и связи до
создания `DialogueGraph`. Пример `dialogue_asset` передаёт состояние
`DialogueSession` и `StoryFlags` в `dialogue_overlay_tree`, обновляет
`ApplicationUi::replace_tree` и проверяет действия. Сигналы `QuestBook`
проверяются отдельно. Визуальный редактор графа остаётся открытой задачей.

End-game / later (не в текущем HL-базисе): particles/FX, weapon attach sockets,
dash/attack timelines beyond simple once→idle, blend trees / crossfades.

### M6 — Application capability completion

| Возможность | Воспроизводимая проверка | Что ещё проверить |
| --- | --- | --- |
| [Компоненты](../site/src/guides/native-components.md) | `native_components_window`, вкладки, меню, 100 000 образцов в виртуальном списке | Навигация при изменении данных в приложении |
| [Ввод текста](../site/src/guides/native-text-layout.md) | `native_text_input --headless`, выделение, графемы, композиция IME и пиксели | Системная IME, [доступность поля](https://github.com/Anerson-Auf/yuyib/pull/17) и экранный диктор |
| Прокрутка и изображения | Вложенные области `ScrollView`, отсечение текста и прямоугольников, перенос ползунка, `ApplicationUi::extract_image_draw_list` | [Текстуры на GPU и инерция](https://github.com/Anerson-Auf/yuyib/pull/18) на разных DPI |

В [PR №17](https://github.com/Anerson-Auf/yuyib/pull/17) примеры
`input_profile` и `keyboard_routing` проверяют сохранение раскладки и приоритеты
ввода. В `atlas_updates` сравниваются попиксельно кадры после полной
и частичной загрузки глифов. В `font_fallback` приложение передаёт два файла
шрифтов. Пример проверяет каретку, выделение и отрисовку текста с кириллицей
и ивритом. Для проверки каждого графического API используйте
`atlas_updates` с параметром `--fallback`. Остаются проверка физического
геймпада и работа системной IME.
В [PR №18](https://github.com/Anerson-Auf/yuyib/pull/18) пример `spatial_mixer`
проверяет слушателя, источники и шины в памяти. Для приёмки остаётся вывод на
устройство. У WebView открыты передача фокуса, ввод, доступность и выбор API.

### M7 — Content formats

Только после M3:

1. Tiled JSON/TMX или LDtk — **JSON/TMX + base64/zlib/gzip/zstd + LDtk**
   (`.ldtkl`, multi-tileset, layer offsets, world layout, **parallax**,
   **ellipse/polygon**, **tile animation**, **TileNavGrid2d**, virtual sticks,
   `InteractionPrompt2d`, **gilrs** via feature `gamepad`).
   [Проверка ломаных и объектов с GID](https://github.com/Anerson-Auf/yuyib/pull/15)
   охватывает JSON и TMX. В том же PR примеры `pack_chunks` и `load_chunks`
   проверяют чтение видимых областей из YPACK с ограничением памяти кэша.
   Вместе с `pack_chunks --atlas` пример `stream_chunks` загружает окна
   в фоне без исходных карт и соседнего PNG. Вариант `pack_chunks --atlases`
   сохраняет несколько PNG с разными сетками. Читатель возвращает изображения
   через `take_atlases` и сопоставляет текстуры с наборами плиток через
   `texture_bindings`. Оба читателя собираются без
   импортёров исходных карт. Пример `tiled_contours` проверяет координаты
   контуров и разбиение вогнутого препятствия на треугольники.
   В LDtk используется квадратная сетка.
2. Source 1 VMF material/UV/entity completion;
3. BSP/VPK/lightmaps/displacements/props;
4. TrenchBroom MAP;
5. Source 2 research RFC и compatibility matrix;
6. Source 2 importer plugin.

Importer готов только вместе с supported-version matrix, coordinate conversion,
limits, fixtures, malformed corpus и cooked output.

### M8 — Client/server capability

Не реплицировать ECS world целиком. Нужны stable protocol/entity IDs,
authentication/TLS, admission control, timeouts/reconnect, snapshots/deltas,
authority validation, interpolation/prediction/reconciliation, replication
allow-list, metrics и replay tests.

### M9 — Release gate

Windows CI, reproducible wiki build, public API/limits consistency, examples для
каждой major capability, GPU/WebView smoke checklist, benchmarks, visual golden
tests, importer/network fuzzing, API stability/migration policy, changelog и хотя
бы один minor cycle без breaking high-level API.

## Граница Engine MVP

MVP достигнут, когда без internal workaround можно сделать:

- native desktop application с полноценным базовым UI;
- 2D игру с импортированной картой, animation, physics, audio и interactions;
- 3D игру со streamed glTF, PBR/IBL/shadows, animated character, dynamic physics,
  interactions и save state;
- optional WebView UI и headless server/simulation;
- custom importer по публичному guide и shipping cooked build;
- high-level examples плюс отдельные low-level escape-hatch examples.

Source 2, matchmaking и AAA world streaming в Engine MVP не входят. Editor
остаётся отдельным development-tool track: его vertical slice приоритетен для
проверки capabilities, но сам по себе не закрывает недостающие Engine MVP
runtime requirements.

## Не строить сейчас

- собственный ECS или general-purpose rigid-body solver;
- dynamic Rust plugin ABI;
- visual scripting, node shader editor и попытку сразу повторить весь
  Unreal/Unity поверх незавершённого first vertical slice;
- собственный text/code editor вместо зрелого component + rust-analyzer/LSP;
- Editor-only glTF/image decoder или renderer, расходящийся с Play Mode;
- Source 2 до cooked asset contract;
- HLOD/virtual texturing/world partition до обычной residency и instancing;
- full multiplayer replication до authority/security protocol;
- cross-platform до стабильного Windows MVP;
- WebView-as-GPU-texture;
- pixel-perfect копию Sketchfab через неизвестные light presets вместо
  корректного material/render pipeline.
