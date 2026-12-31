# 2D: движение sprite и столкновения с tilemap

> **Статус:** Experimental  
> **Crate:** yuyib::game_2d  
> **Основа:** yuyib::physics::resolve_kinematic_aabb_2d

`yuyib-game-2d` переводит рядовой `TileCollision2d` в обычные неизменяемые
`StaticAabb2d`. Базовый решатель оперирует геометрией в единицах игры.
Для примеров достаточно флага `two-d-runtime` у `yuyib`.

## Готовый контроллер персонажа

Для top-down игры обычно не нужно вручную умножать оси WASD на скорость,
строить AABB и записывать позицию назад в `Sprite2d`. Положите рядом со
sprite `KinematicSpriteController2d` и на каждом fixed tick вызовите одну
функцию:

~~~rust
use std::time::Duration;
use yuyib::game_2d::{
    KinematicSpriteController2d, SpriteMoveInput2d,
    TileKinematicAabbLimits2d, step_kinematic_sprite_controller_2d,
};

let player = world.spawn((
    sprite,
    KinematicSpriteController2d::new([20.0, 30.0], 220.0)?,
)).id();

// Клавиатура, gamepad или сеть приводятся приложением к одной смысловой оси.
let input = SpriteMoveInput2d::new([right - left, down - up])?;
let step = step_kinematic_sprite_controller_2d(
    &mut world,
    player,
    input,
    Duration::from_millis(16),
    TileKinematicAabbLimits2d::new(4_096)?,
)?;
assert_eq!(step.actor, player);
# Ok::<(), Box<dyn std::error::Error>>(())
~~~

Диагональ автоматически нормализуется: две зажатые клавиши не ускоряют
персонажа. Контроллер читает пары `TileMap2d` и `TileCollision2d`. На сущности
с `TileLevels2d` приоритет получает активный этаж. Без активного этажа
такая сущность пропускается. Ввод, время шага и камеру задаёт игра.

Полный runnable пример: `cargo run -p yuyib --example two_d_tile_playground`.
Он показывает один atlas, animation, camera follow, WASD/стрелки и стены.

## Индекс для большой карты

Добавьте `TileQueryCache2d` рядом с картой и её маской столкновений
либо рядом с `TileLevels2d`. Компонент нужен на источнике тайлов.
На сущности персонажа он не ускорит запросы.

```rust
use yuyib::game_2d::{TileQueryCache2d, TileCollisionLimits, TileViewport2d,
    extract_tile_collisions_in_2d};

let level = world.spawn((map, collision, TileQueryCache2d::default())).id();
let area = TileViewport2d::new([0.0, 0.0], [128.0, 64.0])?;
let hits = extract_tile_collisions_in_2d(&mut world, area, TileCollisionLimits::default())?;
let stats = world.get::<TileQueryCache2d>(level).unwrap().stats();
println!("{} hits, {} chunks visited", hits.len(), stats.visited_chunks);
# Ok::<(), Box<dyn std::error::Error>>(())
```

| Запрос | С индексом | Без индекса |
|---|---|---|
| `step_kinematic_sprite_controller_2d` и `resolve_kinematic_tilemap_aabb_2d` | Область всего перемещения AABB, включая контактный зазор | Все твёрдые клетки карты |
| `extract_tile_collisions_in_2d` | Пропускаются пустые блоки и строки в области | Читается прямоугольник клеток в области |
| `extract_tile_collisions_2d` | Все твёрдые клетки, с обходом по индексу | Все твёрдые клетки, с обходом по карте |

При запросе области касание границы без пересечения не считается.
Камера, параллакс и видимость на коллизии не влияют.
Кэш хранит маски занятости, список кандидатов строится для каждого движения.
При нескольких картах можно включать индекс выборочно. У всех источников
общий бюджет кандидатов, порядок равных контактов определяется сущностью,
строкой и столбцом.

По умолчанию индекс строится при первом запросе. Чтобы вынести эту работу
из первого кадра, вызовите `rebuild` заранее. Одну правку активного этажа
следующий запрос учтёт автоматически. Если вносите несколько правок подряд,
передавайте каждую в `apply_changes`. Пропущенные правки приводят к полному
перечитыванию сеток.

Стоимость первого построения и последующих правок видна через `stats()`.
Накопительные счётчики `rebuilds`, `patched_cells` и `visited_chunks`
удобно сравнивать до и после шага. Чтобы сохранять блоки при смене этажей,
задайте бюджет в `TileQueryCache2d::retaining`. Сверх активной карты
хранится до 16 карт и 65 536 блоков. При нехватке места первым вытесняется
индекс карты, к которой дольше всего не обращались. См. также
[лимиты карты](../reference/limits-and-compatibility.md#текущие-2d-limits)
и [измерение правок](map-edits-2d.md).

```powershell
cargo run --locked -p yuyib-game-2d --example tile_cache_2d
```

## Средний уровень: один запрос движения

Если actor не является `Sprite2d`, либо его размер зависит от состояния,
используйте adapter напрямую. Он превращает текущую ECS-карту в colliders и
возвращает контакты с координатами tile:

~~~rust
use yuyib::game_2d::{
    TileKinematicAabbLimits2d, resolve_kinematic_tilemap_aabb_2d,
};
use yuyib::physics::{Aabb2d, Vec2};

let actor_box = Aabb2d::new(Vec2::new(6.0, 8.0))?;
let move_result = resolve_kinematic_tilemap_aabb_2d(
    &mut world,
    Vec2::new(20.0, 30.0),
    actor_box,
    Vec2::new(4.0, 0.0),
    TileKinematicAabbLimits2d::new(4_096)?,
)?;

for contact in move_result.contacts() {
    println!(
        "hit map {:?}, tile ({}, {})",
        contact.tile.entity, contact.tile.column, contact.tile.row
    );
}
# Ok::<(), Box<dyn std::error::Error>>(())
~~~

Результат содержит `final_center`, реально применённый `applied_delta` и
контакты с tile в детерминированном порядке X sweep, затем Y sweep. Координаты
tile растут вправо/вниз; позиция map — её верхний левый угол. Не существует
неявного перевода «пиксели в метры»: единицу мира выбирает игра.

## Низкий уровень: snapshot и общий physics solver

Используйте `extract_tile_collisions_2d`, если игра сама кэширует snapshot,
фильтрует пространство или применяет иной solver. Передайте результат в
`build_tile_static_colliders_2d`; порядок сохраняется, а ключи общих
`StaticAabb2d` идут подряд. `TileStaticCollider2d::source()` связывает physics
box обратно с entity/row/column.

Ключ коллайдера — позиция в текущем снимке. Сохраняйте координаты и
идентификатор карты, если нужен повторный поиск клетки.

## Лимиты и ошибки

`TileKinematicAabbLimits2d::new(max_static_colliders)` отклоняет ноль.
Один предел действует при извлечении, преобразовании в `StaticAabb2d`
и движении. При ошибке частичный результат не выдаётся.

| Вариант `TileKinematicAabbError2d` | Что проверить |
|---|---|
| `Extraction(TileCollisionExtractError::Cache(_))` | Геометрию, размер маски и бюджет `TileCacheLimits2d`. Сократите область запроса или измените бюджет индекса |
| `Extraction(TileCollisionExtractError::LimitExceeded { .. })` | Число кандидатов по всем картам. Добавьте индекс на большие карты или увеличьте предел |
| `SnapshotLimitExceeded` | Размер переданного вручную снимка |
| `InvalidTileCollider` | Координаты и размеры клетки, указанные в ошибке |
| `Physics` | В частности, проверьте старт внутри препятствия. Контроллер не выталкивает персонажа автоматически |

Проход по X, затем по Y поддерживает скольжение вдоль стен.
Для прыжков и односторонних платформ используйте `PlatformerController2d`
с флагом `character-2d`. Для динамических тел есть
[адаптеры Rapier](../reference/limits-and-compatibility.md#physics-limits).
Низкоуровневые запросы описаны в [Physics](physics.md), подготовка карты
и отрисовка в [Tilemaps](tilemaps.md).
