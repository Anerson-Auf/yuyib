Цикл движения сверху для [`Game2dProfile`] с независимым миром Rapier и шагом 60 Гц.

Путь `CodeOnly` доступен с `character-2d`. Включать `yuyib-game-2d/rapier2d`
для этого контроллера не требуется. Позиции карты, спрайта, камеры и физики
используют общие единицы. X растёт вправо, Y вниз. Масштаб задаёт камера.

```rust
use std::time::Duration;
use yuyib_game_2d::Game2dSceneConfig;
use yuyib_physics::{CastShape2d, TopDownMoveStatus2d};
use yuyib_profile_2d::{CameraFollow2d, Game2dProfile, TopDownPlayableDesc2d};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut profile = Game2dProfile::new(Game2dSceneConfig::default());
let actor = profile.world_mut().spawn_empty().id();
let shape = CastShape2d::Circle { radius: 0.25 };
let mut desc = TopDownPlayableDesc2d::new(actor, [0.0, 0.0], shape);
desc.camera = CameraFollow2d::new().with_base_pixels_per_unit(32.0);
let mut player = profile.spawn_top_down(desc)?;
let wall = player.dynamics_mut().insert_fixed_cuboid([0.6, 0.0], [0.25, 4.0])?;

player.set_external_move_axis([1.0, 1.0])?;
let frame = player.step(&mut profile, Duration::from_nanos(33_333_333))?;
assert_eq!(frame.ticks.len(), 2);
assert_eq!(frame.ticks[1].status, TopDownMoveStatus2d::Slid);
assert_eq!(frame.ticks[1].hits[0].body, wall);

player.dynamics_mut().set_translation(wall, [0.6, 10.0])?;
player.clear_external_move_axis();
let _ = player.step(&mut profile, Duration::from_nanos(16_666_667))?;
assert_eq!(player.pose(&profile)?.velocity, [0.0, 0.0]);
# Ok(())
# }
```

## Ввод и кадр

Передавайте события окна в [`Self::handle_window_event`]. WASD и стрелки
объединяются с внешним вводом по большей абсолютной величине каждой оси.
Длина результирующего вектора ограничена единицей. При потере фокуса
сбрасываются обе группы ввода. Все такты кадра используют один снимок.

Для точного хронометража передавайте разность соседних меток времени.
Накопитель считает доли такта с разрешением 1/65 536 и переносит остаток.
У интервалов, кратных половине такта, учитывается округление меток до
наносекунд. Физический шаг всегда равен 1/60 секунды.

Вызывайте [`Self::step`] с прошедшим временем один раз за кадр симуляции.
Каждый такт сначала проверяет перемещение кинематического тела, затем
продвигает его мир Rapier один раз, обновляет [`TopDownPose2d`], анимации
профиля, [`Sprite2d`] при наличии и камеру. Смещение после контакта определяет
скорость, угол и упреждение камеры. Флаг `rotate_sprite` поворачивает только
спрайт. Для `CapsuleY` полувысота задаёт половину расстояния между центрами
закруглений. Полная высота равна `2 * (half_height + radius)`.

Вызывайте `player.render(&mut profile, frame)` по мере необходимости.
Границы камеры учитывают размер текущей области рисования. Повторный
рендер не продвигает время и не сбрасывает сглаживание.

## Перенос между этажами

Передайте в [`Self::relocate`] новую позицию центра актёра в мировых единицах и
[`CollisionGroups2d`] целевого этажа. Препятствия обоих этажей могут находиться
в одном мире. У каждого коллайдера задайте группы явно. Значение `all()`
по умолчанию подходит для общей стены. Карту, выбранный слой и видимость
переключайте в вызывающем коде только после успешного переноса.

```rust
use yuyib_game_2d::Game2dSceneConfig;
use yuyib_physics::{CastShape2d, CollisionGroups2d, TopDownMoveError2d};
use yuyib_profile_2d::{Game2dProfile, TopDownPlayableDesc2d, TopDownPlayableError2d};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut profile = Game2dProfile::new(Game2dSceneConfig::default());
let actor = profile.world_mut().spawn_empty().id();
let mut desc = TopDownPlayableDesc2d::new(actor, [0.0; 2], CastShape2d::Circle { radius: 0.25 });
desc.groups = CollisionGroups2d::new(1, 1);
let mut player = profile.spawn_top_down(desc)?;
let upper = CollisionGroups2d::new(2, 2);
let destination = [4.0, -3.0];
let obstacle = player.dynamics_mut().insert_dynamic_ball(destination, 0.25)?;
player.dynamics_mut().set_collision_groups(obstacle, upper)?;
assert!(matches!(
    player.relocate(&mut profile, destination, upper),
    Err(TopDownPlayableError2d::Relocation(TopDownMoveError2d::DestinationBlocked {
        body, ..
    })) if body == obstacle
));
player.dynamics_mut().set_translation(obstacle, [6.0, -3.0])?;
let pose = player.relocate(&mut profile, destination, upper)?;
assert_eq!(pose.position, destination);
# Ok(())
# }
```

- Проверяется только место прибытия. Касание или пересечение с любым
  подходящим препятствием блокирует переход. Динамические тела учитываются
  в текущей позиции, датчики при `motion.include_sensors`. Сам актёр исключён.
- Запрос расходует одну итерацию с лимитами `motion.max_nodes` и
  `motion.max_candidates`. При неполной проверке возвращается ошибка бюджета.
  При нескольких пересечениях возвращается тело с наименьшей парой
  `(index, generation)`.
- При отказе сохраняются группа, позиция, ввод, скорость, остаток времени и
  состояние камеры. При успехе сохраняются сущность, тело, угол и удерживаемый
  ввод. Скорость и остаток такта сбрасываются. Поза, спрайт и включённая
  камера обновляются сразу, без сглаживания перехода, шага мира или анимации.
  Следующий вызов `step` должен получить только время после перехода.

## Владение и отказы

Один живой цикл на профиль. После его удаления можно создать следующий,
последняя поза остаётся в ECS. Через [`Self::dynamics_mut`] меняйте препятствия
между кадрами. Оставьте шаг мира, кинематическую цель актёра и продвижение
анимаций этому циклу. Для внешнего владельца симуляции используйте
[`RapierDynamicsWorld2d::move_kinematic_top_down`] напрямую.

- Скорость конечна и неотрицательна. Радиус и полувысота положительны.
  Начальная и конечная фигуры должны помещаться в диапазон ±1 048 576
  по обеим осям и сохранять различимые границы в `f32`.
- До восьми тактов за кадр. При достижении предела накопитель отбрасывает
  остаток и выставляет `catch_up_limit_reached`. Если такта нет, `ticks` пуст.
- На такт по умолчанию доступны 8 отрезков, 16 384 узла BVH и 256 кандидатов
  до фильтров, включая само тело. Допустимые пределы от 1 до 16, 1 048 576
  и 65 536 соответственно. Они ограничивают запрос движения, а стоимость
  интеграции Rapier зависит от всех активных тел и контактов мира.
- `Idle` не проверяет пересечения. При первом ненулевом движении из стены
  `InitialOverlap` сохраняет центр, сообщает контакт и позволяет миру продолжать
  работу. Датчики блокируют только при `include_sensors`. Скольжение можно
  отключить через `motion.slide`.
- [`TopDownPlayableError2d::Motion`] содержит причину и завершённые такты.
  Неуспешный запрос не двигает актёра и мир. Оставшиеся целые такты этого
  кадра пропускаются. Кадр целиком повторять не нужно.

## Продолжение между тактами

При `character-2d` метод [`TopDownPlayable2d::save_checkpoint`] возвращает
80 байт YTDC v1. Приложение выбирает постоянный ключ `u64` для сочетания
персонажа, этажа и настроек движения и камеры. При смене этих настроек
смените ключ. Храните блок и соответствующий результат
[`yuyib_game_2d::TileLevels2d::save_edits`] в одной записи сохранения.
Статус `CodeOnly`. Выбор ключа, хранение и порядок загрузки задаёт приложение.

В новом профиле восстановите карты, создайте актёра через
[`Game2dProfile::spawn_top_down`] и установите препятствия. Вызовите
`player.restore_checkpoint(&mut profile, key, &bytes)?` до первого такта.
При успехе обновятся позиция, скорость в ECS, угол, спрайт, группы,
камера со сглаживанием и дробная часть такта. Ввод и тряска сбрасываются.
Другие тела, анимации, текстуры и состояние карт в блок не входят.
При загрузке всего сеанса переключайте профили после успеха всех операций.

Формат содержит 20 слов по 32 бита в порядке little-endian. Сначала
`YTDC`, версия 1, две половины ключа, радиус и полувысота (ноль для круга),
скорость из настроек, обе маски групп. Далее идут центр и скорость по двум
осям, угол, доля такта в квантах 1/65536, остаток округления меньше миллиарда,
центр камеры, масштаб и флаги поворота и слежения в битах 0 и 1.
Геометрия, скорости, угол, доля такта и масштаб записаны как `f32`.
Идентификаторы ECS и Rapier в запись не входят.

При неверных размере, версии, ключе, форме, скорости из настроек, флагах
или повреждённых числах возвращается `InvalidCheckpoint`. Проверка точки
прибытия использует те же группы и бюджеты, что и [`TopDownPlayable2d::relocate`].
Занятая точка возвращает `Relocation`. Отказ сохраняет действующий цикл.
На низком уровне доступны `RapierDynamicsWorld2d::top_down_state` и
`DynamicsFixedStepper2d::accumulated_time`.

Для проверки запустите два процесса с одним новым путём. Второй процесс
создаёт другую сущность и сравнивает каждый из 30 кадров с непрерывным
движением при четырёх отрисовочных интервалах на кадр.

```sh
cargo run --locked -p yuyib-profile-2d --features character-2d --example top_down_checkpoint_2d -- write target/actor.ytdc
cargo run --locked -p yuyib-profile-2d --features character-2d --example top_down_checkpoint_2d -- read target/actor.ytdc
```

## Проверка

```sh
cargo run --release --locked -p yuyib-profile-2d --features character-2d --example top_down_profile_2d
cargo test --locked -p yuyib-profile-2d --features character-2d --lib top_down
cargo test --locked -p yuyib-profile-2d --features character-2d --lib top_down -- --ignored --nocapture
```

Пример сравнивает траектории и контакты при 30 и 120 fps. Для круга и капсулы
он проверяет отказ на занятой точке, перенос после её освобождения и возврат.
В мире с 4 097 неподвижными препятствиями каждый замер даёт 1 024 отсчёта
после 128 итераций прогрева. Для `step` один отсчёт включает скольжение,
шаг Rapier, обновление ECS и камеры. Для `relocate` один отсчёт равен
среднему времени перехода туда и обратно в серии из 32 таких пар. В точке
прибытия стоит стена другого этажа. Время включает проверку
обеих точек и обновление позы, групп и камеры. Подготовка мира, ввод и GPU
исключены. Медиана и p95 зависят от машины и нагрузки. Тест с `--ignored`
требует адаптер WGPU с Vulkan или DX12.
