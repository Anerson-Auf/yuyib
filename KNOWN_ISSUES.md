# Known issues

Актуально на 2026-08-02. Список фиксирует публично заметные ограничения и
открытые дефекты foundation. Детальный roadmap — в
[`docs/architecture/ROADMAP.md`](docs/architecture/ROADMAP.md).

## Платформа и API

- Поддерживается только **Windows**. Другие ОС не являются verified targets.
- Public API помечен как **Experimental**: breaking changes возможны до первого
  stable minor.

## Renderer / 3D

- Device-loss recovery и полный rebuild GPU resources не реализованы.
- Shadow cascades (CSM): API на 2 cascade есть, playable path использует
  одну cascade; validated multi-cascade и skinned casters — открыты.
- TAA / SMAA, GTAO, cooked 3D LUT, true GPU mesh instancing и GPU timestamp
  queries отложены (см. M2 remainder / v2.0 в roadmap).
- Array-texture / compressed / HDR mip paths и sampler dedupe — частично.

## Physics

- General-purpose dynamic rigid-body solver отсутствует. Сейчас: static mesh /
  BVH queries и kinematic character. Mature backend facade — milestone **M4**.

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
- Shipping без source importers (cooked-only feature) — post-core.
- Hot-reload UI / file watchers и полный reverse dependency graph — частично /
  deferred.
- Source 2 — research only.

## Документация

- Собранный `docs/site/book/` может отставать от `docs/site/src` до явной
  пересборки wiki.
- Отдельные wiki-страницы ещё синхронизируются с закрытыми M2 capabilities
  (проверяйте ROADMAP и этот файл при сомнении).

## Как сообщать

При issue указывайте: OS/GPU, example или scene, ожидаемое vs фактическое
поведение, минимальный repro и версию workspace (`0.1.0`).
