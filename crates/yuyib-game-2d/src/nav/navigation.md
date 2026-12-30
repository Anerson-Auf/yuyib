## Навигация на активном этаже

Координаты маршрута задаются в клетках от левого верхнего угла карты.
Смещение карты в мире может быть отрицательным. Для правок в мировых
координатах есть [`crate::TileEdit2d::paint_world`].
Статус `CodeOnly`. Приложение само задаёт бюджет поиска и позиции
временных препятствий во время работы.

```rust
# use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
# use yuyib_assets::Assets;
# use yuyib_game_2d::{TileMapComposer2d, TileLevel2d, TileLevels2d};
use yuyib_game_2d::{TileNavGrid2d, TileNavOutcome2d, TileStamp2d};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
# let mut textures = Assets::new();
# let size = TextureSize::new(8, 8)?;
# let handle = textures.insert(Texture::new(size));
# let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
# let (map, collision) = TileMapComposer2d::new([5, 1], [8.0; 2], vec![region])?.build()?;
# let mut levels = TileLevels2d::default();
# levels.insert(TileLevel2d { id: "upper".into(), name: "Этаж".into(), map, collision })?;
levels.activate("upper")?;
let mut nav = TileNavGrid2d::from_active(&levels, Default::default())?;
let mut edit = levels.edit()?;
edit.paint([2, 0], TileStamp2d { tile: None, solid: true })?;
nav.apply_changes(&edit.commit()?)?;
assert!(!nav.is_walkable([2, 0]));

levels.undo()?;
nav.sync_active(&levels)?;
nav.set_obstacle(7, [2, 0])?;
nav.set_obstacle(9, [2, 0])?;
nav.remove_obstacle(7);
assert!(!nav.is_walkable([2, 0]));
nav.remove_obstacle(9);

let route = nav.find_path_active(&levels, [0, 0], [4, 0], 5)?;
assert!(matches!(route.outcome, TileNavOutcome2d::Found(path) if path.len() == 5));
assert_eq!(route.stats.processed, 5);
# Ok(())
# }
```

### Обновление снимка

- Передавайте результаты `commit`, `undo`, `redo` по порядку в [`Self::apply_changes`].
  Метод читает только клетки операции. Смена картинки или ориентации обновляет
  версию без записи в маску. Повтор последней правки безопасен.
- При пропуске правки метод вернёт `StaleChanges`, при другой регистрации или
  размере сетки вернёт `WrongLevel`. Снимок останется прежним.
  [`Self::sync_active`] применит последнюю операцию, если она продолжает версию
  снимка, иначе перечитает всю маску. Результат [`TileNavSync2d`] показывает объём работы.
- [`Self::find_path_active`] сверяет этаж перед поиском. Если этаж скрыт и
  активного уровня нет, вернётся `NoActiveLevel`. [`Self::find_path_bounded`]
  и [`Self::find_path`] читают уже подготовленный снимок.
- Каждый ID препятствия занимает одну клетку. Повторный `set_obstacle`
  перемещает его даже при полном лимите. Удаление последнего ID освобождает
  клетку, если в ней нет постоянной стены.
- Загрузка через [`TileLevels2d::restore_edits`] в ту же регистрацию сохраняет
  временные препятствия. В файл они не попадают. Смена этажа или загрузка
  нового набора карт даже с теми же ID очищает их при синхронизации.
  Число снятых препятствий возвращается в `cleared_obstacles`. Сначала
  синхронизируйте новый этаж, затем расставьте на нём препятствия.

### Бюджеты и результат

По умолчанию [`TileNavLimits2d`] разрешает 16 777 216 клеток и 65 536 ID.
Маска хранит один бит на клетку с округлением до целых слов по 64 бита.
Для 1024 × 1024 это 128 КиБ без учёта препятствий и поиска.
При превышении лимита возникает `CellLimit` или `ObstacleLimit`.
Старый [`Self::from_collision`] проверяет размер исходной маски без лимита
площади. Для смены этажей сразу используйте [`Self::from_active`].

A* идёт по четырём сторонам. `Found` содержит кратчайший путь с обоими
концами. `Unreachable` означает закрытый конец маршрута или исчерпанную
очередь. `BudgetExhausted` оставляет достижимость неизвестной. Выход за
карту даёт `OutOfBounds`. Бюджет `max_nodes` включает цель и устаревшие
записи очереди. Закрытое начало или цель распознаются без затрат, путь
из одной свободной клетки требует один узел. При нулевом бюджете очередь
не создаётся. [`TileNavStats2d`] показывает число обработанных и устаревших
записей, открытых клеток и пик размера очереди. Синхронизация этажа в
бюджет поиска не входит.

### Проверка

Первый пример сверяет 4096 одиночных правок с полной маской на карте
1024 × 1024. Следующие две команды запускают запись и чтение в разных
процессах. Для записи укажите имя нового файла.

```sh
cargo run --release --locked -p yuyib-game-2d --example dynamic_nav_2d
cargo run --release --locked -p yuyib-game-2d --example save_levels_2d -- write target/levels.ytlv
cargo run --release --locked -p yuyib-game-2d --example save_levels_2d -- read target/levels.ytlv
```
