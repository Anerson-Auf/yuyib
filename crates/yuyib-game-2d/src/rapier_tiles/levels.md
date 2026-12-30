## Стены активного этажа

Статус `CodeOnly`. Приложение владеет миром и выбирает момент синхронизации.
Включите фичу `rapier2d` у `yuyib-game-2d`. По умолчанию она выключена.
Выберите карту в [`TileLevels2d`], создайте одну привязку и обновляйте её
до запросов и шага симуляции.

```rust
# use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
# use yuyib_assets::Assets;
# use yuyib_game_2d::{TileMapComposer2d, TileLevel2d, TileLevels2d};
use yuyib_game_2d::{TileRapier2d, TileStamp2d};
use yuyib_physics::{DynamicsBackend2d, DynamicsWorldConfig2d, RapierDynamicsWorld2d};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
# let mut textures = Assets::new();
# let size = TextureSize::new(8, 8)?;
# let handle = textures.insert(Texture::new(size));
# let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
# let (map, collision) = TileMapComposer2d::new([64, 32], [2.0, 1.5], vec![region])?.build()?;
# let mut levels = TileLevels2d::default();
# levels.insert(TileLevel2d { id: "lower".into(), name: "Этаж".into(),
#     map: map.with_position([-64.0, -24.0]), collision })?;
let mut world = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz())?;
let mut walls = TileRapier2d::default();
levels.activate("lower")?;
walls.sync_active(&mut world, &levels)?;

let mut edit = levels.edit()?;
edit.fill_rect([32, 16, 3, 5], TileStamp2d::filled(0, true))?;
let delta = edit.commit()?;
let work = walls.apply_changes(&mut world, &levels, &delta)?;
assert_eq!((work.updated_chunks, work.inserted_colliders), (1, 1));
world.step(None)?;

levels.undo()?;
walls.sync_active(&mut world, &levels)?;
assert_eq!(walls.collider_count(), 0);
levels.redo()?;
walls.sync_active(&mut world, &levels)?;
assert_eq!(walls.collider_count(), 1);
walls.release(&mut world)?;
# Ok(())
# }
```

- Маска `TileCollision2d` задаёт стены даже у клеток без текстуры. Координаты
  отсчитываются от `map.position`, ось Y направлена вниз. Границы клеток
  совпадают с [`crate::build_tile_static_colliders_2d`].
  Камера, параллакс и ориентация текстур на стены не влияют.
- Каждый непустой чанк 32 × 32 даёт одно неподвижное тело. Сплошные участки
  строки расширяются по вертикали, пока сохраняются точные границы в `f32`.
  У тела отдельный коллайдер на каждый прямоугольник. Позиция тела равна нулю,
  смещения заданы на коллайдерах. Замена чанка аннулирует прежний ID тела.
- Луч и кинематическое движение учитывают новые стены сразу. Контакты и реакцию
  динамических тел вычисляет следующий `step`. Приложение само выбирает свободное
  место для входа на другой этаж и задаёт направление гравитации.
- Вызывайте `apply_changes` сразу после каждой операции. Повтор текущей операции
  безопасен. `WrongLevel` указывает на чужую регистрацию, `StaleChanges` на
  несовпадение версий. `sync_active` автоматически подхватывает последнюю правку.
  При пропуске операций, переходе или загрузке заново созданных карт он читает
  весь выбранный этаж. Визуальная правка только продвигает версию.
- Ошибка оставляет в мире предыдущие стены. Уже выполненный `commit` карты
  сохраняется. Обработайте отказ до продолжения движения. Если выбор снят,
  `NoActiveLevel` сохраняет старую привязку. Для снятия стен и перед удалением
  компонента из работающего мира вызовите `release`. Вызов с другим экземпляром
  мира вернёт `Physics(WrongWorld)`.

### Бюджеты

[`TileRapierLimits2d`] по умолчанию ограничивает площадь 16 777 216 клетками,
таблицу 65 536 чанками и результат 65 536 прямоугольниками. Ошибки
`CellLimit`, `ChunkLimit` и `ColliderLimit` соответственно. У одной правки
до 262 144 записей и 1024 чанков с изменённой маской. После `EditLimit`
или `DirtyChunkLimit` доступна явная полная загрузка `rebuild_active`.
Границы должны оставаться различимыми в `f32` и лежать в пределах ±1 048 576.
Ошибка геометрии карты даёт `InvalidBounds`.

Все наборы [`RapierFixedChunks2d`] одного мира вместе занимают до 131 072
живых прямоугольников. Вместе с уже снятыми до очередного шага предел
составляет 262 144. `Physics(StepRequired)` сохраняет действующий набор.
Выполните шаг со старой геометрией и повторите ту же операцию.
Текстуры, история и копия сетки в привязке не хранятся.

### Проверка

```sh
cargo run --locked --release -p yuyib-game-2d --features rapier2d --example rapier_tiles_2d
cargo test --locked --release -p yuyib-game-2d --features rapier2d --lib -- --ignored rapier_tiles
```

Пример измеряет первую загрузку карты 1024 × 1024 и отдельно 1024 локальных
обновления после 128 шагов прогрева. В замер локальной правки входят проверка
версий, сборка одного чанка и замена в Rapier. Операции истории, луч и шаг
симуляции выполняются за пределами замера. Медиана и p95 относятся к этому
запуску. Нагрузочные тесты заполняют очередь на шахматной маске из 512 стен
и проверяют две заливки по 262 144 клетки.
