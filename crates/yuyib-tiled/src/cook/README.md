# Готовые карты Tiled и LDtk

Одна запись хранит `ImportedTiledMap`. Это конечная карта TMX или Tiled JSON,
окно бесконечной карты с исходным `tile_origin` либо один выбранный уровень LDtk.
Сохраняются атласы, порядок слоёв, смещения, параллакс, отражения, коллизии,
анимации и объекты, включая открытые линии, привязки тайлов и свойства.
Для нескольких этажей и раскладки `LDtk` используйте [world].
Функция [`world::cook_ldtk_world_with_atlases`] добавляет все уникальные PNG
в тот же пакет. Без изображений используйте [`world::cook_ldtk_world`].
Для чтения произвольных окон бесконечной карты используйте [chunks].
Состояние камеры хранит хост.

```rust
use yuyib_assets::ImportSource;
use yuyib_tiled::{TiledImportLimits, cook::chunks::{ChunkError, cook_chunk_pack}};

fn build(map: &[u8], atlas: &[u8]) -> Result<Vec<u8>, ChunkError> {
    cook_chunk_pack(
        ImportSource::new("window.tmj", map),
        &[ImportSource::new("atlas.png", atlas)],
        TiledImportLimits::default(),
    )
}
# let map = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cook/window.tmj"));
# let pack = build(map, &[0; 512]).unwrap();
# yuyib_tiled::cook::chunks::ChunkMap::open(std::io::Cursor::new(pack)).unwrap().verify_all().unwrap();
```

Для доставки одного PNG в том же файле используйте [`chunks::cook_chunk_atlas_pack`].
Загрузчику достаточно `Read + Seek`. Пример чтения без `source-import` приведён в [chunks].

```rust
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use yuyib_assets::ImportSource;
use yuyib_tiled::{TiledImportLimits, cook::chunks::{ChunkMap, cook_chunk_atlas_pack}};
# let map = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cook/window.tmj"));
# let png = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cook/atlas.png"));
let pack = cook_chunk_atlas_pack(
    ImportSource::new("window.tmj", map),
    &[ImportSource::new("atlas.png", png)],
    TiledImportLimits::default(),
)?;
let mut reader = ChunkMap::open(std::io::Cursor::new(pack))?;
let atlas = reader.take_atlas().ok_or("missing PNG")?;
assert_eq!(atlas.png, png);
# Ok(())
# }
```

Для нескольких тайлсетов используйте [`chunks::cook_chunk_atlases_pack`].
Хост передаёт все зависимости по URI. В примере один тайлсет задан в TSX,
второй в TSJ. `window.tmj` и `window.tmx` дают одинаковые окна. Команды
загрузки и привязка текстур без импортёров приведены в [chunks].

```rust
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use yuyib_assets::ImportSource;
use yuyib_tiled::{TiledImportLimits, cook::chunks::{ChunkMap, cook_chunk_atlases_pack}};
# macro_rules! fixture {
#     ($name:literal) => {
#         include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/chunk-atlases/", $name))
#     };
# }
# let map = fixture!("window.tmx");
# let tsx = fixture!("horizontal.tsx");
# let tsj = fixture!("vertical.tsj");
# let wide = fixture!("wide.png");
# let tall = fixture!("tall.png");
let inputs = [
    ImportSource::new("horizontal.tsx", tsx),
    ImportSource::new("vertical.tsj", tsj),
    ImportSource::new("wide.png", wide),
    ImportSource::new("tall.png", tall),
];
let pack = cook_chunk_atlases_pack(
    ImportSource::new("window.tmx", map), &inputs, TiledImportLimits::default(),
)?;
let reader = ChunkMap::open(std::io::Cursor::new(pack))?;
assert_eq!(reader.atlases().ok_or("missing atlases")?.images().len(), 2);
# Ok(())
# }
```

## Карта в памяти

`MapCooker` реализует `yuyib_assets::AssetCooker`. Функции `encode_map` и
`decode_map` работают без файловой системы. В байтах нет текста исходной карты,
изображений и дескрипторов GPU. Хост сверяет размеры изображений с
`image_pixel_size()` и передаёт по одной текстуре на набор тайлов. Если несколько
наборов используют один URI, размеры изображения должны совпадать.

```rust
use yuyib_2d::TextureHandle;
use yuyib_tiled::{BoundTiledMap2d, cook::decode_map};

fn load(bytes: &[u8], textures: &[(&str, TextureHandle)])
    -> Result<BoundTiledMap2d, Box<dyn std::error::Error>> {
    let map = decode_map(bytes)?;
    Ok(map.bind_textures_with_world_tile_size(textures, [16., 8.])?)
}
```

## Однопроходная сборка

[`cook_map`] принимает исходник и зависимости в памяти. Результат содержит
нейтральную карту для привязки и тот же артефакт с манифестом, что и при
сборке через [`cook_map_cached`]. Файлы и кэш не открываются, `cache_hit`
равен `false`. Зависимости передаются по точным URI. Отпечаток изображения
в манифесте позволяет хосту сверить атлас перед привязкой.

```rust
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use yuyib_assets::{ImportSource, YPackDecodeLimits, YPackEntry, decode_ypack_with_limits, encode_ypack};
use yuyib_tiled::{TiledImportLimits, TiledRegion, cook::{MapSelection, cook_map, decode_artifact}};
# let json = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cook/window.tmj"));
# let pixels = [255; 16 * 8 * 4];

let cooked = cook_map(
    ImportSource::new("window.tmj", json),
    MapSelection::Region(TiledRegion::new([-2, -1], [3, 2])),
    &[ImportSource::new("atlas.png", &pixels)],
    TiledImportLimits::default(),
)?;
let bytes = encode_ypack(&[YPackEntry {
    relative_path: cooked.artifact.manifest.key.relative_path(),
    artifact: cooked.artifact,
}])?;
let entries = decode_ypack_with_limits(&bytes, YPackDecodeLimits {
    max_index_bytes: 4096,
    max_entries: 1,
    max_artifact_bytes: 8192,
})?;
let restored = decode_artifact(&entries.first().ok_or("missing map")?.artifact)?;
assert_eq!(restored, cooked.map);
assert!(!cooked.cache_hit);
# Ok(())
# }
```

## Карта и атлас в одном файле

Для конечной карты с несколькими тайлсетами используйте [`atlas::cook_atlases_pack`].
Функция принимает точный набор зависимостей по URI, включая внешние TSX и TSJ.
Читателю [`atlas::decode_atlases_pack`] нужен только готовый файл. См. [`atlas`]
для привязки каждой уникальной текстуры один раз.

Для конечной карты TMX или Tiled JSON с одним встроенным набором тайлов
используйте [atlas]. Функция [atlas::cook_atlas_pack] готовит YMAP и добавляет
сжатый PNG в тот же `.ypack`. При открытии через [atlas::decode_atlas_pack]
исходники и кэш не нужны.
Приложению остаётся декодировать полученный PNG с лимитом на память, сверить
размер с `map.image_pixel_size()` и передать дескриптор в `map.bind_texture()`.

```rust
use yuyib_assets::ImportSource;
use yuyib_tiled::{TiledImportLimits, cook::{MapCookError, atlas}};

fn build(tmx: &[u8], png: &[u8]) -> Result<Vec<u8>, MapCookError> {
    atlas::cook_atlas_pack(
        ImportSource::new("plan.tmx", tmx),
        ImportSource::new("tiles.png", png),
        TiledImportLimits::default(),
    )
}

fn open(bytes: &[u8]) -> Result<atlas::AtlasMap, MapCookError> {
    atlas::decode_atlas_pack(bytes)
}
```

Имя `tiles.png` должно совпасть со ссылкой в карте. Декодер работает
с логическими именами. При открытии он сверяет ключи, версии, содержимое
обеих записей и привязку атласа к манифесту. У PNG проверяются сигнатура,
наличие полного блока IHDR и указанные в нём размеры. CRC и пиксели
проверяет декодер хоста.

До чтения ограничьте объём входных данных через [atlas::MAX_PACK_BYTES].
Бюджет составляет 32 МиБ для YMAP, 16 МиБ для сжатого PNG, 64 КиБ для
индекса и 12 байт для заголовка. Две записи могут идти в любом порядке.
До копирования данных загрузчик проверяет размеры обеих записей и отклоняет
пропуски, пересечения и лишние байты в конце пакета.
Для внешних TSX и TSJ, нескольких наборов или потоковых окон используйте
[cook_map] и предоставьте текстуры отдельно.

## Кэш и поставка

Передайте в `cook_map_cached` штатный `CookCache`, исходный `ImportSource`,
`MapSelection`, список зависимостей и `TiledImportLimits`. Для каждой зависимости
нужны точный логический URI и актуальные байты. Это касается TSX, TSJ,
`.ldtkl` и изображений. Импортёр не открывает URI как пути.

Ключ учитывает URI и содержимое исходника, импортёр, версию сборщика и схемы,
все лимиты, координаты и размер окна или идентификатор уровня. На повторном
запуске сверяются отпечатки только использованных зависимостей. Если они совпали,
`cache_hit` равен `true` и исходники не разбираются. При изменении зависимости
карта собирается заново. Пропущенная зависимость, дубликат URI или повреждённая
запись дают ошибку. Идентификатор ключа и список зависимостей связаны с телом
карты контрольной суммой.

Для `YPackEntry` используйте `artifact.manifest.key.relative_path()` и сам
`artifact`. На стороне приложения `decode_artifact` проверяет запись вместе
с манифестом и восстанавливает карту без документов и без дискового кэша.
Версии импортёра и сборщика в манифесте должны совпадать с текущими.
Каталог кэша и контейнер `ypack` контролирует хост. Читайте их вне потока
отрисовки. Контрольная сумма выявляет повреждение, подлинность пакета проверяет хост.

До чтения ограничьте объём всего пакета. Для разбора используйте
`yuyib_assets::decode_ypack_with_limits`. Бюджет индекса проверяется до
разбора JSON, число записей после разбора, суммарный объём данных при
копировании записей. Заголовок занимает ещё 12 байт. Пример `cooked_map`
принимает до 65 536 байт целиком, до 16 384 байт индекса, четыре записи
и до 49 152 байт их данных.

Из корня проекта запустите `memory` для сборки и привязки без записи на диск.
Чтобы проверить кэш, выполните `build` дважды, затем `load` в отдельном процессе.
Пример читает тестовые документы и использует буферы RGBA без окна.
Для `load` в указанном каталоге нужен только `maps.ypack`.

```sh
cargo run --locked -p yuyib-tiled --example cooked_map -- memory
cargo run --locked -p yuyib-tiled --example cooked_map -- build target/maps
cargo run --locked -p yuyib-tiled --example cooked_map -- build target/maps
cargo run --locked -p yuyib-tiled --example cooked_map -- load target/maps
cargo test --locked -p yuyib-tiled --release --test cooked_map large_map_reuse -- --nocapture
```

## Формат и пределы

Схема 1 начинается с `YMAP`, версии и длины тела в `u32` little-endian,
затем идёт отпечаток тела `blake3:<hex>` из `yuyib-assets`. В теле хранятся
необязательный отпечаток манифеста, начало и размер сетки, размер тайла,
атласы, визуальные слои, битовая маска коллизий, кадры и объектные слои.
Каждая ячейка занимает один байт при числе регионов до 31, два байта до
8191 и четыре байта для более крупных атласов. Ноль означает пустое место.
В трёх младших битах записаны флаги D, V, H от младшего к старшему, в остальных
битах хранится индекс региона плюс один. Строки имеют
длину в байтах UTF-8. Геометрия хранится в `f32`, числовые свойства в `f64`.
При смене несовместимой версии требуется повторная сборка из исходников.

Читатель проверяет размеры до выделения массивов. Настройки импортёра
не увеличивают следующие пределы.

| Ресурс | Предел |
| --- | --- |
| Запись с заголовком | 128 МиБ |
| Визуальные и объектные слои | По 256 каждого вида |
| Ячейки всех визуальных слоёв | 16 777 216 |
| Наборы тайлов и регионы | 64 набора, 262 144 региона суммарно |
| Анимации | 16 384, до 64 кадров в каждой |
| Копии регионов, анимаций и кадров при привязке | 4 194 304 суммарно по слоям |
| Объекты | 16 384 на слой, 32 768 на карту |
| Вершины линии или полигона | 64 |
| Свойства | 256 на объект, 131 072 на карту |
| Строки | 64 КиБ на строку, 8 МиБ суммарно, 4096 байт на URI |

При сборке через кэш действуют также лимиты импортёра, до 16 МиБ на документ
и до 65 536 тайлов на набор. Хост может передать до 256 зависимостей общим
объёмом до 512 МиБ. Манифест содержит до 128 использованных URI. Перед
чтением файлов кэша проверяются размеры записи и манифеста, до 4 МиБ для
манифеста. Эти пределы относятся к отдельной карте. Общий размер и число
записей в пакете ограничивает хост.
