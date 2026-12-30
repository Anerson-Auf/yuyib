# Объекты Tiled в yuyib-tiled

В ортогональных картах JSON и TMX объектный слой поддерживает точки, прямоугольники, эллипсы, полигоны, открытые ломаные и тайлы с GID. Пример читает парные файлы карт с внешними TSJ и TSX, сверяет результаты и создаёт `Sprite2d` без окна.

```sh
cargo run --locked -p yuyib-tiled --example tiled_objects
```

## Из карты в координаты мира

Хост передаёт байты и дескрипторы текстур. Пример использует два атласа. Размер ячейки карты составляет 8×16 пикселей, размер ячейки мира составляет 16×8 единиц. Поэтому координаты X удваиваются, а Y делятся пополам.

```rust
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{Assets, ImportSource};
use yuyib_tiled::{ExternalTilesetBytes, TiledMapImporter};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let map = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/objects/trail.tmj"));
    let tsj = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/objects/signs.tsj"));
    let imported = TiledMapImporter::default().import_map_with_external_tilesets(
        ImportSource::new("trail.tmj", map),
        &[ExternalTilesetBytes::new("signs.tsj", tsj)],
    )?;
    let mut textures = Assets::<Texture>::new();
    let ground = textures.insert(Texture::new(TextureSize::new(16, 16)?));
    let signs = textures.insert(Texture::new(TextureSize::new(28, 10)?));
    let bound = imported.asset.bind_textures_with_world_tile_size(
        &[("ground.png", ground), ("signs.png", signs)],
        [16.0, 8.0],
    )?;
    let objects = bound.object_layers()[0].objects();
    let route = bound.object_world_polyline(&objects[0]).ok_or("route")?;
    assert_eq!(route.len(), 3);
    let sign = bound.tile_object_sprite(&objects[1], 1).ok_or("sign")?;
    assert_eq!(sign.position, [36.0, 11.25]);
    assert_eq!(sign.region.texture(), signs);
    Ok(())
}
```

## Координаты и привязки

- `position_px()` возвращает начало ломаной или точку привязки тайла с учётом смещений групп и слоя. Для `import_region` и `stream` координаты отсчитываются от начала окна. Для размещения в мире прибавьте `tile_origin()`, умноженный по осям на размер тайла в мире.
- `TiledObjectShape2d::Polyline` хранит вершины относительно начала объекта. Только соседние вершины образуют отрезки. В окно попадает вся ломаная, если хотя бы один отрезок пересекает его. Левая и верхняя границы входят в окно. Итератор `object_world_polyline()` сохраняет порядок вершин.
- `TiledObjectShape2d::Tile` хранит очищенный GID, индекс региона общего атласа, привязку и флаги H/V/D. Четвёртый старший бит отбрасывается. Поддерживаются все девять значений `objectalignment`. По умолчанию точка привязки находится в левом нижнем углу.
- Для тайла `size_px()` даёт размер объекта. Нулевая или пропущенная ширина либо высота берётся из тайлсета независимо по каждой оси. `bounds_px()` возвращает левый верхний угол и размер отрисованного изображения с учётом `tileoffset`, `fillmode` и диагонального отражения. `object_world_rect()` возвращает центр и размер этих границ в мире.
- Скрытые объекты доступны через `object_layers()`. Метод `tile_object_sprite()` создаёт спрайт видимого тайла по исходному региону. Слой отрисовки выбирает хост. Ему доступны `visual_layers_before()` и `parallax()`. Объекты не заполняют сетку коллизий.

## Ограничения

В тестовых файлах указан формат Tiled 1.10. Поддерживаются атласы с сеткой, `stretch` и `preserve-aspect-fit`. Отдельный атлас объектов может иметь собственный размер тайла и смещение. Для ячеек тайлового слоя размер должен совпадать с сеткой карты, а смещение тайлсета должно быть нулевым.

Ломаная содержит от 2 до 64 вершин, полигон от 3 до 64. По умолчанию документ ограничен 4 МиБ, слой содержит до 4 096 объектов. При увеличении `max_objects_per_layer` действует предел 16 384 объектов. Глубина групп ограничена 16 уровнями. Неизвестный GID, конфликт фигур, переполнение координат, поворот объекта, текст, капсулы и шаблоны вызывают ошибку.

Справка Tiled по [объектам](https://doc.mapeditor.org/en/stable/manual/objects/), [TMX](https://doc.mapeditor.org/en/stable/reference/tmx-map-format/), [JSON](https://doc.mapeditor.org/en/stable/reference/json-map-format/) и [флагам GID](https://doc.mapeditor.org/en/stable/reference/global-tile-ids/).
