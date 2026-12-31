# Changelog

Формат близок к [Keep a Changelog](https://keepachangelog.com/).
Проект на стадии Experimental: breaking changes допустимы до первого stable
minor. Подробный статус milestones — в
[`docs/architecture/ROADMAP.md`](docs/architecture/ROADMAP.md).

## [Unreleased]

### Added

- [Поиск по 100 000 слоёв в Windows](docs/site/src/guides/native-components.md#поиск-по-слоям-в-windows)
  с общей навигацией между полем и списком. В `yuyib` доступны
  `ApplicationUi::from_components` и отдельные features
  `windows-accessibility` и `windows-clipboard`.
- [Yuyib Maps](tools/maps/README.md) для редактирования карт TMX, проверки, сравнения версий и подготовки ZIP. Совместимость проверяется через `yuyib-tiled`.
- Корневые GitHub-материалы: `README`, `CONTRIBUTING`, `KNOWN_ISSUES`, dual
  license (`LICENSE-MIT` / `LICENSE-APACHE`).
- Документация Editor status (`docs/editor/ENGINE_HANDOFF.md`) приведена к
  публичному maintainer-формату.

### Changed

- Сборка `yuyib` с одним `ui` больше не требует рендерер 3D и импорт glTF.
  При прямом использовании `yuyib-input` с отключёнными default features
  для методов `camera()` [включите `render-3d`](docs/site/src/reference/features.md#компоненты-без-3d-сцены).
- Синхронизированы публичные статусы wiki (IBL / shadows / post-process /
  cook) с закрытыми M1–M3 milestones.
- Сжаты session-notes в roadmap; убраны agent-handoff формулировки из
  editor/wiki docs.

### Fixed

- Движение персонажа и направление камеры следования сохраняются при
  больших координатах контроллера обзора.
- Окно WGPU можно закрыть до первой отрисовки. После восстановления окна
  текстовое поле пересоздаёт ресурсы при смене устройства или формата кадра.

## [0.1.0] — 2026-08-02

### Added

- Foundation runtime: Application / Game, ECS facade, WGPU render graph.
- 2D sprites / atlas / tilemap foundation.
- 3D glTF import, PBR usable MVP (IBL, shadows, bloom, FXAA, SSAO, grade).
- Cook cache для glTF imported assets.
- Editor foundation: project/scene, hierarchy, Inspector, gizmo, Play runner.
- Optional Native UI, WebView2, audio, networking, Source 1 VMF slice.
