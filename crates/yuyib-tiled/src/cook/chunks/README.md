# Бесконечная карта Tiled по областям

[`ChunkMap`] открывает готовый `YPack` версии 1 из неизменяемого источника
`Read + Seek`. Достаточно сборки `--no-default-features`. При открытии читатель
проверяет индекс, общий шаблон карты, каталог и все встроенные PNG.
При первом запросе к чанку проверяются его контрольная сумма, номера слоёв,
тайлов и флаги отражения.
[`ChunkMap::verify_all`] проверяет весь пакет по одному чанку в обход кэша.

```rust
use std::io::{Read, Seek};
use yuyib_tiled::{TiledRegion, cook::chunks::{ChunkError, ChunkLimits, ChunkMap}};

fn inspect(input: impl Read + Seek) -> Result<(), ChunkError> {
    let limits = ChunkLimits { cache_bytes: 4096, ..Default::default() };
    let mut world = ChunkMap::open_with_limits(input, limits)?;
    let left = world.load(TiledRegion::new([-2, -1], [2, 1]))?;
    let full = world.load_camera([-4., -4.], [24., 8.], [8., 8.])?;
    assert_eq!(left.map.tile_origin(), [-2, -1]);
    assert_eq!(full.map.solid(), [false, true, false]);
    assert_eq!(full.stats.cache_hits, 1);
    Ok(())
}
# let pack = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cooked-v1/chunks.ypack"));
# inspect(std::io::Cursor::new(pack)).unwrap();
```

[`ChunkMap::load`] принимает прямоугольник в тайлах. Для [`ChunkMap::load_camera`]
центр, размер видимой области и размер тайла задают в одних мировых единицах.
Ось Y направлена вниз. Правый и нижний края исключены. Камера охватывает все
задетые тайлы без запаса. [`crate::ImportedTiledMap`] хранит начало окна в
`tile_origin()`, локальную сетку, объекты в пикселях окна и итоговую коллизию.
Перед привязкой хост может вызвать `apply_collision_layers`.

Методы [`ChunkMap::load`] и [`ChunkMap::load_camera`] синхронны. Для фоновой
работы [`ChunkMap::into_stream`] передаёт читатель и его кэш в
[`stream::ChunkStream`]. Хост опрашивает его из кадра и отправляет короткие
задачи в собственный пул. При ошибке предыдущее окно остаётся у приложения.
См. [пример для камеры и правила отмены](stream).

Для локальных правок создайте [`ChunkMap::edits`] и получайте окна через
[`ChunkMap::load_editable`], [`ChunkMap::load_camera_editable`] или
[`stream::ChunkStream::poll_editable`]. Правки хранятся отдельно от LRU.
См. [`edits`] для сохранения и повторного запуска без исходников.

## Сборка и представление

С `source-import` функция `cook_chunk_pack` принимает бесконечную ортогональную
карту TMX или Tiled JSON и зависимости по URI. Поддерживаются внешние TSX и TSJ,
массивы JSON, CSV, элементы XML и base64 без сжатия, с gzip, zlib или zstd.
Сборщик проверяет все исходные чанки, включая скрытые слои, и возвращает
`Vec<u8>` только после завершения сборки. Изображения учитываются по отпечатку.
Текстуры для привязки предоставляет хост.

## Один тайлсет с PNG

`cook_chunk_atlas_pack(source, inputs, limits)` принимает ту же бесконечную карту
с одним тайлсетом. В `inputs` нужны ровно её PNG и, при внешнем тайлсете, TSX
или TSJ. Сборщик сверяет размеры и CRC блоков PNG. URI используются как ключи
в памяти. Из пакета ничего не извлекается на диск.

```rust
use yuyib_tiled::{TiledRegion, cook::chunks::{ChunkLimits, ChunkMap}};
# fn inspect(source: impl std::io::Read + std::io::Seek + Send + 'static)
#     -> Result<(), Box<dyn std::error::Error>> {
let mut reader = ChunkMap::open_with_png_limit(source, ChunkLimits::default(), 4 * 1024 * 1024)?;
let atlas = reader.take_atlas().ok_or("expected an embedded PNG")?;
let first = reader.load(TiledRegion::new([-2, -1], [2, 1]))?;
assert_eq!(first.map.image_uri(), atlas.image_uri);
assert_eq!(first.map.image_pixel_size(), atlas.image_pixel_size);
let mut stream = reader.into_stream();
stream.update_camera([-4., -4.], [24., 8.], [8., 8.])?;
# assert_eq!(atlas.image_pixel_size, [16, 8]);
# assert_eq!(first.stats.read_bytes, 1153);
# Ok(())
# }
# let bytes = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cooked-v1/chunks-atlas.ypack"));
# inspect(std::io::Cursor::new(bytes)).unwrap();
```

[`ChunkMap::open`] узнаёт все версии каталога. [`ChunkMap::atlas`] даёт ссылку,
[`ChunkMap::take_atlas`] передаёт буфер один раз без копирования. Для пакета
без PNG или с несколькими тайлсетами оба метода вернут `None`.
Незабранный PNG можно получить после
[`ChunkMap::into_stream`] через [`stream::ChunkStream::take_atlas`].

Читатель сверяет отпечаток записи с манифестом и данными, размеры IHDR
с тайлсетом, параметры заголовка PNG, границы блоков, последовательность IDAT
и конец IEND.
См. [формат PNG](https://www.w3.org/TR/png-3/#11Critical-chunks).
Декодирование пикселей остаётся у хоста. Перед загрузкой текстуры ограничьте
память декодера, проверьте CRC и полученный размер. Используйте один
дескриптор на изображение для всех окон этого поколения карты.

## Несколько тайлсетов

`cook_chunk_atlases_pack` принимает карту, внешние TSX или TSJ и все PNG по
точным ключам хоста. Повторная ссылка на один ключ разрешена. Ключ самой
карты должен отличаться от ключей зависимостей. Два входа с одним ключом,
пропущенная зависимость или лишний файл прерывают сборку.
Для одного тайлсета результат побайтно совпадает с `cook_chunk_atlas_pack`.

[`ChunkMap::take_atlases`] отдаёт весь набор без копирования. Это работает и с
одиночным PNG. [`ChunkAtlasSet::images`] содержит по одной записи на каждое
уникальное содержимое PNG в порядке первой ссылки из отсортированных URI.
Передайте дескрипторы в этом же порядке в [`ChunkAtlasSet::texture_bindings`].
Метод расставляет их в порядке тайлсетов, повторяя дескриптор для общих
изображений. [`ChunkAtlasSet::get`] принимает и другие URI того же PNG.

Пример проверяет привязку по размерам. В приложении загрузите пиксели
`image.png` в соответствующую текстуру один раз при смене карты.

```rust
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_tiled::{TiledRegion, cook::chunks::{ChunkAtlasLimits, ChunkLimits, ChunkMap}};
# let bytes = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cooked-v1/chunks-atlases.ypack"));
let limits = ChunkAtlasLimits { max_images: 2, max_png_bytes: 4096, max_pixels: 512 };
let mut map = ChunkMap::open_with_atlas_limits(std::io::Cursor::new(bytes), ChunkLimits::default(), limits)?;
let set = map.take_atlases().ok_or("missing atlases")?;
let mut textures = Assets::new();
let mut handles = Vec::new();
for image in set.images() {
    let [w, h] = image.image_pixel_size;
    handles.push(textures.insert(Texture::new(TextureSize::new(w, h)?)));
}
let bindings = set.texture_bindings(&handles)?;
let frame = map.load(TiledRegion::new([-2, -1], [4, 2]))?;
let bound = frame.map.bind_textures_with_world_tile_size(&bindings, [8.; 2])?;
assert_eq!(bound.tile_map().regions()[0].texture(), handles[1]);
assert_eq!(bound.tile_map().regions()[2].texture(), handles[0]);
# Ok(())
# }
```

Из корня репозитория запустите три отдельных процесса. Двум читателям нужен
только `chunks-atlases.ypack`. Для фоновой работы с одним читателем передайте
его через [`ChunkMap::into_stream`]. Набор остаётся доступен приложению через
[`stream::ChunkStream::take_atlases`].

```sh
cargo run --locked -p yuyib-tiled --example pack_chunks -- --atlases target/map-delivery
cargo run --locked -p yuyib-tiled --no-default-features --example load_chunks -- target/map-delivery/chunks-atlases.ypack -2 -1 4 2
cargo run --locked -p yuyib-tiled --no-default-features --example stream_chunks -- target/map-delivery/chunks-atlases.ypack 4
```

В `tests/fixtures/chunk-atlases` карты `window.tmx` и `window.tmj` задают
одинаковое окно с началом `[-2, -1]`. В наборе первым идёт `tall.png`
(10 × 19, начала тайлов `[1, 1]` и `[1, 10]`), вторым `wide.png` (16 × 8,
начала `[0, 0]` и `[8, 0]`). В карте порядок обратный. При размере тайла 8 × 8
начало окна в пикселях равно `[-16, -8]`. Номера регионов по строкам равны
`[0, 2, 1, 3]` и `[2, 0, 3, 1]`. Флаги Tiled по тем же строкам равны
`[0, 0, H, VD]` и `[V, HVD, 0, 0]`. Маска коллизий
равна `[0, 1, 0, 1]` и `[0, 0, 1, 0]`.

## Записи в `YPack` версии 1

При сборке через `cook_chunk_pack` каталог и чанки имеют версию [`CHUNK_SCHEMA`].

1. Общий шаблон YMAP размером 1 × 1 с пустой сеткой. Здесь находятся манифест,
   тайлсеты, анимация, слои и объекты с нулевыми опорными точками.
2. Каталог `YDIR` связывает шаблон с упорядоченными началами и отпечатками
   чанков. Координаты объектов и смещения их слоёв хранятся как `f64` до
   пересчёта относительно окна. При каждом запросе проверяется пересечение
   с объектами из памяти, в том числе в области без тайлов.
3. Непустые чанки 32 × 32 начинаются на границах, кратных 32 по обеим осям.
   Тайлу `[-1, -1]` соответствует начало `[-32, -32]`. Маска коллизий занимает
   128 байт. На каждый непустой визуальный слой приходится байт номера слоя
   и 1024 ячейки YMAP по 1, 2 или 4 байта. Пустоты между чанками места не занимают.

В варианте с одним тайлсетом и PNG каталог `YDIR` имеет версию [`ATLAS_DIRECTORY_SCHEMA`].
Сразу за отпечатком шаблона идёт один байт с индексом изображения в отсортированных
зависимостях YMAP. Третья запись пакета обязательна и содержит PNG формата
`yuyib.tiled.atlas` версии 1. Далее идут обычные чанки. При одинаковых входах
записи YMAP и самих чанков совпадают побайтно во всех вариантах.

Для нескольких тайлсетов [`MULTI_ATLAS_DIRECTORY_SCHEMA`] меняет только
каталог `YDIR`. За отпечатком шаблона идут два байта с числом PNG и числом
различных URI изображений. Далее на каждый URI в порядке зависимостей YMAP
идут два байта с индексом зависимости и номером PNG. Оба индекса с нуля.
За каталогом в пакете идут уникальные записи PNG версии 1 и обычные чанки.
Читатель восстанавливает таблицу по шаблону и отпечаткам, сверяет её целиком,
проверяет заголовки и окончания всех PNG до выделения их полных буферов.
Окна читают только чанки. При попадании в кэш чтение файла не требуется.

Несовместимая версия, пропущенная или лишняя запись и несоответствие
отпечатков прерывают открытие. Содержимое дальнего чанка проверяется
при первом чтении или через [`ChunkMap::verify_all`].

## Бюджеты

| Область | Верхняя граница |
| --- | --- |
| Исходная карта | `16 МиБ`, по умолчанию `4 МиБ`, 16 384 исходных чанка, 16 777 216 входных ячеек |
| Один исходный чанк | 1 048 576 ячеек |
| Входные зависимости | 256 файлов, суммарно `512 МиБ` |
| Готовый файл | `96 МиБ`, в том числе до `12 МиБ` на индекс, `8 МиБ` на шаблон и `2 МиБ` на каталог |
| Один PNG | До `16 МиБ` для каждой записи, в том числе в старом каталоге версии 2 |
| Все PNG в каталоге версии 3 | До 64 записей и `32 МиБ` в сумме, сторона до 8192, всего до 16 777 216 пикселей (`64 МиБ` для `RGBA8`) |
| Общий шаблон | До 64 тайлсетов, 262 144 регионов, 256 визуальных слоёв, 256 объектных слоёв и 32 768 объектов |
| Готовые данные | 16 384 непустых чанка, суммарно 16 384 блока визуальных слоёв |
| Один готовый чанк | От 128 до 1 048 960 байт в зависимости от числа слоёв и ширины ячейки |
| Окно | До 1024 тайлов по каждой оси, 1 048 576 ячеек суммарно по визуальным слоям |
| Кэш проверенных чанков | По умолчанию `8 МиБ`, максимум `32 МиБ`, ноль отключает хранение |

[`ChunkMap::open_with_png_limit`] уменьшает суммарный бюджет PNG. Ноль запрещает
встроенные изображения. [`ChunkMap::open_with_atlas_limits`] дополнительно
ограничивает количество и суммарную площадь PNG, включая каталог версии 2.
Бюджет пикселей ограничивает площадь. Буферы декодера и текстуры, в том числе
16-битные, хост учитывает отдельно. Для совместимости у прежних методов
открытия версии 2 лимита площади нет.
При сборке `TiledImportLimits` по умолчанию допускает восемь тайлсетов.

[`ChunkLimits`] позволяет сократить бюджеты. [`ChunkStats::cache_bytes`]
учитывает байты записей в LRU. Отдельно расходуется память на индекс, общие
данные, сжатые PNG, одно чтение при промахе, служебные структуры и окна,
которыми владеет хост. Запись крупнее бюджета используется один раз. [`ChunkStats::read_bytes`]
показывает объём данных чанков за запрос без учёта открытия. Измерение двух
размеров карты и пустых областей можно повторить из корня репозитория.

```sh
cargo test --locked -p yuyib-tiled --release --test chunk_pack -- scale::fixed_window --nocapture
```
