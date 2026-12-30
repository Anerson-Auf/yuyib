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

## Проверка

```sh
cargo run --release --locked -p yuyib-profile-2d --features character-2d --example top_down_profile_2d
cargo test --locked -p yuyib-profile-2d --features character-2d --lib top_down
cargo test --locked -p yuyib-profile-2d --features character-2d --lib top_down -- --ignored --nocapture
```

Пример сравнивает траектории и контакты при 30 и 120 fps, затем измеряет
медиану и p95 одного `step` на 4 097 неподвижных препятствиях. После 128
прогревочных тактов учитываются 1 024 такта скольжения. Замер включает запрос
движения, шаг Rapier, обновление ECS и камеры. Подготовка мира, ввод и GPU
исключены. Результат зависит от машины и нагрузки. Тест с `--ignored`
требует адаптер WGPU с Vulkan или DX12.
