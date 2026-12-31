# 2D: tilemaps and viewport culling

> **Статус** — Experimental. Карта и столкновения находятся в
> `yuyib::game_2d`, импорт и чтение пакетов — в `yuyib::tiled`.

## Когда использовать

Выберите `TileMap2d` для ортогональной сетки, где много клеток используют
одни и те же фрагменты текстур. Если нужен один персонаж, начните со
[Sprite2d](sprites-and-animation.md). Если хотите сразу ходить по карте,
[первый 2D-прототип](../tutorials/first-2d-playable.md) запускается с окном
на чистом клоне.

### Проверка импорта без окна

Запустите пример из корня репозитория.

```powershell
cargo run --locked -p yuyib --no-default-features --features two-d --example tiled_map_2d_smoke
```

PNG встроен в пример, а карты и внешние тайлсеты подключены при сборке
из `crates/yuyib/examples/fixtures/`. Устанавливать Tiled и искать
`demo_atlas.png` на диске не нужно. Сначала пример сравнит комнату из
JSON и TMX. Затем сдвинет камеру по бесконечной карте и выведет четыре
строки `camera=…` со статистикой чанков. Проверьте код выхода 0 и итоговую строку.

```text
tiled_map_2d_smoke OK: grid=4x3 layer=ground solid_tiles=10 objects=2 external_tsj=ok tmx=ok tsx=ok region=3x2 origin=(-2,-1) spawn=(16,16)
```

`4x3` — размер комнаты. `3x2` — размер выбранной области второй карты.
Оба размера указаны в клетках.

### Какие данные есть у приложения

| Что вы передаёте | Что включить у `yuyib` | Что делает приложение |
| --- | --- | --- |
| Собственная сетка и текстура | `two-d-runtime` | Создаёт `TileMap2d` из регионов и индексов |
| Исходная карта TMX, Tiled JSON или проект LDtk | `two-d` | Разбирает исходники, передаёт внешние зависимости и привязывает текстуры |
| Готовая карта `.ypack` | `two-d-runtime` | Читает пакет через `yuyib::tiled::cook` без импортёров исходных карт |
| Архив ZIP со связанными этажами из YPACK | `cooked-world` | Загружает подготовленный мир. Для работы также с исходниками есть `world-bundle` |

`two-d` включает `two-d-runtime`. Для своего окна добавьте `app`, для
Native UI — `ui`, который уже включает `app`. Cargo features выбирают код
сборки. Содержимое карты и PNG поставляет автор приложения.

Уточните, что вошло в `.ypack`. Например, `cook::atlas::decode_atlas_pack`
возвращает карту и сжатый PNG. Приложение декодирует изображение и сверяет
его размер. Пакет с одними данными карты потребует текстуры отдельно.
[Примеры сборки и чтения пакетов](https://github.com/Anerson-Auf/yuyib/blob/main/crates/yuyib-tiled/src/README.md)
показывают оба варианта.

## Модель данных

`TileMap2d::new(grid, tile_size, regions, tiles)` принимает размеры сетки
в клетках, размеры одной клетки в мировых единицах, список `TextureRegion`
и ровно `width × height` значений. Индекс клетки равен `row * width + column`.
`Some(0)` выбирает первый регион, `None` оставляет клетку пустой.
В `TileCollision2d` флаг `true` делает клетку твёрдой независимо от картинки.

В `fixtures/tiled_unit_room.json` первый тайлсет начинается с `firstgid = 1`.
Импортёр превращает GID `1` в `Some(0)`, а GID `0` в `None`. Для ручной
заливки одного слоя можно собрать сразу карту и сетку столкновений через
`TileMapComposer2d::new(grid, tile_size, regions)?.fill(Some(0)).build()?`.

### Почему extract, а не «renderer читает World»

Вызов `extract_tiles_2d` возвращает снимок команд рисования, который можно
проверить на CPU без открытого окна. В этом примере камера охватывает
две верхние клетки слева. Первая видна, вторая пуста и непроходима.
Ещё одна стена находится внизу справа за пределами камеры.

```rust,no_run
use yuyib::{
    assets::Assets,
    ecs::prelude::World,
    game_2d::{
        TileCollision2d, TileCollisionLimits, TileMap2d, TileViewport2d,
        extract_tile_collisions_2d, extract_tiles_2d,
    },
    two_d::{PixelPoint, Texture, TextureRegion, TextureSize},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let size = TextureSize::new(16, 16)?;
    let mut textures = Assets::<Texture>::new();
    let handle = textures.insert(Texture::new(size));
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;

    let grid = [3, 2];
    let cells = vec![Some(0), None, Some(0), Some(0), Some(0), Some(0)];
    let solid = vec![false, true, false, false, false, true];
    let map = TileMap2d::new(grid, [16.0, 16.0], vec![region], cells)?;
    let mut world = World::new();
    world.spawn((map, TileCollision2d::new(grid, solid)?));

    let view = TileViewport2d::new([0.0, 0.0], [32.0, 16.0])?;
    let visible = extract_tiles_2d(&mut world, view);
    assert_eq!(visible.len(), 1);

    let limits = TileCollisionLimits { max_rectangles: 2 };
    let walls = extract_tile_collisions_2d(&mut world, limits)?;
    assert_eq!(walls.len(), 2);
    Ok(())
}
```

Для такой проверки хватает метаданных `Texture`. Чтобы увидеть карту
в [игровой комнате](../tutorials/first-2d-playable.md), создайте сущность
через `profile.world_mut().spawn((map, collision))`. Поставьте изображение
с тем же handle в очередь через `profile.queue_texture(handle, image)?`.
[Game2dScene](game-2d-scene.md) сам извлекает видимые тайлы при отрисовке.

## Ключевые API

| API | Когда нужен |
| --- | --- |
| `TileViewport2d::new(origin, size)` | Левый верхний угол и положительный размер прямоугольника в мировых единицах. Ось Y направлена вниз |
| `extract_tiles_2d(&mut world, view)` | Возвращает `ExtractedTiles2d`. Метод `draws()` открывает список видимых тайлов |
| `extract_tiles_chunked_2d(&mut world, view, config)` | Обходит пересекающиеся с камерой чанки и возвращает `Result`. Задайте размер чанка в клетках и общий лимит видимых тайлов через `TileChunkConfig2d::new([32, 32], 4096)?` |
| `map.with_animation(animation)?` | Одна анимация для всех непустых клеток. Для разных анимаций по индексам регионов есть `with_region_animations` |
| `step_tile_map_animations_2d(&mut world, delta)` | Продвигает анимацию карт на `Duration` в собственном цикле |

Обе функции извлечения упорядочивают тайлы по слою, ID сущности, строке
и столбцу. При равном слое `Game2dScene` рисует тайлы перед обычными
спрайтами. Соседние команды с одной текстурой можно объединить без нарушения
порядка прозрачных объектов.

`Game2dProfile::step_animations` обновляет и спрайты, и тайлы.
`PlayableLoop2d::step` уже вызывает этот метод. Для того же интервала
повторно обновлять анимацию вручную не нужно.

## Import из Tiled / LDtk

1. Создайте `source` через `yuyib::assets::ImportSource::new("room.tmj", bytes)`.
   Для конечной карты вызовите `TiledMapImporter::default().import_map(source)?`.
   Внешние TSJ и TSX передаются через `import_map_with_external_tilesets`.
   Для проекта LDtk передайте его собственный `source` в
   `LdtkProjectImporter::default().import_project(source, None)?`.
   Для внешних `.ldtkl` есть `import_project_with_external_levels(source, None, &levels)`.
2. Возьмите `map` типа `ImportedTiledMap` из поля `asset` результата. Для одного тайлсета
   вызовите `map.bind_texture_with_world_tile_size(handle, [32.0, 32.0])?`.
   Для нескольких вызовите `map.bind_textures_with_world_tile_size(&textures, [32.0, 32.0])?`,
   где `textures` содержит пары `(&str, TextureHandle)` с URI изображений из карты.
3. Сохраните результат привязки в `bound`. Вызов `bound.into_parts()` вернёт
   `Vec<TileMap2d>`, одну сетку `TileCollision2d`
   и слои объектов. По умолчанию каждый видимый тайловый слой получает свой
   номер в порядке документа. Что делать с объектами `player_spawn` и `portal`,
   решает игра.

Бесконечную карту можно читать прямоугольниками через `import_region`
или по мере движения камеры через `TiledMapStream`. `tile_origin()` хранит
начало выбранной области в клетках, в том числе отрицательное. Для данных
тайлов в base64 поддерживаются zlib, gzip и zstd. Подробности и ограничения
собраны в [руководстве по слоям и областям Tiled](tiled-layers.md).

### Ферма с окном

**Только при наличии стороннего набора графики.** Пример `two_d_tiled_playable`
включает карту `crates/yuyib/examples/fixtures/tiled_farm_spring.json`,
но пять изображений фермы в Git отсутствуют. Это отдельные файлы PNG.
Проверьте все пути относительно корня репозитория, включая регистр и пробелы.

| Путь | Что читает пример |
| --- | --- |
| `for_tests/2d/Tileset/Tileset Spring.png` | Атлас 192 × 320 пикселей с клетками 16 × 16 |
| `for_tests/2d/Character/Idle.png` | Кадры 32 × 32, три ряда по четыре кадра |
| `for_tests/2d/Character/Walk.png` | Кадры 32 × 32, три ряда по шесть кадров |
| `for_tests/2d/Objects/House.png` | Прямоугольник 72 × 100 от пикселя (148, 0) |
| `for_tests/2d/Objects/Maple Tree.png` | Прямоугольник 32 × 48 от пикселя (96, 0) |

Пути заданы в `asset_root()` и `create_demo()` относительно
`CARGO_MANIFEST_DIR` пакета `yuyib`. Передать каталог аргументом запуска
нельзя. Без первого PNG программа выведет `missing for_tests/2d pack`
и завершится с кодом 1 до открытия окна. Запускайте пример, когда все
пять файлов на месте.

```powershell
cargo run --locked -p yuyib --no-default-features --features app,two-d --example two_d_tiled_playable
```

В терминале появится строка `tiled farm: …`, в окне — ферма.
Идите к дому клавишами `WASD` или стрелками. Нажмите `E` у двери для входа
и ещё раз у выхода для возвращения. Для завершения закройте окно.

## Collision path

Разместите `TileCollision2d` вместе с `TileMap2d` на одной сущности.
Для слоёв с общей сеткой достаточно одного компонента столкновений на слое
с правильным началом координат. В примере фермы это первый слой.
Учитывайте `map.position`, если сдвигаете карту.

`extract_tile_collisions_2d` выдаёт прямоугольники AABB в мировых координатах
независимо от видимости тайлов. При превышении `max_rectangles` вы получите
ошибку. Для игры с видом сверху используйте
[KinematicSpriteController2d](tilemap-kinematic-physics.md), для платформера
с Rapier доступен `PlatformerPlayable2d` с feature `character-2d`.

## Limits & Caveats

- Для импорта Tiled используйте ортогональную карту с порядком `right-down`.
  Изометрические и шестиугольные сетки этот импортёр не принимает.
- Регионы одного `TileMap2d` могут ссылаться на разные текстуры.
  Для каждого используемого handle подготовьте пиксели.
- Обход по чанкам ограничивает работу с уже загруженной картой на CPU.
  Загрузка новых областей и загрузка текстур на GPU управляются отдельно.
  Если превышен бюджет тайлов, `extract_tiles_chunked_2d` возвращает
  `TileChunkExtractError::DrawLimitExceeded`.

## См. также

- [Столкновения и движение по карте](tilemap-kinematic-physics.md)
- [Game2dScene](game-2d-scene.md)
- [Первый 2D-прототип](../tutorials/first-2d-playable.md)
- [Уровни и редактирование карт](levels-2d.md)
