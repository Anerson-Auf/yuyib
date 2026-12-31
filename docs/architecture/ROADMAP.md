# Roadmap Yuyib до Engine MVP

Проверки Native UI и 2D обновлены 2026-12-31, 3D и инструментов — 2026-12-30. Остальные разделы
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

Изменения из PR №15–20 вошли в `main`. Ссылки на PR сохраняют историю
решений. Примеры ниже запускаются из корня репозитория.

| Область | Состояние | Главный остаток |
|---|---|---|
| Windows application | partial | multi-window, device-loss recovery, production diagnostics |
| Game/ECS lifecycle | `PlayableLoop2d`, `ViewLayers<World>`, выборочные снимки уровней [2D](https://github.com/Anerson-Auf/yuyib/pull/16) и объектов [3D](https://github.com/Anerson-Auf/yuyib/pull/19) | Сохранение всего сеанса с состоянием симуляции |
| Tasks/assets/importers | [Пакеты карт и атласов](https://github.com/Anerson-Auf/yuyib/pull/15), [загрузка моделей по камерам и зонам](https://github.com/Anerson-Auf/yuyib/pull/19) | Горячая перезагрузка в редакторе и поставка всех форматов без исходных импортёров |
| 2D | Редактирование уровней, свет и тени, потоковая загрузка Tiled и LDtk, индексы этажей, [разведка и сохранение в пути](../site/src/guides/beacons-2d.md), [замеры правок и A*](../site/src/guides/map-edits-2d.md) | Проверка полного времени кадра на целевых картах с массовыми правками |
| 3D/glTF/animation | Загрузка готовых частей статической сцены без GLB, отчёт импорта из кэша, тени от текущей позы | Совместимость материалов и редактирование анимации |
| 3D rendering | [Сравнение с эталоном и метки времени GPU](https://github.com/Anerson-Auf/yuyib/pull/18), [инстансинг и два каскада](https://github.com/Anerson-Auf/yuyib/pull/19) | Исходная уличная сцена, бюджет 1080p, TAA и GTAO |
| Shader API | not as planned | high-level effects/material templates |
| Physics | [Кэш тайлов и запросы фигур 2D](https://github.com/Anerson-Auf/yuyib/pull/16), [наклонные опоры и обмен импульсами в Rapier 3D](https://github.com/Anerson-Auf/yuyib/pull/19) | Настройка параметров физики в редакторе |
| Navigation | [Общая цель для нескольких этажей](../site/src/guides/levels-2d.md#один-выход-для-многих-объектов), [проверка зазора для круга](https://github.com/Anerson-Auf/yuyib/pull/16) | Навигация по произвольным поверхностям |
| Gameplay | Интерактивные объекты, задания, [ветвление из JSON](../site/src/guides/dialogue-assets.md) | Сохранение активного сеанса, проверка действий на сервере |
| Native UI | [Поиск по 100 000 слоёв](../site/src/guides/native-components.md#поиск-по-слоям-в-windows), общий фокус поля и списка, [UI Automation](../site/src/guides/native-text-layout.md#windows-ui-automation) | Полный проход с диктором и системной IME |
| WebView | partial | facade decision, focus/accessibility/composition |
| Audio | [Источники, слушатель и шины в памяти](https://github.com/Anerson-Auf/yuyib/pull/18), [раздельная пауза мира и меню](../site/src/guides/audio.md#пауза-игрового-мира) | Проверка физического выхода, потоков и смены устройства |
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
   В режиме R выбрать цель `13,5` на этаже «Верх». С Shift закрыть клетку
   `4,5` и нажать F5. [В обеих камерах](../site/src/guides/scene-views.md#временные-препятствия)
   обход занимает 37 шагов вместо 35. Открыть клетку и закрыть выход
   `21,14` на этаже «Тоннель». Из 429 открытых клеток
   до цели можно дойти только из 53. Esc снимает временные препятствия. При повторном
   открытии проекта исходные связи и путь должны сохраниться.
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

Базовая отрисовка работает. В отдельных ветках есть эталонные сцены,
попиксельные сравнения и измерение времени на GPU. Для закрытия M2
осталось согласовать конфигурацию Windows и бюджет кадра в 1080p.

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
3. Направленные тени. В основной уличной сцене включён один каскад.
   В [PR №19](https://github.com/Anerson-Auf/yuyib/pull/19) примеры
   `shadow_cascades` и `skinned_shadows` проверяют два каскада, движение
   камеры через границу каскадов, тени за пределами кадра и скелетные
   меши в текущей позе. Проверка исходной улицы на целевом GPU остаётся.
4. Материалы. В том же PR тесты `unlit_mask` и `pbr_blend` проверяют
   отсечение по альфа-каналу и порядок полупрозрачных поверхностей.
   Для PBR с тенями есть `pbr_alpha_mask_smoke`. Открыт A2C.
5. Свечение. `BloomConfig` управляет четырьмя уровнями размытия до ACES.
   В [PR №18](https://github.com/Anerson-Auf/yuyib/pull/18) пример
   `hdr_bloom` проверяет границу соседних камер. Остаются маска объектива
   и адаптивный порог.
6. Сглаживание. `ColorPostProcess::with_fxaa` применяется после ACES.
   Пример `fxaa_views` проверяет соседние виды 2D и 3D. Открыты TAA и SMAA.
7. Затенение и цвет. Для `Game3dScene::with_ssao` в PR №18 проверены
   двусторонняя фильтрация и повторное использование области кадра при
   переходе к 2D. `color_lut` проверяет выборку из трёхмерной текстуры.
   Остаются GTAO и подготовка таблицы при сборке ресурсов.
8. Пакетная отрисовка и измерения. В PR №19 совместимые экземпляры
   Lambert и PBR используют общие команды, включая проход теней.
   В `mesh_instancing` для 513 видимых кубов нужны две команды.
   При исчерпании страниц остаётся одиночная отрисовка. Для сравнения
   используются `SceneDrawStats` и `Game3dSceneStats::summary_line`.
   В PR №18 `gpu_timings` измеряет время на адаптере с поддержкой запросов
   временных меток. Расширение кольцевых буферов остаётся открытым.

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
- В [PR №19](https://github.com/Anerson-Auf/yuyib/pull/19) примеры
  `cook_report write` и `cook_report read` восстанавливают отчёт импорта
  в другом процессе. При загрузке GLB через `with_static_mesh_split`
  разбиение выполняется и при попадании в кэш. Чтобы выполнить его заранее,
  запустите пример `streamed_split` из `yuyib-profile-3d` с аргументами
  `--write scenes`. В новой папке появятся два файла Y3SP. Перенесите их
  в пустую папку `staged` и запустите тот же пример с `--read staged`.
  Для Lambert и PBR он проверит шесть частей, границы сцены и 512 пар
  лучевых запросов. Запуск без аргументов сравнивает кадры с исходным GLB.
- В том же PR `snapshot_residency --pressure` распределяет
  загрузку между двумя камерами при трёх местах в кэше и одном примитиве
  за кадр. За 32 перехода выполнены 24 отмены и 8 выгрузок. Для каждого режима
  33 контрольных изображения совпали с прямой отрисовкой для Lambert
  и PBR на Vulkan и DX12. Отдельно запустите `--zones` для смены зон
  и `--bench` для замеров. Выбор бюджета и включение вытеснения
  остаются за приложением.
- TAA/SMAA, GTAO, сборка 3D LUT для поставки и расширение кольцевых буферов.
  Инстансинг и запросы временных меток GPU проверяются в PR №18 и №19.
- Editor post-process knob persistence / HUD diagnostics polish.

Definition of Done (core): неизменённый GLB повторно не парсится (**done**);
изменение external buffer/image invalidates только зависимый cook entry
(**done**); shipping-without-importer + mesh-split + hot-reload UI → v2.0.

### M4 — Physics facade над mature backend

В базовом варианте M4.1–M4.13 `DynamicsOverlay3d` объединяет статическую
сетку, динамические тела и кинематического персонажа.
`CharacterController3d::step_on_triangle_mesh_with_platform` учитывает
уклон и перенос движущейся опорой. Запросы к `TriangleMesh3d` остаются
доступны независимо от контроллера Rapier.

**M4.13:** Rapier 2D facade (`RapierDynamicsWorld2d`, feature `physics-rapier2d`)
mirrors early 3D surface — fixed/dynamic box/ball/capsule, kinematic platforms,
triggers, collision groups, CCD, contacts, joints, `DynamicsFixedStepper2d`,
platformer + top-down configs; smoke `physics_rapier2d_smoke`.

Собственные static queries/BVH сохраняются. General-purpose rigid-body solver
не следует разрабатывать внутри Yuyib: dynamic bodies, broadphase, CCD, sleeping,
joints и determinism должны прийти через заменяемый mature backend adapter
(**Rapier #1**; Avian #2 later).

Для настройки физики в основном Editor ещё нужен интерфейс.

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

Для повторных переходов между этажами задайте размер кэша в чанках через
`TileQueryCache2d::retaining`. Обновите индекс методом `sync_active`, затем
вызовите `TileRapier2d::sync_indexed`. Если сетки совпадают и оба индекса
доступны, Rapier заменит только чанки с изменившейся маской. Устаревший
индекс и превышение лимита изменений оставляют прежние стены на месте.
Проверка из корня проекта

```sh
cargo test -p yuyib-game-2d --features rapier2d --lib rapier_tiles
```

В [PR №19](https://github.com/Anerson-Auf/yuyib/pull/19) включите `rapier`
в `yuyib-profile-3d` для управления через `RapierCharacter3d`. Контроллер
выполняет запросы к активному миру в `FixedUpdate`. Проверены уклоны,
ступени, потолок и перенос при одновременном смещении и вращении платформы
вокруг Y. За один тик поворачивайте опору меньше чем на пол-оборота.
Чтобы задать наклон, передайте центр и единичный кватернион в
`set_next_kinematic_transform` до шага мира. Капсула остаётся вертикальной.
Если уклон превысил допустимый, персонаж теряет опору. При блокировке
дуги или исчерпании лимита запросов позиция и опора сохраняются.

Для обмена импульсами с динамическими телами вызовите
`RapierCharacter3d::step_with_impulses` с изменяемым миром и настройками
`RapierImpulseConfig3d`. Обычный `step` пропускает динамические тела.
Пример ниже измеряет перемещение 256 капсул на вращающейся опоре
без наклона и с наклоном до 0,55 рад. Отдельная серия проверяет передачу
импульса в 256 парах из капсулы и куба. Каждая серия длится 60 тиков.

```sh
cargo run --release -p yuyib --no-default-features --features three-d,physics-rapier --example physics_3d_lowlevel -- --query-bench
```

На рёбрах и ступенях траектории контроллеров могут различаться.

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
и капсулы при разной частоте отрисовки. `TopDownPlayable2d::relocate`
проверяет место прибытия с учётом подвижных тел. При занятом выходе
персонаж остаётся на исходном этаже. Аудио и взаимодействия остаются
отдельными адаптерами.

Для восстановления мира после перезапуска есть две независимые проверки.

- В [PR №16](https://github.com/Anerson-Auf/yuyib/pull/16)
  `TileLevels2d::with_saves` хранит активный этаж, видимость и отличия
  от исходных карт. Запустите `save_levels_2d write` и `save_levels_2d read`
  с одним путём к новому файлу YTLV. Порядок регистрации этажей можно менять.
- В [PR №19](https://github.com/Anerson-Auf/yuyib/pull/19) пример
  `scene_state` восстанавливает в новом мире иерархию, трансформации, маски,
  флаги и видимость выбранных объектов по GUID. Лимит `SceneState3d`
  составляет 65 536 объектов и 16 МиБ на снимок. Файлами, ресурсами
  и состоянием симуляции управляет приложение.

## Ближайший порядок работ

1. M6. Завершить [ручную проверку](../site/src/guides/native-text-layout.md#windows-ui-automation)
   с системной IME и экранным диктором в окне `native_layers`.
   Автоматические проверки охватывают смену фокуса, поиск, перестановку
   и сохранение позиции по ключу при изменении размера окна.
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
   - F. [Уровни и компоновка карт](../site/src/guides/levels-2d.md).
     В `edit_levels_2d` кисть, прямоугольник, заливка и штамп меняют плитки
     и маску столкновений одной транзакцией с отменой и повтором для каждого
     этажа. Пример `dynamic_nav_2d` из PR №16 проверяет изменяемые препятствия.
   - G. Camera world bounds + zoom/pan/shake + cinematic + cuts (**done**:
     `CameraFollowRuntime2d`, `CameraDirector2d` / `CameraCut2d`).
   - H. InteractionPrompt2d (**done**: cursor/label/highlight from
     `WorldInteractionState`).
   - I. Tile region animation + TileNavGrid2d + gilrs adapter (**done**:
     Tiled `animation` → `TileRegionAnimation2d`; A* nav; feature `gamepad`).
   - J. [Остров с тремя маяками](../site/src/guides/beacons-2d.md).
     `TileFog2d` учитывает преграды и хранит разведанную область.
     `TileRoute2d` обходит поднятый мост. `beacons_2d --check` проходит
     уровень без окна. Тесты проверяют шесть порядков прохождения,
     смену цели, паузу и повторный старт. `advance_until` останавливает
     героя в точке срабатывания события при нескольких шагах за кадр.
     `YFOG` хранит память команды на этаже. `resume_where` восстанавливает
     очередь шагов и прогресс внутри клетки. Слот острова проверяется
     после перезапуска, повреждения файла и конфликта двух сессий.
     `preview_where` показывает стоимость и путь до подтверждения. Для
     разведки `find_nearest_where` находит ближайший край тумана за один
     ограниченный поиск. Игра следует точно по показанным стрелкам.
   - K. [Правки и поиск пути](../site/src/guides/map-edits-2d.md).
     `map_edits_2d` сверяет семь локальных обновлений с полным пересчётом.
     Оптимизированы упорядоченная кисть и поиск на малых картах.
     Отдельно измеряются транзакция, применение изменений и A*.
     С `--frames` измеряется время от правки до завершения работы GPU.
     Попиксельная сверка семи состояний карты вынесена за пределы замера.
   - L. [Управление с геймпада](../site/src/guides/beacons-2d.md#геймпад)
     и [звук](../site/src/guides/beacons-2d.md#звуки-острова) без 3D.
     `gamepad-2d` подключает контроллер, `UiPoll` разделяет опрос и
     прорисовку. Тесты проверяют повторы, потерю устройства и переключение
     между мышью, клавиатурой и контроллером. Пауза останавливает шаги
     и звуки мира, сохраняя отклик меню. Микшер проверяется в памяти.
   - M. [Свет и смена времени суток](../site/src/guides/beacons-2d.md#время-суток).
     `DaylightClock2d` и `DaylightCycle2d` задают время и освещение,
     `LightCone2d` ограничивает лучи маяков. `light_cones_2d --check`
     сверяет объём подготовки для разных углов и плотностей стен.
     `FogFade2d` согласует видимость с мини-картой, а
     [кадрирование маршрута](../site/src/guides/beacons-2d.md#обзор-маршрута)
     использует ту же камеру для указателя и клика при дробном DPI.
   - N. [Маршрут через несколько точек](../site/src/guides/beacons-2d.md#маршрут-через-несколько-точек).
     `TileRoute2d` распределяет бюджет поиска между участками и учитывает
     незаконченный шаг. В «Дальнем свете» можно добавить и убрать остановки
     с клавиатуры, мышью, через UI Automation или с геймпада. Снимок v2
     восстанавливает порядок целей, обычный путь сохраняется как v1.
  Rapier2D facade / `PlatformerController2d` / `Game2dProfile` smokes уже есть.

Базовые сценарии Deep 2D охватывают пункты A–N.
`LevelFlow2d::update_obstacles` обновляет расстояния до общей цели на всех
этажах. Локальные изменения затрагивают часть сетки. Если область велика,
возможен полный пересчёт в пределах заданного бюджета. При отказе прежние
препятствия и расстояния сохраняются. В `level_flow` можно отдельно измерить
стоимость локальных правок, закрытия прохода между этажами и его открытия.

[Диалоги из JSON](../site/src/guides/dialogue-assets.md) подключаются
через `dialogue-json`. Импортёр проверяет версию, условия и связи до
создания `DialogueGraph`. Пример `dialogue_asset` передаёт состояние
`DialogueSession` и `StoryFlags` в `dialogue_overlay_tree`, обновляет
`ApplicationUi::replace_tree` и проверяет действия. Сигналы `QuestBook`
проверяются отдельно. [Редактор графа](../site/src/guides/dialogue-board.md)
запускается как `dialogue_board`. В нём можно редактировать реплики и правила,
проверять выбор в отдельной сессии, отменять правки и экспортировать копию.
Дальше нужно связать редактор с проектными файлами и отладчиком заданий.

End-game / later (не в текущем HL-базисе): particles/FX, weapon attach sockets,
dash/attack timelines beyond simple once→idle, blend trees / crossfades.

### M6 — Application capability completion

| Возможность | Воспроизводимая проверка | Что ещё проверить |
| --- | --- | --- |
| [Компоненты](../site/src/guides/native-components.md) | `native_components_window` для вкладок и меню, `native_layers` для поиска, сортировки и изменения размера | Проход по полю, фильтрам и списку с диктором |
| [Ползунок](../site/src/guides/native-components.md#ползунок) | `beacons_2d` проверяет захват, отмену, колесо, клавиатуру и контроллер. `--probe` меняет время через Windows RangeValue и проверяет фокус | Проверить озвучивание времени на шкале в Narrator и NVDA |
| [Подсказки](../site/src/guides/native-tooltips.md) | `beacons_2d` проверяет заголовок и длину пути, открытие с клавиатуры, задержку наведения и размещение у края карты. `RedrawTimer` возвращает окно Windows в ожидание | Читаемость на разных мониторах при смене DPI |
| [Игровая панель](../site/src/guides/beacons-2d.md) | `beacons_2d --probe` вызывает мини-карту, маяк, мост, паузу и сохранение через Windows UI Automation. Отдельно проверяются мышь, дробный DPI и [байты обновлений на GPU](../site/src/guides/native-components.md#изображения-в-собственном-виджете) | Озвучивание клеток и игрового состояния с экранным диктором |
| [Игровые устройства](../site/src/guides/beacons-2d.md#геймпад) | Синтетический ввод проверяет выбор клетки, смену фокуса и переподключение. Отдельные шины мира и меню проверяются без вывода звука | На физическом контроллере пройти маршрут с отключением в пути, проверить положение источников в наушниках и звук меню на паузе |
| [Ввод текста](../site/src/guides/native-text-layout.md) | `native_text_input --headless` для графем и выделения, `native_ui_access --ime` для блокировки команд, [проверка глифов IME](../site/src/guides/native-components.md#поиск-с-ime) в `native_layers` | Кандидаты, подтверждение и отмена в системной IME |
| Доступность списка | В скрытом окне `native_ui_access` проверяет номер строки, общее число строк и активацию по ключу. `native_layers --probe` меняет запрос через UI Automation | Озвучивание текущей строки, её номера и состояния флажка после изменения размеров |
| Прокрутка и изображения | Вложенные области `ScrollView`, отсечение текста и прямоугольников, перенос ползунка, `ApplicationUi::extract_image_draw_list` | [Текстуры на GPU и инерция](https://github.com/Anerson-Auf/yuyib/pull/18) на разных DPI |

`ApplicationUi::from_components` применяет команды по порядку. Вторая
команда в кадре использует уже обновлённую раскладку. На списке из
100 000 записей тесты проверяют ограниченное число смонтированных
элементов, сохранение фокуса и откат при ошибке сборки. Обход всей
коллекции остаётся только при перестроении индекса данных.

В [PR №17](https://github.com/Anerson-Auf/yuyib/pull/17) примеры
`input_profile` и `keyboard_routing` проверяют сохранение раскладки и приоритеты
ввода. В `atlas_updates` сравниваются попиксельно кадры после полной
и частичной загрузки глифов. В `font_fallback` приложение передаёт два файла
шрифтов. Пример проверяет каретку, выделение и отрисовку текста с кириллицей
и ивритом. Для проверки каждого графического API используйте
`atlas_updates` с параметром `--fallback`. Остаются проверка физического
геймпада и работа системной IME. Флаг `windows-clipboard` у `yuyib-app`
включает поддержку системного буфера обмена. В интерактивном примере
`native_text_input` она включается аргументом `--windows-clipboard`.

В [PR №18](https://github.com/Anerson-Auf/yuyib/pull/18) пример `keyed_list`
сверяет порядок, координаты и фокус на 120 001 записи при прокрутке
и замене данных. Пример `spatial_mixer` проверяет слушателя, источники
и шины в памяти. Для приёмки остаётся вывод на устройство. У WebView
открыты передача фокуса, ввод, доступность и выбор API.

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
   В LDtk используется квадратная сетка. Пример `ldtk_atlases` собирает
   `atlas-floors.ypack` и открывает его во втором процессе без исходных
   файлов с `--no-default-features`. У `LdtkAtlasWorldPack` пределы
   составляют 64 карты, 64 уникальных PNG и 32 МиБ на пакет.
   Пример `stream_ldtk` читает этажи в фоне. Переход на заранее загруженный
   этаж не читает файл повторно. После выгрузки последнего этажа счётчик
   занятых байтов возвращается к нулю. Из корня проекта выполните

   ```sh
   cargo run -p yuyib-tiled --example ldtk_atlases -- build
   cargo run -p yuyib-tiled --no-default-features --example stream_ldtk
   ```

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
