# Editor capability coverage

Capability coverage отвечает на вопрос: «как пользователь обнаруживает и
использует каждую curated возможность Yuyib?». Наличие runtime type или example
само по себе не означает Editor coverage.

[Слои камер 2D и 3D](../site/src/guides/scene-views.md) расширяют
`yuyib.application`, `yuyib.game-lifecycle`, `yuyib.game-2d-scene` и
`yuyib.game-3d-scene`. Встроенный Editor сохраняет для них `Unavailable`.
Укладка видов и привязка камер задаются в коде. Пример `scene_views` читает
TMX без записи в документ Editor. Для изменения статуса нужны сохраняемая
схема, команды редактирования и проверка восстановления после Play.

> **Текущий implementation status (2026-08-02):** `AuthoringRegistry` и
> deterministic JSON manifest реализованы в `yuyib-authoring`; bootstrap в
> `yuyib-authoring-yuyib` отдаётся host-ом как `host.coverage`.
> **Visual (closed playable slice):** `Transform3d`, `LocalTransform3d`,
> `Parent3d`, `Model3d`, `DirectionalLight3d`, plus Interactable / Trigger
> (`yuyib.gameplay-interactions`) — Inspector + Play materialize/signals.
> `Parent3d`, `Model3d`, `DirectionalLight3d` — Inspector + materialize +
> viewport/Play evidence. **Asset (incremental):** `yuyib.gltf-import` /
> `yuyib.gltf-preview` — `GltfPreviewAdapter` over production `GltfSceneLoad`
> + settings mapping + non-destructive reimport + **Bounds/Collision/Normals/Tangents/UV** (Preview-only) + preview
> **cache key/invalidation** evidence + **mesh/material/animation clip selection**
> (inventory + Inspector select + playback; not full Asset DoD). **Coverage gate (incremental):**
> `validate_coverage_gate` + `AssetCoverageEvidence`; capability docs/source;
> Visual→schema (+ runtime source + fields, shell allowlist); system source;
> migration path `1→current`; import-settings→Asset surface;
> Apply Play⇒Visual only; canonical
> `CoverageManifest::to_pretty_json` + golden fixture in
> `yuyib-gltf-authoring`; GitHub Actions foundation CI в `.github/workflows/`.
> Этот policy-документ не второй source of truth — machine snapshot важнее.

## Допустимые статусы

| Статус | Обязательный contract |
|---|---|
| `Visual` | Inspector/palette control, commands, validation, persistence/materialization и preview при применимости |
| `Asset` | Versioned import settings, importer/cooker path, preview, diagnostics, cache/invalidation |
| `Runtime` | Управление/наблюдение в Play Mode; отсутствие persisted scene state объяснено |
| `CodeOnly` | Docs, diagnostics и source navigation доступны; visual abstraction сознательно отсутствует |
| `Unavailable` | Capability ещё не подключена; есть причина/ограничение и tracking milestone |

У одной capability может быть несколько surfaces, например component — `Visual`,
а связанный simulation system — `Runtime`. Machine record хранит surface entries
явно; одно строковое значение не должно скрывать частичную поддержку.

`Unavailable` лучше молчаливого отсутствия, но не закрывает coverage gate для
milestone, который требует capability. Публичная curated capability вообще без
record является hard CI error.

## Machine-readable registry

Source of truth — compile-time declarations authoring adapters, собранные в
`AuthoringRegistry`. `coverage_manifest()` уже выдаёт deterministic JSON для
Editor palette; CI artifact/diff и documentation generator должны потреблять
тот же snapshot. Целевой расширенный record:

```json
{
  "capability_id": "yuyib.transform3d",
  "owner": "yuyib-game-3d",
  "schema": { "id": "yuyib.transform3d", "version": 2 },
  "surfaces": [
    {
      "kind": "Visual",
      "entry": "inspector.transform3d",
      "preview": "viewport.transform3d",
      "docs": "docs/site/src/guides/3d-transforms.md"
    }
  ],
  "materializer": "yuyib.transform3d.materialize",
  "apply_play_whitelist": ["translation", "rotation", "scale"],
  "tests": ["transform3d_scene_round_trip", "transform3d_inspector_command"]
}
```

Exact serialization может измениться до реализации, но следующие поля
обязательны по смыслу:

- unique stable capability ID;
- owning crate/plugin и Cargo feature;
- surface status и Editor entry point;
- optional persisted schema ID/version/migrations;
- preview/materialization adapters;
- Apply Play whitelist или явное отсутствие;
- docs и source-navigation targets;
- verification/test evidence;
- для `Unavailable` — reason и target milestone.

Текущий registry уже делает hard error для duplicate IDs, dangling capability/
component references, пустых или противоречивых surfaces и preview adapter-а у
`Unavailable` capability. `validate_coverage_gate` дополнительно отклоняет:

- `Asset` без settings schema, preview adapter или diagnostics (**enforced**);
- `Visual` без `ComponentDescriptor` (shell: `yuyib.application`,
  `yuyib.game-lifecycle`) (**enforced**);
- Visual schema без runtime `SourceNavigation` или без Inspector fields (**enforced**);
- capability без documentation / source (**enforced**);
- registered system без `SourceNavigation` (**enforced**);
- migration gap `1 → current` для component / import-settings (**enforced**);
- import-settings schema на capability без Asset surface (**enforced**);
- `apply_play_changes` на non-Visual capability (**enforced**; Unavailable 2D
  schemas no longer advertise Apply Play).

Ещё не machine-gated (нет API или вне registry):

- `Visual` без command/validation mapping / materializer id;
- FS existence dangling docs/source;
- Editor-only dependency в shipping/headless Cargo graph.

Human-readable documentation и Editor palette генерируются из тех же records.
Ручная параллельная таблица не является source of truth.

## Текущий bootstrap baseline

Следующая таблица поясняет machine snapshot после реализации Editor foundation.
Изменять status следует только вместе с реальным adapter registration и tests,
не редактированием этой таблицы.

| Capability group | Runtime foundation | Initial Editor status | Требование первого slice |
|---|---|---|---|
| Project/Application/Game profile | Есть частично | `Unavailable` | Project creation/open и profile diagnostics |
| glTF source/import settings | Есть importer foundation | `Unavailable` | `Asset`: bounded import/reimport, settings, diagnostics |
| Image/texture assets | Есть decode/assets foundation | `Unavailable` | `Asset`: channels/color-space/size preview |
| Mesh/material/animation subresources | Есть 3D foundation | Asset Preview selection closed thin | Full Asset DoD (assign in scene / clip mixer UI) open |
| 3D transform/hierarchy | Есть ECS foundation | `Visual` | hierarchy, Inspector, gizmo, round-trip — **closed** |
| Camera/light/model instance | Есть частично | Model/Light `Visual`; Camera follow-up | Light transform/cone/Play — **closed** |
| Collision/bounds/normals/tangents/UV | Есть разные runtime paths | All five Preview overlays + animation clip inventory/select/playback closed thin | Full Asset DoD open |
| 3D PBR/render presets | Есть частично | partial Scene/Play PBR parity | Preview Asset route still open |
| Scene persistence/materialization | `.yscene` foundation | partial | GUID, schemas, opaque preservation — **closed** for TRS/Model/Light |
| Play Mode | Game lifecycle есть | process-isolated `yuyib-play` | Player motor + mesh physics + lights — **closed**; Apply Play TRS whitelist — **closed** |
| System/source navigation | ECS schedules есть | partial | Systems list + open `source.file` / runtime/authoring paths |
| Code workspace | Monaco + RA diagnostics/completion/hover/**signatureHelp**/definition/references/rename/code actions/executeCommand | partial (E1 enough) | Broader command surface beyond `rust-analyzer.*` |
| 2D authoring | Runtime foundation partial | `Unavailable` | Следующий slice после 3D Asset coverage |
| Custom low-level Rust/WGPU | Есть escape hatches | `CodeOnly` target | Docs/navigation, без фиктивного visual control |

`CodeOnly target` в последней строке означает design classification, а не
утверждение, что code-navigation UI уже реализован. До его появления operational
status остаётся `Unavailable` в machine report.

### Панель приложения и Windows

Три записи `CodeOnly` принадлежат `yuyib.app`. Код приложения задаёт модель
панели, обработку команд и доступ к системным службам. Эти параметры
не сохраняются в сцене и не участвуют в Apply Play.

| Запись | Код и руководство | Как включить |
|---|---|---|
| `yuyib.native-components` | [ApplicationUi](../../crates/yuyib-app/src/components.rs), [компоненты](../site/src/guides/native-components.md) | `ui` и `ApplicationUi::from_components` |
| `yuyib.windows-accessibility` | [WindowsTextAccess](../../crates/yuyib-app/src/text_input/windows.rs), [доступность](../site/src/guides/native-text-layout.md#windows-ui-automation) | `windows-accessibility` и один провайдер на окно |
| `yuyib.windows-clipboard` | [NativeTextInput](../../crates/yuyib-app/src/text_input/clipboard/windows.rs), [буфер обмена](../site/src/guides/native-text-layout.md#буфер-обмена) | `windows-clipboard` и `use_windows_clipboard()` на выбранном поле |

[Пример поиска](../../crates/yuyib-app/examples/native_layers.rs) показывает
все три пути. Тест `native_ui` в `yuyib` проверяет минимальную конфигурацию,
а `native_layers --probe` отправляет запросы через UI Automation в собственное
скрытое окно. Ошибки ввода возвращаются через `TextInputResponse`,
отклонённые действия провайдера доступны в `WindowsTextAccess::on_rejected`.

### Исследование карты и интерфейс 2D

В [«Дальнем свете»](../site/src/guides/beacons-2d.md) состояние принадлежит
игровой сессии. Пять записей `CodeOnly` ведут к коду и проверяемым примерам.
Они не меняют схему сохранённой сцены и список разрешений Apply Play.

| Запись | Владелец и код | Что проверить |
|---|---|---|
| `yuyib.tile-vision2d` | [yuyib.game-2d](../../crates/yuyib-game-2d/src/fog.rs) | Видимость за преградами и откат при превышении бюджета |
| `yuyib.tile-route2d` | [yuyib.profile-2d](../../crates/yuyib-profile-2d/src/tile_route.rs) | Обход поднятого моста без смены цели |
| `yuyib.minimap` | [yuyib.ui](../../crates/yuyib-ui/src/components/minimap.rs) | Выбор клетки, клавиатура и перетаскивание камеры |
| `yuyib.ui-images` | [yuyib.ui-render](../../crates/yuyib-ui-render/src/images/updates.rs) | Повторное использование текстуры и обновление изменённой области |
| `yuyib.sprite-atlas2d` | [yuyib.render-2d](../../crates/yuyib-render-2d/src/lib.rs) | Проверка размера RGBA8 и границ регионов на дробном масштабе |

Ошибки и счётчики доступны в `TileFogStats2d`, `TileRoutePlan2d`,
`UiPaintStats`, `UiImageError` и `TextureUploadError`. Размер, выравнивание
и сокращение текста входят в `yuyib.native-components`. Метки маяков и
положение камеры собирает [пример](../../crates/yuyib/examples/beacons_2d.rs).

### Диалоги из JSON

В реестре `yuyib.dialogue-json` имеет статус `CodeOnly`.
Включите `dialogue-json` в `yuyib` или `yuyib-gameplay`. Пункт ведёт
к [импортёру](../../crates/yuyib-gameplay/src/dialogue/json.rs) и
[руководству](../site/src/guides/dialogue-assets.md). Владелец `yuyib.gameplay`.

Файл `.ydialogue` версии 1 передаёт реплики и условия. Данные не входят
в сцену. За состояние сеанса, книгу заданий и клавиатурные команды
отвечает приложение. В Inspector пока нет графа узлов или импорта
через окно Preview. Перенос изменений через Apply Play не предусмотрен.

`dialogue_asset` проверяет видимые кнопки и переходы без открытия окна.
Шаг Windows CI «Check dialogue imports and Native UI actions» запускает
пример с файлом и тесты `yuyib-authoring-yuyib` и `yuyib-gameplay`.

## Definition of coverage

### Visual

Capability закрыта как `Visual`, только если:

- control обнаруживается через palette/Inspector;
- add/edit/remove идут через atomic commands;
- invalid value не попадает silently в document/runtime;
- persisted data проходит save/load/save и migrations;
- materialization изменяет реальный runtime component;
- unknown/newer records не теряются;
- docs, diagnostics и source navigation доступны.

### Asset

Capability закрыта как `Asset`, только если:

- asset имеет GUID, отдельный от content hash/path;
- import settings имеют stable schema/version/migrations;
- preview использует production importer/cooker/renderer, не duplicate decoder;
- load/reimport cancellable, bounded и показывает progress;
- dependencies, cache, invalidation и RAM/VRAM budgets наблюдаемы;
- import failure non-destructive;
- subresources/materials/clips и overlays доступны там, где применимо.

### Runtime

Capability закрыта как `Runtime`, только если Play runner позволяет наблюдать или
управлять ею через documented protocol, runner crash изолирован, а transient
state не возвращается в authored scene автоматически.

### CodeOnly

`CodeOnly` не означает «спрятано в wiki». Нужны:

- searchable palette/docs entry;
- open owning crate/plugin/bootstrap;
- component/system read/write navigation, если применимо;
- template или minimal example;
- scoped check action и diagnostics.

## Review policy

PR/change, добавляющий curated capability, должен включать machine record в том
же increment. Review проверяет не только наличие статуса, но и полноту evidence:
hard-coded empty Inspector не является `Visual`, а alternate decoder не является
`Asset` preview.

Coverage regression допустим только как явное breaking change с migration или
tracking issue. Удаление adapter-а без сохранения persisted schema reader/opaque
path запрещено.

После первого vertical slice generated summary должен как минимум показывать:

- общее число curated capabilities;
- counts по пяти статусам и surfaces;
- missing/duplicate/invalid records;
- schema versions и migration gaps;
- capabilities без preview/materializer/tests/docs;
- изменения относительно базовой revision.
