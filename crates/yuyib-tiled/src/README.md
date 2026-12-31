# Карты Tiled и `LDtk`

Оба импортёра возвращают [`ImportedTiledMap`]. Пакет сохраняет сетку,
начало окна, атласы, порядок и смещения слоёв, параллакс, отражения,
анимацию, объекты, их свойства и маску коллизий. Перед привязкой к
[`TileMap2d`] можно добавить стены из указанного слоя через
[`ImportedTiledMap::apply_collision_layers`].

Статус `CodeOnly`. Режим поставки выбирают при сборке приложения.
В редакторе нет переключателя для этой зависимости.

## Доставка без исходников

По умолчанию включена возможность `source-import`. Сборщик читает исходники и
создаёт готовые пакеты. Для загрузчика отключите её в зависимости приложения.
Пример для соседнего пакета в `crates` приведён ниже.

```toml
[dependencies]
yuyib-tiled = { path = "../yuyib-tiled", default-features = false }
```

Собирайте приложение отдельно от инструментов. Cargo объединяет возможности
одной зависимости. Если другой пакет в той же сборке включает `source-import`,
импортёры вернутся. Для проверки используйте `cargo tree -e features -i yuyib-tiled`
в графе приложения. Режим `--all-features` включает импортёры.

Два запуска из корня репозитория выполняются разными программами.

```sh
cargo run --locked -p yuyib-tiled --example pack_maps -- target/map-delivery
cargo run --locked -p yuyib-tiled --no-default-features --example load_maps -- target/map-delivery
```

`pack_maps` создаёт `plan.ypack` из TMX и PNG, а `floors.ypack` из проекта
`LDtk` с двумя внешними уровнями. Для `load_maps` достаточно этих двух файлов.
Загрузчик проверяет стену во второй клетке, маршруты из
8 и 4 клеток, переход и возврат в точку `[-28, -4]`. Он создаёт дескрипторы
по размерам тестовых текстур без окна. При повреждении пакета процесс
завершается с ошибкой.

Чтобы упаковать и этажи `LDtk`, и все их PNG, запустите `ldtk_atlases`.
Второму процессу нужен только `atlas-floors.ypack`.

```sh
cargo run --locked -p yuyib-tiled --example ldtk_atlases -- build target/ldtk-atlases
cargo run --locked -p yuyib-tiled --no-default-features --example ldtk_atlases -- load target/ldtk-atlases
cargo run --locked -p yuyib-tiled --no-default-features --example stream_ldtk -- target/ldtk-atlases/atlas-floors.ypack
```

Пример `ldtk_edits` открывает проход на нижнем этаже, меняет плитки,
выгружает оба этажа и сохраняет четыре правки в отдельном файле.
Для `save` выберите новое имя. После `load` маршрут снова занимает
4 клетки, после сброса правок 8. Оба запуска используют только готовые
пакеты. Правила применения и бюджеты описаны в [`cook::world::stream`].

```sh
cargo run --locked -p yuyib-tiled --no-default-features --example ldtk_edits -- save target/ldtk-atlases/atlas-floors.ypack target/ldtk-atlases/changes.ypack
cargo run --locked -p yuyib-tiled --no-default-features --example ldtk_edits -- load target/ldtk-atlases/atlas-floors.ypack target/ldtk-atlases/changes.ypack
```

Для конечной карты с несколькими тайлсетами укажите `--atlases` перед
каталогом в обоих примерах. Получится автономный `finite.ypack` с двумя PNG.
Команды и порядок привязки приведены в [`cook::atlas`].

Бесконечную карту можно собрать целиком и читать по положению камеры.

```sh
cargo run --locked -p yuyib-tiled --example pack_chunks -- target/map-delivery
cargo run --locked -p yuyib-tiled --no-default-features --example load_chunks -- target/map-delivery/chunks.ypack
cargo run --locked -p yuyib-tiled --no-default-features --example stream_chunks -- target/map-delivery/chunks.ypack
```

Для карты с одним PNG добавьте `--atlas` перед каталогом вывода.
Загрузчику достаточно одного файла `chunks-atlas.ypack`.

```sh
cargo run --locked -p yuyib-tiled --example pack_chunks -- --atlas target/map-delivery
cargo run --locked -p yuyib-tiled --no-default-features --example stream_chunks -- target/map-delivery/chunks-atlas.ypack
```

Для нескольких тайлсетов используйте `--atlases`. Из `window.tmx`, двух внешних
тайлсетов TSX и TSJ и двух PNG получится один файл `chunks-atlases.ypack`.
Пример привязки и команды для обоих читателей приведены в [`cook::chunks`].

Без флага `pack_chunks` берёт `window.tmj` с тестовым отпечатком изображения.
С флагом `--atlas` он включает в пакет `atlas.png`. Для своих данных после каталога
вывода передайте файл карты и пары `URI файл` для всех
тайлсетов и изображений. Пример ограничивает входы 128 зависимостями и `64 МиБ`
суммарно. `load_chunks` принимает путь к одному пакету и при необходимости
четыре числа `x y ширина высота` в тайлах. Он читает окно дважды, сдвигает
камеру к следующему столбцу и проверяет навигацию в первом окне.
`stream_chunks` меняет цель камеры во время работы пула, сверяет готовые
окна с синхронным чтением и показывает объём чтения и попадания в кэш.
См. [`cook::chunks::stream`] для опроса из кадра и отмены запросов.

Для фоновой записи используйте [`cook::world::stream::LdtkWorldReader::into_autosave`].
Команда `auto` открывает новый каталог профиля и сохраняет правки при уходе
с нижнего этажа. Команда `resume` в другом процессе проверяет маршрут,
плитки и полную выгрузку. Для обоих запусков достаточно готового мира.

```sh
cargo run --locked -p yuyib-tiled --no-default-features --example ldtk_edits -- auto crates/yuyib-tiled/tests/fixtures/cooked-v1/atlas-floors.ypack target/ldtk-profile
cargo run --locked -p yuyib-tiled --no-default-features --example ldtk_edits -- resume crates/yuyib-tiled/tests/fixtures/cooked-v1/atlas-floors.ypack target/ldtk-profile
```

## Чтение в приложении

- [`cook::decode_map`] читает YMAP версии 1. Для записи с манифестом из
  `yuyib_assets::decode_ypack_with_limits` вызывайте [`cook::decode_artifact`].
- [`cook::atlas::decode_atlas_pack`] возвращает карту и сжатый PNG.
  Хост декодирует пиксели с собственными лимитами и сверяет размер.
- [`cook::atlas::decode_atlases_pack`] возвращает конечную карту и все PNG.
  [`cook::atlas::AtlasSet::image_index`] связывает тайлсет с уникальной картинкой.
- [`cook::chunks::ChunkMap`] выбирает чанки по области, проверяет их при
  чтении и хранит в кэше с лимитом байтов. [`cook::chunks::ChunkMap::take_atlases`]
  передаёт приложению уникальные PNG для всех окон карты. См. [`cook::chunks`].
- [`cook::chunks::edits`] сохраняет локальные правки плиток и проходимости
  отдельно от карты. Пример `chunk_edits` проверяет их после вытеснения чанка.
- [`ImportedTiledMap::physics_contours`] возвращает мировые контуры
  прямоугольников, полигонов и ломаных объектного слоя. См. [`contours`]
  для разбиения вогнутых стен и запуска `tiled_contours` без импортёров.
- [`cook::world::LdtkWorldPack`] читает раскладку мира версии 1 и выбирает
  этажи по `iid`. Текстуры для привязки этажей предоставляет хост.
- [`cook::world::LdtkAtlasWorldPack`] читает мир с PNG. При переходах
  один дескриптор обслуживает все ссылки на одинаковое изображение.
- [`cook::world::stream`] читает из того же файла только выбранные этажи и
  недостающие PNG. Первый `iid` задаёт активный этаж, остальные загружаются
  заранее. Пустой запрос освобождает весь набор и общий кэш.

Пример чтения файла с атласом из уже ограниченного буфера.

```rust
use yuyib_tiled::cook::atlas::{AtlasMap, decode_atlas_pack};

fn load(bytes: &[u8]) -> Result<AtlasMap, Box<dyn std::error::Error>> {
    let mut scene = decode_atlas_pack(bytes)?;
    scene.map.apply_collision_layers("walls", Some("floor"))?;
    Ok(scene)
}
# let bytes = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cooked-v1/plan.ypack"));
# assert_eq!(load(bytes).unwrap().map.solid(), [false, true]);
```

Готовые пакеты используют `YPack` версии 1. Имена изображений и записи
зависимостей служат для сверки. Читатель не открывает указанные в них файлы.
Загрузчик проверяет схему, версии импортёра и сборщика в манифесте, длины
и контрольные суммы. При несовместимости пересоберите пакет с исходниками.
Попыток прочитать TMX, JSON карты или `LDtk` после ошибки нет.

Перед чтением ограничьте размер файла. Для одной пары карта и PNG используйте
[`cook::atlas::MAX_PACK_BYTES`], для набора [`cook::atlas::MAX_ATLASES_PACK_BYTES`],
для мира [`cook::world::MAX_WORLD_PACK_BYTES`].
В обоих вариантах мира метод `open_with_limits` позволяет уменьшить бюджеты.

| Данные | Предел |
| --- | --- |
| Отдельная YMAP | `128 МиБ`, 16 777 216 визуальных ячеек |
| Карта с атласом | 12 байт заголовка, `64 КиБ` индекса, YMAP до `32 МиБ`, PNG до `16 МиБ` |
| Конечная карта с набором PNG | 12 байт заголовка, `1 МиБ` индекса, YMAP до `32 МиБ`, до 64 PNG суммарно до `32 МиБ` |
| Бесконечная карта Tiled | `96 МиБ`, до 16 384 чанков по 32 × 32 тайла и 64 PNG суммарно до `32 МиБ`, кэш чанков до `32 МиБ` |
| Мир `LDtk` | `32 МиБ`, 64 этажа, индекс до `512 КиБ` и раскладка до `128 КиБ` |
| Изображения внутри мира | До 64 PNG и 16 777 216 пикселей в том же бюджете файла |
| Один этаж | `8 МиБ`, 1 048 576 визуальных ячеек |
| Одна привязка мира | 8 этажей, `12 МиБ` YMAP, 4 194 304 визуальные ячейки |

[`cook::MapCookError`] различает неверную схему, обрыв, ошибку контрольной
суммы, нарушение формата и превышение лимита. Ошибки контейнера сохраняют
причину из `YPackError`. Для неизвестного этажа возвращается
[`cook::world::WorldError::UnknownIid`].

## Импорт и проверка сборки

С `source-import` доступны `TiledMapImporter` и `LdtkProjectImporter`.
Хост передаёт внешние TSX, TSJ и уровни. Для сборки служат `cook::cook_map`,
`cook::cook_map_cached`, `cook::atlas::cook_atlas_pack` и
`cook::world::cook_ldtk_world`.

Tiled поддерживает ортогональные карты с порядком `right-down` в TMX и JSON,
вложенные группы и несколько наборов тайлов. Данные тайлов могут быть
массивом JSON, CSV, элементами XML или base64 с zlib, gzip либо zstd.
Для бесконечной карты есть `import_region` и фоновый `stream` за камерой.
Функция `cook::cook_map` сохраняет выбранное окно. `cook::chunks::cook_chunk_pack`
сохраняет непустые чанки всей карты. `cook::chunks::cook_chunk_atlases_pack`
добавляет в тот же пакет все PNG тайлсетов без повторов. `LDtk` использует квадратные тайлы,
встроенные или внешние уровни. Текст, шаблоны объектов, изометрические и
шестиугольные карты Tiled не поддерживаются.

```sh
cargo tree --locked -p yuyib-tiled --no-default-features -e normal,build
cargo test --locked -p yuyib-tiled --no-default-features
cargo test --locked -p yuyib-tiled --all-features
```

Без `source-import` у библиотеки нет прямых зависимостей от `base64`,
`roxmltree`, `flate2` и `ruzstd`. Через `yuyib-game-2d` и `yuyib-image`
для PNG остаётся `flate2`. `zstd` нужен тестам импортёра как зависимость
для разработки. В примерах Cargo также собирает зависимости для разработки.
`serde_json` читает индекс `YPack` и раскладку мира.

Тесты в `tests/cooked_runtime.rs` открывают пакеты версии 1 из
`tests/fixtures/cooked-v1`, созданные на `616ac411`. Текущие примеры
`pack_maps` и `cooked_map -- build` позволяют воспроизвести эти данные.
Образец `chunks.ypack` для `tests/chunk_pack` создаёт `pack_chunks`.
Сборка с импортёрами сверяет пакеты с исходными картами. Манифесты учитывают
версию пакета Rust. При смене версии проверьте совместимость образцов.
