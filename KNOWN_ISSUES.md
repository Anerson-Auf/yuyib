# Known issues

Здесь собраны открытые дефекты и ограничения, заметные пользователю.
Для выбора сборки используйте [таблицу features](docs/site/src/reference/features.md),
для численных лимитов и поведения при превышении —
[справочник SDK](docs/site/src/reference/limits-and-compatibility.md).
Планы развития находятся в [roadmap](docs/architecture/ROADMAP.md).

## Платформа и API

- Поддерживается только **Windows**. Другие ОС не являются verified targets.
- Public API помечен как **Experimental**: breaking changes возможны до первого
  stable minor.

## Renderer / 3D

- Device-loss recovery и полный rebuild GPU resources не реализованы.
- [Instancing Lambert/PBR](docs/site/src/reference/limits-and-compatibility.md#current-3d-limits)
  объединяет совместимые соседние примитивы. Полупрозрачные материалы
  сортируются по центрам примитивов. На пересечениях возможны артефакты.
- Для скелетных теней нужна поза той же модели. Активные морфы в
  `draw_snapshot_with_skins` не поддерживаются. Карту направленных теней
  следующая камера перезаписывает.
- GPU timestamps зависят от адаптера. Полная цепочка mipmaps для RGBA8
  не распространяется автоматически на сжатые форматы и HDR.
- TAA, SMAA и GTAO остаются в планах.

## Physics

- [Rapier 2D и 3D](docs/site/src/reference/limits-and-compatibility.md#physics-limits)
  подключаются отдельно. Синхронизацией ECS с динамическим миром управляет приложение.
- [Кинематический контроллер тайлов](docs/site/src/guides/tilemap-kinematic-physics.md)
  отклоняет движение из начального пересечения. Без `TileQueryCache2d` в бюджет
  попадают все твёрдые клетки карты.

## Networking

- [Клиент, сервер и ECS](docs/site/src/reference/limits-and-compatibility.md#networking-limits)
  передают события по TCP. Репликацию, проверку прав, аутентификацию
  и защиту соединения обеспечивает приложение.

## Editor

- Full Asset DoD для glTF preview не закрыт (timeline / crossfade / scene
  assignment). Preview overlays (Bounds/Collision/Normals/Tangents/UV) и
  mesh/material/animation clip selection — closed thin.
- LSP: diagnostics / completion / hover / **signature help** / definition /
  references / rename / code actions / allowlisted `executeCommand`
  (`rust-analyzer.*` only); broader command surface open.
- Apply Play Mode Changes closed for Transform3d + LocalTransform3d whitelist.
- Coverage gate: Asset evidence, Visual→schema (+ runtime source/fields),
  capability docs/source, system source, migration `1→current`,
  import-settings→Asset, Apply Play⇒Visual — enforced in scoped tests +
  foundation Actions. Still open outside registry: materializer/command maps,
  FS dangling paths, Cargo editor-dep lint.
- Component field mutation без typed adapter: host `read_only` + Inspector tip.

## Native UI / WebView

- У [виртуального списка](docs/site/src/guides/native-components.md#поиск-по-слоям-в-windows)
  в Windows UI Automation доступны видимые строки и полная длина.
  На снимок окна действует [лимит в 256 видимых элементов](docs/site/src/reference/limits-and-compatibility.md#нативные-компоненты-и-windows).
- В [ручной проверке ввода](docs/site/src/guides/native-text-layout.md#windows-ui-automation)
  остаются системная IME и экранный диктор. В скрытом окне события
  композиции воспроизводятся программно.
- Проверка инерции прокрутки и отрисовки текстур при разных DPI
  остаётся в [плане M6](docs/architecture/ROADMAP.md#m6--application-capability-completion).
- WebView — native overlay, не GPU texture; composition hosting не в scope.

## Assets / cook

- Third-party `.glb` / `.gltf` / `.yasset` не хранятся в Git (локальные
  fixtures в `for_tests/` и `editor_tests/*/assets/`).
- [Режим без исходных импортёров карт](docs/site/src/reference/features.md#сцены-и-карты)
  доступен через `two-d-runtime` и `cooked-world` при отключённых defaults.
  `two-d` или `world-bundle` в графе зависимостей включают их снова.
  Единого переключателя для всех форматов ресурсов нет.
- Hot-reload UI / file watchers и полный reverse dependency graph — частично /
  deferred.
- Source 2 — research only.

## Документация

- Локальная копия `docs/site/book/` обновляется при
  [полной сборке](docs/site/src/wiki/documentation-contract.md). Проверка
  `docs --check` оставляет прежний сайт на месте. Для перехода из книги
  к файлам репозитория требуется доступ к GitHub.

## Как сообщать

При issue указывайте: OS/GPU, example или scene, ожидаемое vs фактическое
поведение, минимальный repro и версию workspace (`0.1.0`).
