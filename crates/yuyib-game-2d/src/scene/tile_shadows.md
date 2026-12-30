## Тени от активного этажа

Статус `CodeOnly`. Приложение задаёт освещение и вызывает отрисовку, данных
о свете в карте и редакторе нет. Достаточно стандартных фич `yuyib-game-2d`.
Добавьте [`crate::TileQueryCache2d`] к сущности с [`crate::TileLevels2d`]
или парой [`crate::TileMap2d`] и [`crate::TileCollision2d`].

```rust
# use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
# use yuyib_assets::Assets;
# use yuyib_ecs::prelude::World;
# use yuyib_game_2d::{TileMapComposer2d, TileLevel2d, TileLevels2d};
# use yuyib_render::RenderViewport;
# fn main() -> Result<(), Box<dyn std::error::Error>> {
# let mut assets = Assets::new();
# let size = TextureSize::new(1, 1)?;
# let handle = assets.insert(Texture::new(size));
# let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
# let (map, collision) = TileMapComposer2d::new([64; 2], [4.0, 3.0], vec![region])?.build()?;
# let mut levels = TileLevels2d::default();
# levels.insert(TileLevel2d { id: "A".into(), name: "Этаж".into(),
#     map: map.with_position([-128.0, -96.0]), collision })?;
# let mut world = World::new();
use yuyib_game_2d::{Game2dScene, TileQueryCache2d, TileStamp2d};
use yuyib_render_2d::{Camera2d, Lighting2d, PointLight2d};

levels.activate("A")?;
let id = world.spawn((levels, TileQueryCache2d::default())).id();
let mut scene = Game2dScene::default();
*scene.camera_mut() = Camera2d::new([32.0, 0.0], 2.0);
let lights = [PointLight2d::new([-16.0, 0.0], 96.0, [1.0; 3])];
let light = Lighting2d::new([0.125; 3], &lights, &[]);
let view = RenderViewport::new(0, 0, 128, 72)?;
let open = scene.extract_lit_snapshot(&mut world, view, light)?;
{
    let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
    let mut edit = levels.edit()?;
    edit.fill_rect([30, 31, 1, 2], TileStamp2d { tile: None, solid: true })?;
    edit.commit()?;
}
let closed = scene.extract_lit_snapshot(&mut world, view, light)?;
assert_eq!(open.shadows().occluders, 0);
assert_eq!(closed.shadows().rebuilt_chunks, 2);
assert_eq!(closed.lighting_stats().shadow_pairs, 2);
# Ok(())
# }
```

В кадре вызовите `scene.render_lit(frame, &mut world, light)?`. Для нескольких
видов заранее извлеките снимки с нужными камерами, этажами и областями цели.
Потом вызовите `scene.draw_lit_snapshot(frame, &closed)?` в той же области,
включая её смещение. Изменения мира и камеры на готовый снимок не влияют.
Текстуры по его идентификаторам должны оставаться доступными в сцене.
Интерфейс рисуйте после света. Обычный `scene.render` оставляет мир без освещения.

### Как обновляются стены

- Сцена учитывает маску камеры, видимость карты и выбранный этаж.
  Тени отбрасывают все твёрдые клетки, включая пустые плитки. Координаты
  совпадают с коллизиями, ось Y идёт вниз. Визуальный параллакс стену не сдвигает.
- Клип света задаётся в абсолютных пикселях цели. Запрос охватывает участок
  от источника до клипа в пределах радиуса. Сохраняйте в списке источники,
  которые освещают кадр из-за его границы. Стена на пути тоже может быть за кадром.
- Первый запрос строит индекс масок. Его можно подготовить при загрузке через
  `TileQueryCache2d::rebuild`. Правку, отмену или повтор следующая выборка
  подхватывает автоматически. Между несколькими правками передавайте каждый
  `TileChanges2d` в `apply_changes` индекса. Пропуск нескольких правок или смена
  сетки приводит к полному построению индекса выбранной карты.
- Изменение твёрдости удаляет прямоугольники только затронутых чанков.
  Следующая выборка заново собирает их из битовых строк 32 × 32.
  Внутри чанка объединяются непрерывные стены с точно представимыми границами.
  Тот же алгоритм использует адаптер Rapier. Сдвиг карты сбрасывает мировые
  границы. На индекс хранится до 65 536 прямоугольников, затем старые записи
  вытесняются и при следующем обращении вычисляются заново.

### Бюджеты и отказ

| Работа | По умолчанию | Потолок |
| --- | ---: | ---: |
| Пары источников и чанков до отсева | 16 384 | 65 536 |
| Пары источников и прямоугольников до отсева | 131 072 | 1 048 576 |
| Источники на вид | 64 | 128 |
| Явные и выбранные стены вместе | 2 048 | 4 096 |
| Пары источников и стен на GPU | 4 096 | 16 384 |
| Оценка числа пиксельных тестов | 134 217 728 | 536 870 912 |

Первые два лимита задаёт `scene.set_tile_shadow_limits`, остальные задаёт
`Lighting2d::budget`. Ноль запрещает соответствующую работу. Дополнительно
действуют лимиты каждого индекса, по умолчанию 16 777 216 клеток, 65 536 чанков
на карту, 16 384 чанка на прямоугольник запроса одного источника.
У света до 65 536 экранных блоков 32 × 32 пикселя на вид и 16 непустых
проходов за кадр на рендерер. Белый фон или пустой клип пропускают проход.

`LitSceneError2d::MissingCache` указывает сущность без индекса в зоне света.
`Cache` содержит ошибку конкретной карты. При `Lighting(BudgetExceeded)`
доступны вид работы, требуемое число и предел. Снимок не обрезается.
`Incomplete` сообщает о недостающих текстурах или превышении бюджета партий.
Цвет цели остаётся прежним. Уже загруженные текстуры и заполненный индекс
можно использовать при повторе.

### Воспроизведение

```powershell
cargo +1.101.0 run --locked --release -j 1 -p yuyib-game-2d --example tile_shadows_2d
cargo +1.101.0 test --locked -j 1 -p yuyib-game-2d --lib cache::tests::tile_shadows -- --test-threads=2
cargo +1.101.0 test --locked -j 1 -p yuyib-game-2d --test lit_scene_offscreen --example tile_shadows_2d -- --ignored --test-threads=2
```

С аргументами `-- --capture НОВЫЙ_КАТАЛОГ` пример сохраняет десять PNG.
Для шести кадров 128 × 72 эталоном служит каждая стена карты 65 × 65 без
индекса. Кадры карты 1024 × 1024 должны совпасть с ним побайтно. Проверяются
открытие, отмена, повтор, переход на другой этаж и возврат. Отдельные кадры
проверяют обычный вывод, два вида и участок 120 × 64 в режиме 1920 × 1080.
В большом кадре 43 200 тайлов и один спрайт занимают одну партию, свет ещё
один вызов. Для двух ламп читаются четыре чанка теней, правка обновляет два.

Пример измеряет на CPU извлечение снимка 128 × 72 с 192 тайлами и спрайтом,
обновление индекса по двум клеткам и подготовку света. После 128 прогревов
берутся медиана и p95 за 1024 повтора. Начальная индексация, изменение истории,
загрузка текстур, отправка команд и чтение пикселей остаются вне замера.
