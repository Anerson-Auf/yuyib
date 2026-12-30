# Конечные карты Tiled с PNG

[`decode_atlases_pack`] читает карту и сжатые PNG из одного буфера без
`source-import`. Статус `CodeOnly`. Изображения декодирует приложение.
Ключи из карты никогда не используются для доступа к файлам.

## Загрузка и привязка

Ограничьте размер файла через [`MAX_ATLASES_PACK_BYTES`] до чтения.
Для собственных бюджетов передайте [`AtlasPackLimits`] в
[`decode_atlases_pack_with_limits`]. Индексы тайлсетов и уникальных картинок
начинаются с нуля. Порядок картинок может отличаться от порядка тайлсетов.

```rust
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_tiled::cook::atlas::{MultiAtlasMap, decode_atlases_pack};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
# let bytes = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cooked-v1/finite.ypack"));
let MultiAtlasMap { map, atlases } = decode_atlases_pack(bytes)?;
assert_eq!(atlases.image_index(0), Some(1));
assert_eq!(atlases.image_index(1), Some(0));
let mut textures = Assets::new();
let mut handles = Vec::new();
for image in atlases.images() {
    let [w, h] = image.image_pixel_size;
    handles.push(textures.insert(Texture::new(TextureSize::new(w, h)?)));
}
let bindings = atlases.texture_bindings(&handles)?;
let bound = map.bind_textures_with_world_tile_size(&bindings, [8.; 2])?;
assert_eq!(bound.tile_map().regions()[0].texture(), handles[1]);
assert_eq!(bound.tile_map().regions()[3].texture(), handles[0]);
assert!(bound.collision().solid()[1]);
# Ok(())
# }
```

В примере для проверки геометрии хватает размеров текстур. Для отрисовки
декодируйте `image.png` с ограничением памяти, сверьте CRC и размеры,
загрузите пиксели и передайте дескрипторы в порядке `atlases.images()`.
`texture_bindings` вернёт по паре URI и дескриптора на тайлсет. При общей
картинке повторяется только дескриптор. `image_index(i)` возвращает номер
PNG для тайлсета `map.tilesets()[i]` или `None` для отсутствующего индекса.

## Сборка и проверка

С `source-import` функция `cook_atlases_pack(source, inputs, limits)` принимает
конечную ортогональную карту TMX или Tiled JSON, внешние TSX и TSJ и все PNG.
Передавайте ровно один `ImportSource` на каждый логический URI. Лишние,
повторные и пропущенные входы отклоняются. Одинаковые байты под разными
именами занимают в пакете одну запись. При сборке проверяются CRC блоков PNG.

Форматы `YPack` и YMAP остаются версии 1. В файле одна YMAP и по записи
на каждый уникальный PNG. Отпечатки в манифесте карты связывают изображения
с URI независимо от порядка записей. TSX и TSJ учитываются в манифесте,
текст документов в пакет не входит. Читатель проверяет диапазоны и контрольные
суммы, соответствие изображений тайлсетам, размеры и структуру PNG до
разворачивания слоёв. Он копирует сжатые данные после проверки всей карты.
Проверка целостности не устанавливает авторство пакета.

- До 64 тайлсетов и 128 входов зависимостей. Исходная карта и каждый вход
  до `16 МиБ`, зависимости суммарно до `64 МиБ` до объединения одинаковых PNG.
  Пределы импортёра также действуют.
- Заголовок занимает 12 байт. Индекс до `1 МиБ`, YMAP до `32 МиБ` и
  16 777 216 визуальных ячеек. Весь файл до `65 МиБ` плюс заголовок.
- До 64 уникальных PNG по `16 МиБ`, вместе до `32 МиБ`. Каждая сторона
  до 8192 пикселей, суммарная площадь до 16 777 216 пикселей. Срез файла,
  восстановленная карта и декодированные текстуры требуют отдельных буферов.

Для одного встроенного тайлсета остаются `cook_atlas_pack` и [`decode_atlas_pack`]
с прежним пределом [`MAX_PACK_BYTES`]. Новый читатель также принимает старые
пакеты с одним PNG, если изображение проходит проверку структуры и укладывается
в указанные выше бюджеты. Для бесконечной карты используйте [`super::chunks`].

## Пример из двух процессов

```sh
cargo run --locked -p yuyib-tiled --example pack_maps -- --atlases target/map-delivery
cargo run --locked -p yuyib-tiled --no-default-features --example load_maps -- --atlases target/map-delivery
```

Сборщик сверяет `finite.tmx` и `finite.tmj` из `tests/fixtures/chunk-atlases`.
Второму процессу нужен только `finite.ypack`. На сетке 4 × 2 используются
`wide.png` размером 16 × 8 и `tall.png` размером 10 × 19. У второго тайлсета
отступ и интервал по одному пикселю. Проверяются отражения, коллизия от
свойства тайла и отдельного слоя, открытый и перекрытый маршруты.
