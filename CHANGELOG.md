# Changelog

Формат близок к [Keep a Changelog](https://keepachangelog.com/).
Проект на стадии Experimental: breaking changes допустимы до первого stable
minor. Подробный статус milestones — в
[`docs/architecture/ROADMAP.md`](docs/architecture/ROADMAP.md).

## [Unreleased]

### Added

- [Многострочные подсказки](docs/site/src/guides/native-tooltips.md#список-с-отдельной-строкой-для-каждой-остановки).
  `ApplicationUi::render_with_tooltip_lines` выводит до восьми строк.
  На узком экране каждая остановка сохраняет своё время прибытия.
- [Остановки на маршруте](docs/site/src/guides/beacons-2d.md#маршрут-через-несколько-точек).
  В «Дальнем свете» можно указать до четырёх точек и восстановить их
  после загрузки на середине шага. В `TileRoute2d` до 16 целей используют
  один бюджет поиска. Предпросмотр учитывает все участки и текущую позицию.
- [Время суток и направленный свет](docs/site/src/guides/render-2d-visibility.md#время-суток-и-направленный-свет).
  В «Дальнем свете» фонарь освещает тропу, маяки светят сквозь просветы
  между деревьями. `LightCone2d` и `DaylightClock2d` доступны другим играм.
  Размер маски освещения зависит от числа видимых источников.
- [Обзор маршрута](docs/site/src/guides/beacons-2d.md#обзор-маршрута)
  через `MapCamera2d::frame_points`, указатель за краем экрана и оценка
  времени прибытия. `FogFade2d` плавно меняет яркость разведанных клеток.
- [Ползунок Native UI](docs/site/src/guides/native-components.md#ползунок)
  с захватом мыши, поддержкой колеса, клавиатуры, геймпада и команды
  RangeValue в Windows UI Automation. После обновления интерфейса
  `ApplicationUi::refresh_hover` повторно проверяет неподвижный курсор.
- [Контроллер в 2D](docs/site/src/guides/input-character-quests.md#геймпад-в-2d-и-ui)
  через `gamepad-2d`, `GamepadNavigation2d` и `ApplicationUiLayer::poll_input`.
  В `beacons_2d` геймпад управляет картой и меню, подсказки меняются
  при переключении между контроллером, мышью и клавиатурой.
- [Пауза звуковой шины](docs/site/src/guides/audio.md#пауза-игрового-мира)
  через `set_bus_paused`. С флагом `--sound` в игре слышны шаги,
  мост, маяки и щелчки кнопок. На паузе работает только звук меню.
- [Разведка и предпросмотр пути](docs/site/src/guides/beacons-2d.md#как-выбрать-путь-заранее).
  `find_nearest_where` ищет ближайшую доступную цель, `preview_where`
  сохраняет движение при сравнении маршрутов. Подсказка показывает
  название клетки и число шагов на отдельных строках.
- `ApplicationUiLayer` для игрового HUD, доступные подписи действий и
  пассивная строка состояния. `beacons_2d --probe` проверяет управление
  игрой через Windows UI Automation в скрытом окне.
- `map_edits_2d --frames` измеряет семь правок до завершения работы
  GPU и сверяет все пиксели карты после каждой операции.
- [«Дальний свет»](docs/site/src/guides/beacons-2d.md), игра без внешних
  карт. `TileFog2d` запоминает открытые области, `TileRoute2d` ведёт героя
  по ним, `Minimap` различает выбор цели и перемещение камеры.
- Сохранение разведки в `YFOG`, восстановление пути через
  `TileRoute2d::resume_where` и [снимок экспедиции](docs/site/src/guides/beacons-2d.md#как-продолжить-экспедицию)
  между шагами. В `beacons_2d` доступны `F5`, `F9` и необязательный файл `--slot`.
- [Всплывающие подсказки](docs/site/src/guides/native-tooltips.md)
  для мыши и клавиатуры. `RedrawTimer` пробуждает окно один раз.
  `NativeUiTooltip` использует шрифт HUD и оставляет ввод под подсказкой.
- [Сценарий правок карты](docs/site/src/guides/map-edits-2d.md) с проверкой
  Undo, Redo и навигации. Прямоугольная кисть обходит карту построчно,
  а A* на небольших картах выделяет индекс страницами.
- [Подписи и изображения в Native UI](docs/site/src/guides/native-components.md#подписи-и-состояния-кнопок)
  с выравниванием, многоточием, состояниями нажатия и частичной загрузкой
  RGBA8. Для правок в разных частях одной карты `patch_pixels_rgba8`
  обновляет несколько участков одним пакетом. При ручной компоновке
  слоёв доступны `ApplicationUi::change_scale`
  и `discard_pointer_input`.
- `SpriteRenderer::upload_pixels_for_frame` принимает RGBA8 из памяти.
  `Application::renderer_options` позволяет запросить формат поверхности
  до создания графических конвейеров.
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

- `Game2dProfile::step_animations` теперь обновляет и анимированные регионы
  карт. Уберите повторный `step_tile_map_animations_2d` в том же кадре.
- Исчерпывающий `match` по `UiImageError` должен учитывать новый вариант
  `InvalidRegion` для неверных границ обновления.
- Сборка `yuyib` с одним `ui` больше не требует рендерер 3D и импорт glTF.
  При прямом использовании `yuyib-input` с отключёнными default features
  для методов `camera()` [включите `render-3d`](docs/site/src/reference/features.md#компоненты-без-3d-сцены).
- Синхронизированы публичные статусы wiki (IBL / shadows / post-process /
  cook) с закрытыми M1–M3 milestones.
- Сжаты session-notes в roadmap; убраны agent-handoff формулировки из
  editor/wiki docs.

### Fixed

- При повторном выборе цели герой продолжает начатый шаг. Счётчик
  времени исключает остаток кадра после прибытия. При сворачивании
  окна до нулевой площади активный маршрут ставится на паузу.
- После переключения с мыши на геймпад исчезает подсветка прежней
  клетки. Отложенное подтверждение не нажимает другую кнопку.
- Вложенный список больше не наследует инерцию заменённого содержимого.
  Даже дробный импульс трекпада останавливает инерцию колеса.
- При обновлении девяти участков изображения выбирается самая дешёвая
  пара для объединения. Если renderer пропустил всю историю изменений,
  он может использовать прежнюю текстуру для полной загрузки.
- `TileRoute2d::advance_until` позволяет остановить движение по событию
  внутри кадра. Герой больше не проходит мимо последнего маяка, когда
  за один кадр выполняется несколько шагов.
- На границах спрайтов при дробном масштабе исключена выборка соседних
  текселей базового уровня атласа. Обработка больших интервалов
  `TileRegionAnimation2d` ограничена одним циклом анимации.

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
