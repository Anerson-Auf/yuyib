# Ограничения и совместимость

> **Статус:** Current compatibility contract  
> **Verified desktop platform:** Windows

Здесь собраны ограничения SDK 0.1.0, включая изменения Unreleased.
Жёсткие пределы проверяет API. Значения по умолчанию можно переопределить
через указанные параметры. Ограничения GPU зависят от адаптера. Наличие
API в [Rustdoc](api-reference.md) не гарантирует его доступность в каждой
[конфигурации](features.md).

## Compatibility matrix

| Возможность | Windows | Статус |
|---|---:|---|
| Runtime foundation | Да | Experimental |
| Bounded CPU/background task pool | Да | Experimental |
| Native window / WGPU surface | Да | Experimental |
| High-level application loop | Да | Experimental |
| In-memory typed asset handles | Да | Experimental |
| Typed importer plugin registry | Да | Experimental |
| WAV/MP3/Vorbis/FLAC default-device playback | Да | Experimental |
| [TCP/JSON, NetClient, NetServer и события ECS](#networking-limits) | Да | Experimental |
| PNG/JPEG/WebP decode with budgets | Да | Experimental |
| [2D, TileQueryCache2d и пакеты карт без импортёров](#текущие-2d-limits) | Да | Experimental |
| Instanced GPU sprite renderer | Да | Experimental |
| Gameplay actions/interactions/triggers | Да | Experimental |
| [Статические запросы и опциональные адаптеры Rapier 2D/3D](#physics-limits) | Да | Experimental |
| Unlit 3D mesh renderer | Да | Experimental |
| Shader program configuration | Да | Experimental |
| Static glTF/GLB import | Да | Experimental |
| Textured unlit 3D mesh path | Да | Experimental |
| Lambert directional lighting | Да | Experimental |
| Safe model texture URI resolver | Да | Experimental |
| glTF scene/local-TRS/affine-matrix metadata import | Да | Experimental |
| 3D sphere raycast/overlap queries | Да | Experimental |
| glTF scene-to-ECS adapter | Да | Experimental |
| Semantic `game.use` sphere-raycast adapter | Да | Experimental |
| Semantic 2D pointer/touch AABB adapter | Да | Experimental |
| Winit keyboard semantic-action adapter | Да | Experimental |
| Fixed-step prototype 3D character motor | Да | Experimental |
| Event-driven quest counters and snapshots | Да | Experimental |
| Source 1 VMF reader and convex brush compiler | Да | Experimental |
| Source 1 BSP, VMT и VTF 7.0–7.5, статический мир и StudioModel | Да | Experimental |
| [Native UI](../guides/native-ui.md), компоненты, списки и ввод текста | Да | Experimental |
| [UI Automation и буфер обмена](../guides/native-text-layout.md) | Да | Experimental, отдельные features |
| Windows WebView2 local typed-bridge overlay | Да | Experimental |
| PBR с параметрами материала и прямым светом | Да | Experimental |
| glTF metallic/roughness textures and tangent-space normal maps | Да | Experimental |
| PBR image-based lighting (SH diffuse + GGX specular / skybox) | Да | Experimental |
| [Направленные тени PBR, один или два каскада, включая skinned casters](#current-3d-limits) | Да | Experimental |
| GPU instancing Lambert и PBR | Да | Experimental |
| HDR bloom / FXAA / SSAO / color grading / 3D LUT | Да | Experimental |
| PBR alpha-mask cutouts | Да | Experimental |
| glTF cook cache (imported-asset + external fingerprints) | Да | Experimental |
| Source 2 maps | Исследование | Research |

## Гарантии

Windows-first означает, что другие ОС не являются implicit supported targets. Platform-neutral API shape не равен verified platform support.

## Текущие renderer limits

`RenderStatus` должен быть обработан host'ом: minimized window, timeout и
occlusion не являются fatal errors. При `SurfaceLost` renderer автоматически
пересоздаёт surface и возвращает `SurfaceRecreated`; `SurfaceLost` наружу
возвращается только если это восстановление не удалось. Device-loss recovery и
автоматический rebuild GPU resources пока не реализованы. Renderer владеет
acquire/submit/present; custom passes работают в scoped `RenderFrame` и не
должны создавать второй surface lifecycle. Текущее состояние доступно через
`Renderer::state`.

`RenderFrame::with_viewport` ограничивает draw физическим sub-rectangle через
одинаковые WGPU viewport/scissor и передаёт его размеры 2D/3D camera path через
`RenderFrame::draw_size`. Rectangle обязан быть ненулевым и полностью лежать
внутри presentation surface; Editor/docked host отвечает за DPI conversion и
input coordinates до входа в scoped frame.

Оконный рендерер настраивает поверхность и создаёт буфер глубины при
первой отрисовке с ненулевым размером. До неё окно можно изменить,
свернуть и закрыть. При смене устройства или формата кадра нативное
поле ввода заново создаёт ресурсы отрисовки.

По умолчанию замеры выключены. `GpuTimingMode` зависит от поддержки timestamps устройством. Проверяйте
`GpuTimingStatus`. Для замеров выделено четыре слота, в режиме измерения
проходов учитываются первые 16 callbacks графа. `CookedColorLut` допускает
ребро от 2 до 64, на кадр возможны до четырёх переопределений LUT по видам.
При ошибке `ColorLutError` уменьшите размер или число отдельных настроек.

## Нативные компоненты и Windows

В [панели приложения](../guides/native-components.md#панель-в-application)
каждая запись списка получает постоянный уникальный `WidgetId`.
Сохраняйте `ListKeys` между кадрами и обновляйте индекс после изменения
состава или порядка данных. Полностью обрезанные строки запаса не
попадают в обход Tab и снимок именованного списка.

| В [Windows UI Automation](../guides/native-text-layout.md#windows-ui-automation) | Предел на окно |
|---|---|
| Поля текста | 8 |
| Узлы дерева панели, включая контейнеры и запасные строки | 4 096 |
| Видимые узлы, включая именованный список, его строки, кнопки, ползунки и сообщения состояния | 256 |
| Подпись элемента | 256 байт UTF-8, непустая после `trim`, без NUL |
| Очередь действий провайдера | 16 |

Пределы панели применяются при подключении элементов к провайдеру.
Переполнение дерева возвращает `TreeLimit` или `TooManyWidgets`,
переполнение снимка — `ControlLimit`. Неверная подпись даёт
`InvalidLabel` с идентификатором. Список передаёт полную длину и позиции
видимых записей. Удалённая строка не принимает запоздалые команды.
Во время композиции IME провайдер блокирует команды панели. Скрытые
проверки воспроизводят события ввода программно. Проверка системной IME
и экранного диктора требует видимого окна.

## Task pool limits

`TaskPool` имеет fixed worker count и bounded submission queue. `shutdown` и
`Drop` закрывают submission, дренируют принятые jobs и блокируются до их
завершения; forced cancellation/preemption нет, поэтому never-returning job
может навсегда остановить shutdown. Это CPU pool, не async runtime, timer или
network executor. См. [Tasks guide](../guides/tasks.md).

## Текущие image limits

Image decoder принимает только разрешённые `PNG`, `JPEG` и `WebP` форматы и
применяет `DecodePolicy` до выдачи decoded RGBA data. Пользователь должен
выбирать budgets для своего trust boundary: asset из bundled game и file,
выбранный пользователем или полученный из network, имеют разные threat models.
Превышение budget — normal structured error, а не повод делать unbounded
allocation.

## Текущие audio limits

`AudioLoadLimits` ограничивает объём исходных данных. Для внешних
файлов отдельно ограничивайте длительность и стоимость декодирования.
`AudioEngine` открывает устройство по умолчанию, а `AudioMixer::headless`
работает в памяти. Оба пути используют один [контракт шин и паузы](../guides/audio.md#пауза-игрового-мира).

| Параметр | По умолчанию | Верхняя граница |
| --- | ---: | ---: |
| Шины сверх `MASTER_BUS` | 16 | 64 |
| Голоса, включая приостановленные | 64 | 256 |
| Кадры одного источника | 480 000 | 4 194 304 |
| Кадры всех активных источников | 4 194 304 | 16 777 216 |

Частота составляет от 8 000 до 192 000 Гц. Один вызов
`MixerOutput::render_into` обрабатывает до 4 096 стереокадров.
Каждый голос расходует бюджет полной длины источника, даже если
несколько голосов читают один `PreparedAudio`.

## Текущие 2D limits

`SpriteSheet::from_grid` требует равномерной сетки без остатка. Для атласа
с отступами задайте `TextureRegion` явно. `SpriteRenderer` принимает одну
текстуру или массив совместимых слоёв. Число слоёв ограничено меньшим из
`MAX_SPRITE_ARRAY_LAYERS` (256) и лимита устройства. Разделите неподходящие
изображения на несколько групп.

[Кэш тайлов](../guides/tilemap-kinematic-physics.md#индекс-для-большой-карты)
хранит маски занятости по 32 × 32 клетки. `TileCacheLimits2d` по умолчанию
допускает 16 777 216 клеток и 65 536 блоков на карту, до 16 384 блоков
на запрос. Учитываются и пустые блоки. Ошибка `TileCacheError2d` при
превышении бюджета требует сузить область, разделить карту или изменить
лимит. Число найденных коллайдеров ограничивается отдельно.

### Поставка готовых карт

При `default-features = false` флаг `two-d-runtime` открывает YPACK
без импортёров Tiled и LDtk. Для связанного мира используйте `cooked-world`.
[ZIP с этажами](../guides/levels-2d.md#запуск-2d-сцены-из-zip) допускает
до 8 карт и 256 переходов, до 96 МиБ и только метод Store. Подготовьте
архив заранее и проверяйте результат загрузки до смены мира.
`two-d` и `world-bundle` включают исходные импортёры. Это разделение
касается карт 2D, а не всего пути загрузки glTF или изображений.

### Видимость и маршруты

В [примере с маяками](../guides/beacons-2d.md) используются следующие
ограничения API из Unreleased.

| API | Значение по умолчанию | При превышении |
| --- | --- | --- |
| `TileFogLimits2d::max_cells` | 16 777 216 клеток на карту видимости | Конструктор вернёт ошибку. Разделите карту на этажи или задайте бюджет до выделения памяти |
| `TileFog2d::save_exploration`, `restore_exploration` | Лимит в байтах задаёт вызывающий код. `YFOG` v1 занимает `24 + 8 × ceil(клеток / 64)` байт | `TileFogSaveError2d` сохраняет старую карту, видимость и изменения. Проверяйте версию этажа отдельно |
| `max_sources`, `max_visits` | 64 наблюдателя и 1 048 576 посещений за обновление | Сохраняются предыдущие видимость, статистика и список изменений. Уменьшите радиус или увеличьте допустимую работу |
| `TileRouteConfig2d::max_nodes` | 8192 извлечения из очереди A* на весь запрос, включая все участки | `BudgetExhausted`. При новом запросе сохраняется прежний путь. При невозможности обойти уже возникшую преграду перемещение прекращается |
| `TileRoute2d::MAX_WAYPOINTS` | От 1 до 16 целей с финишем до объединения повторов. В [игре с маяками](../guides/beacons-2d.md#маршрут-через-несколько-точек) — до 4 | `preview_via_where` и `move_via_where` отклонят запрос с ошибкой `Outside`. Старый маршрут продолжит действовать |
| `TileNavGrid2d::find_nearest_where` | `max_nodes` извлечений BFS, до четырёх соседей на клетку. Проверка цели включает старт | `BudgetExhausted` без частичного маршрута. Старт вне карты даёт `TileNavError2d::OutOfBounds` |
| `TileRoute2d::preview_where` | Бюджет текущего маршрута. Снимок хранит только будущие клетки | Изменения сетки и шага не обновляют старый снимок |
| `TileRoute2d::resume_where` | Не более `max_nodes` будущих клеток. Время на ребре меньше `step`, в покое равно нулю | `TileRouteResumeError2d` оставляет текущий путь и долю шага без изменений |
| `step`, `max_steps` | 160 мс и 4 шага за обновление | Оба параметра должны быть положительными. Излишек времени попадёт в `TileRouteUpdate2d::dropped` |

На сетках до 16 384 клеток при площади не больше `4 × max_nodes` A*
использует до 256 страниц по 512 байт для стоимостей и предшественников.
Страница создаётся при первом принятом узле. Для больших карт и малых
бюджетов остаётся разреженный индекс. Отдельно учитывайте очередь и путь.
См. [проверку на карте с двумя проходами](../guides/map-edits-2d.md).

Посещения включают пересечения полей зрения, повторные проверки осей
и клетки за круговой границей. Число видимых клеток учитывает каждую
только один раз. Для видимости используются три битовых массива и списки
активных слов и изменений. Память списков зависит от охвата поля зрения.
Путь рассчитан на точечный объект в сетке с четырьмя соседями на одном
этаже. Для персонажа с габаритами подготовьте соответствующую маску
проходимости или используйте физический контроллер.

Для [частичных правок изображений](../guides/native-components.md#изображения-в-собственном-виджете)
хранятся границы 16 последних обновлений на источник. Более старый
кэш потребует полной загрузки. Объединяйте изменения в одном вызове
`patch_pixels_rgba8`. Каждый вызов, изменивший пиксели, занимает одно
место в истории. Частичное обновление одной текстуры использует до восьми
записей в очередь GPU. Объём данных ограничен размером прямоугольника,
охватывающего все правки. Лимиты `UiImageLimits::max_uploads_per_frame`
и `max_upload_bytes_per_frame` по умолчанию равны 64 публикациям
изображений и 16 МиБ на кадр. Если изображение больше, увеличьте
бюджет первой загрузки или разбейте карту на части.

## Gameplay limits

`gameplay` поставляет semantic metadata/events, quests и interaction queries,
но не общую input-device поддержку, save serialization/migrations или
networking. `InteractionRequested` следует валидировать authority system; не
трактуйте request как совершившийся domain event. `QuestSignal` следует
выпускать только из confirmed domain outcome. 2D pointer/touch adapter scans
all AABB colliders, selects one top layer/entity-ID hit (including boundary),
and does not perform projection, broad-phase, UI routing or click-through;
full policy is in [2D pointer interaction](../guides/interaction-2d.md).

## Networking limits

| Уровень | Контракт и значения по умолчанию |
|---|---|
| `FrameCodec` | `FrameLimits` ограничивает тело после префикса длины до 1 МиБ, имя типа до 256 байт. Увеличивайте согласованные лимиты на обеих сторонах или дробите данные. Длина проверяется до выделения тела |
| `TcpConnection`, `JsonConnection` | Приложение вызывает async I/O и задаёт deadlines. Чистый EOF и незавершённый кадр различаются |
| `NetClient`, `NetServer` | Фоновые задачи Tokio и ограниченные очереди. `ClientConfig` и `ServerConfig` по умолчанию задают heartbeat через 4 с и timeout 8 с. Клиенту доступны 5 повторных попыток с интервалом 2 с |
| `MessageRouter`, `NetworkClient`, `NetworkServer` | Маршрутизация JSON и передача событий ECS. Фасад `net` включает `yuyib-net/ecs`. При прямой зависимости включите `ecs` на `yuyib-net` |

В обоих вариантах Tokio runtime запускает приложение. Проверяйте результат
`send` и обрабатывайте перегрузку. Успешная постановка в очередь не подтверждает
доставку. Регулярно вызывайте `poll_event` либо подключите
`poll_client_events_system` и `poll_server_events_system`.
[Networking](../guides/networking.md) использует TCP. UDP, TLS, аутентификацию,
репликацию состояния и правила авторитетного сервера выбирает разработчик.

## Current input, motor and quest limits

`WinitKeyboardAdapter` обрабатывает физические клавиши. При потере фокуса
он освобождает удерживаемые клавиши и сообщает об отмене на следующем
игровом кадре. `InputProfile` хранит привязки клавиатуры, мыши и геймпада.
`WinitUiAdapter` передаёт указатель, колесо и клавиши навигации дереву UI.
Текст и IME обрабатывает [поле ввода](../guides/native-text-layout.md).

В пакете `yuyib` флаг [`gamepad-2d`](../guides/input-character-quests.md#геймпад-в-2d-и-ui)
открывает доступ к контроллеру без 3D. Он не включает графику и HUD.
В «Дальнем свете» активен один контроллер, роли кнопок заданы примером.
Для игры без физического устройства достаточно мыши и клавиатуры.

В `yuyib-input` расчёт движения и камеры доступен без 3D-рендерера.
`FreeCameraController3d::forward()` даёт направление из углов поворота,
`CharacterFollowCamera3d::chase()` — состояние камеры за персонажем.
Это сохраняет направление вдали от начала координат. Сами координаты
камеры и объектов по-прежнему используют `f32`.

`CharacterMotor3d` моделирует движение относительно плоскости.
`CharacterController3d` поддерживает статические треугольники, ограничение
уклона, перенос платформой и пользовательский обработчик столкновений.
Для запросов к живому миру Rapier используйте `RapierCharacter3d` в
`profile_3d`. Обновление мира динамики остаётся явным.

`QuestBook` supplies in-memory deterministic definition/progress state and a
detached snapshot. Save encoding, schema migration, quest content loading,
UI, server authority and replication must be designed by the host game.

## Current Source 1 VMF limits

[VMF](../guides/source1-vmf.md) содержит текстовые блоки Hammer.
`compile_map` строит выпуклую геометрию, `compile_map_with_texture_sizes`
использует размеры текстур для UV. `source1_scene::spawn_entities`
переносит метаданные и положение объектов в ECS. Связи с игровыми
компонентами и событиями задаёт приложение.

Для готового VBSP используйте `Bsp::read` с `BspLimits` и
`Source1BspLoader`. Импортёр собирает статический мир и коллизии,
читает PAKFILE в памяти и поддерживает локальные материалы.
Движение дверей и entity I/O требуют игровой логики.
Для анимированных StudioModel предусмотрен `Source1AnimatedModel3d`.

`Source1MaterialResolver` разрешает локальные пути VMT/VTF, в том числе
`Patch` для `$basetexture`. `yuyib-vtf` читает 2D VTF 7.0–7.5, в том числе
многокадровые RGBA8888, BGRA8888, BGR888, DXT1/3/5. `decode_frames`
возвращает RGBA8. Ограничения входа, числа кадров и объёма декодированных
данных задаёт `VtfLimits`. Source 2 остаётся в статусе Research.

## Physics limits

[Базовая физика](../guides/physics.md) включает проверки пересечения,
лучи, статический BVH `TriangleMesh3d` и кинематику AABB с проходом по X,
затем по Y. При изменении геометрии перестройте статический коллайдер.
Для [тайлов](../guides/tilemap-kinematic-physics.md) старт внутри стены
даёт ошибку. До движения проверяйте точку появления.

| Задача | Флаг фасада | API и границы |
|---|---|---|
| Динамические тела 3D | `physics-rapier` | `RapierDynamicsWorld3d`, `DynamicsBackend3d` и `queries`. Поддерживаются контакты, joints и CCD |
| Динамические тела 2D | `physics-rapier2d` | `RapierDynamicsWorld2d`, `DynamicsBackend2d` и shape casts. Для вида сверху есть `DynamicsWorldConfig2d::top_down_60hz` с нулевой гравитацией |
| Платформер | `character-2d` | `PlatformerController2d` использует Rapier. Для синхронизации со спрайтом через `PlatformerPlayable2d` нужен также `two-d-runtime` |

`DynamicsWorldConfig2d` и `DynamicsWorldConfig3d` по умолчанию задают земную гравитацию и шаг
1/60 с. `DynamicsFixedStepper2d::hz60` и `DynamicsFixedStepper3d::hz60`
позволяют догнать до 8 шагов за кадр, лишнее время отбрасывается.
Для другого бюджета передайте положительный шаг и ненулевой максимум
в `new`. Приложение вызывает `step` и синхронизирует ECS с миром Rapier.

## Current 3D limits

[`Game3dScene`](../guides/game-3d-scene.md) выполняет frustum culling
на CPU по сохранённым границам моделей и мешей. Для оценки работы
используйте `Game3dSceneStats`.

| Путь | Что включить | Граница |
|---|---|---|
| GPU instancing | `Game3dSceneConfig::with_instancing`, включён по умолчанию | Объединяются соседние совместимые непрозрачные примитивы и маски Lambert/PBR. Прозрачные остаются отдельными командами. Сравните `instanced_draw_calls` и `instance_fallback_draws` |
| Diffuse IBL | `DiffuseIrradianceSh3d::l2` | 9 конечных RGB-коэффициентов SH, нормированных по Ламберту. Невалидный ввод отклоняется |
| Specular IBL и небо | `cook_ggx_specular_ibl`, `Game3dScene::with_environment` | Предфильтрованный cubemap и BRDF LUT. Передайте положительное значение в `PbrLighting3d::with_specular_ibl_strength`. По умолчанию интенсивность равна нулю. Skybox использует mip 0 |
| Направленные тени PBR | `with_directional_shadow`, второй каскад через `DirectionalShadowPolicy::with_far_cascade` | Одна карта на вид с одним или двумя слоями. Разрешение — ненулевая степень двойки в пределах устройства. Оценка `Depth32Float` без выравнивания равна `4 × resolution² × cascade_count` байт. Следующий вид перезаписывает карту |
| Скелетные тени | `draw_snapshot_with_skins` и `SkinnedSceneDraw3d` в PBR | До 256 входов за вызов, 4 096 записей примитивов и 256 палитр по 512 матриц на renderer за кадр. Превышение даёт ошибку, сократите число входов или разделите скелет. Активные морфы в этом проходе не поддерживаются |
| Публикация моделей | `prepare_snapshots_with_zones_for_frame`, `SnapshotUploadBudget3d` | Сначала снимки камер, затем ближайшие зоны. До 256 зон и 65 536 ссылок суммарно, иначе `TooManyZones` или `TooManyZoneEntries`. Первое неделимое обновление может превысить целевой объём в байтах |

Для направленных теней передавайте и меши вне кадра, когда тень видна
в кадре. Непрозрачная геометрия и `MASK` пишут глубину, `BLEND`
сортируется по центру примитива. Объекты, которым нужна карта через
`directional_shadow`, рисуйте до следующей камеры.

При [загрузке glTF](../guides/gltf-import.md) строгий режим рассчитан
на статику. Для анимаций выберите `SkeletalPreview` и проверяйте
`ImportReport`. Чтобы ограничить размер одной операции загрузки геометрии,
вызовите `ImportedAsset::split_static_primitives` до публикации статической
модели. Автоматическое разбиение по умолчанию отключено.

## Current textured-material limits

`TextureCache::upsert` заменяет ресурс RGBA8. `TextureSamplingPreset::Balanced`
по умолчанию строит цепочку mipmaps, `PixelArt` оставляет исходный уровень.
`PreparedTextureArrayUpload` готовит массив слоёв, `TextureUploader` повторно
использует sampler на одном устройстве. См. [сэмплинг](../guides/texture-sampling.md).

`MeshPrimitive` and strict glTF import retain UV0–UV7;
`TexturedMeshRenderer3d` uses UV0, while textured PBR independently selects
the authored set for base/normal/MR/emissive. `ModelTextureLoader` separately
resolves approved local glTF URI metadata, decodes and uploads it. High-level
`Game3dScene` binds arbitrary non-empty PBR map subsets automatically; low-level
callers describe present channels with `PbrTexturePresence3d` and own the
fallback bindings explicitly. Low-level caller задаёт validated
`PbrAlphaMode3d::mask(cutoff)?`; передача `Blend` в opaque phase или `Mask` в
transparent phase возвращает typed `PbrMeshRenderError`. Factor-only blending
не реализован. Lambert and PBR streaming use worker-decoded textures and
per-frame texture/primitive byte and count budgets. See the
[textured material guide](../guides/textured-materials.md).

High-level PBR classifies exporter-authored, effectively opaque `BLEND`
textures using retained decoded-alpha statistics (minimum alpha plus 254/255
coverage). The default avoids non-depth-writing walls caused by exporter
noise; `PbrBlendPolicy3d::strict()` restores exact source semantics. Genuine
intersecting transparency still uses primitive-centre back-to-front sorting;
order-independent transparency is not implemented.

glTF `MASK` поддержан в factor-only и textured PBR: cutoff валидируется в
finite `0.0..=1.0`, discard использует итоговую base alpha, а surviving
fragments пишут depth. Это cutout coverage, не anti-aliased transparency;
alpha-to-coverage/MSAA и stochastic transparency пока отсутствуют.

## Current lighting and resolver limits

`LitMeshRenderer3d` supports Lambert diffuse with one extracted directional
light and explicit ambient term; it requires normals and has no shadow,
exposure/tone mapping, light clustering or PBR. `ModelTextureLoader` resolves
only local canonical filesystem paths below a declared root and performs
explicit decode/upload; it does not watch files or bind material groups. See
the [lighting/resolver guide](../guides/lit-materials.md).

## Current scene and physics-query limits

`spawn_scene` переносит в ECS одну выбранную сцену glTF, включая локальные
TRS и аффинные матрицы (`LocalMatrixTransform3d`). Для запросов к
статической геометрии используйте [снимок коллизий](../guides/static-navigation.md).
Для движущихся тел смотрите [адаптеры Rapier](#physics-limits).

## Current ECS scene and interaction limits

`SceneCamera` и `SceneDirectionalLight` сохраняют данные источника.
Приложение задаёт активную камеру, обновляет освещение и удаляет сущности. `game.use` interaction
uses Started-only semantic actions plus O(n) sphere raycast. See the
[Scene ECS guide](../guides/scene-ecs-and-interactions.md).
