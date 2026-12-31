Включите `rapier` у `yuyib-profile-3d` или `three-d,physics-rapier` у `yuyib`.
Путь `CharacterGame3d::step_on_mesh` остаётся доступен независимо от этих функций.
Без `rapier` конструктор возвращает `RapierCharacterError3d::FeatureDisabled`,
а методы шага отсутствуют. Доступность проверяет `RapierCharacter3d::is_available()`.

```rust
# #[cfg(feature = "rapier")]
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use yuyib_character_3d::{CharacterController3d, CharacterInput3d};
use yuyib_physics::{DynamicsBackend3d, DynamicsWorldConfig3d, RapierDynamicsWorld3d, Vec3};
use yuyib_profile_3d::{RapierCharacter3d, RapierCharacterConfig3d};

let mut world = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
let floor = world.insert_fixed_cuboid([0., -0.5, 0.], [8., 0.5, 8.])?;
let motor = CharacterController3d::new(Default::default(), Vec3::new(0., 1., 0.))?;
let mut actor = RapierCharacter3d::new(motor, RapierCharacterConfig3d {
    half_height: 0.5,
    ..Default::default()
})?;
for _ in 0..60 {
    world.step(None)?;
    actor.step(CharacterInput3d::idle(), &world)?;
}
assert_eq!(actor.support(), Some(floor));
# Ok(())
# }
# #[cfg(not(feature = "rapier"))]
# fn main() {
#     assert!(!yuyib_profile_3d::RapierCharacter3d::is_available());
# }
```

## Порядок обновления

1. Один раз за `FixedUpdate` задайте цели платформ и вызовите `world.step`.
   Шаг мира и `fixed_delta_seconds` контроллера должны совпадать.
2. Передайте ввод и мир в `actor.step`. Для группы получите
   `let q = world.queries(limits)?` один раз и вызывайте
   `actor.step_with_queries(input, &q)?` для каждого персонажа.
   До первого шага мира или после телепортации тел пакет строит временный
   индекс. После шага он заимствует дерево Rapier. Копия сетки не нужна.
3. Для вывода читайте `actor.controller().position()`. Кадр без фиксированного
   тика не двигает мир. При смене мира заново привяжите локальные идентификаторы.
   `set_position` сбрасывает скорость и опору. `into_controller` возвращает мотор.

## Контакты и пределы

Положение задаёт центр нижней полусферы. Высота равна
`2 * (radius + half_height)`. По умолчанию это шар, отступ 1 мм,
подъём до 26 см и поиск опоры при спуске до 12 см. Нулевой `step_height`
запрещает подъём на уступы. Уклон ограничен `max_walkable_slope_radians`.
Для касания пола сохраняется допуск в два отступа даже без спуска.
При прыжке проверяется весь наклонный отрезок без притяжения к полу.
В полёте разрешаются до трёх последовательных контактов за тик.
На слишком крутой грани боковой снос ограничен оставшейся длиной падения.
Длинный шаг через вершину и препятствие может остановиться уже в начале
склона. Для сложного рельефа выбирайте короткий фиксированный шаг.

Участвуют твёрдые неподвижные и, при `include_kinematics`, кинематические тела.
Фильтр `groups` двусторонний. В `exclude` передайте тело персонажа, если оно есть.
Датчики всегда пропускаются. Обычные `step` и `step_with_queries`
также пропускают динамические тела.
`TriangleMesh3d` разрешает пересечения шара подшагами. Здесь форму
перемещает непрерывный запрос. На рёбрах и ступенях траектории могут различаться.

## Вращающаяся опора

Создайте платформу через `insert_kinematic_position_cuboid`. До `world.step`
вызовите `world.set_next_kinematic_pose(deck, pose)?`. В
`yuyib_physics::queries3d::KinematicPose` передайте мировой центр
`translation` и абсолютный угол `yaw_radians` вокруг Y. Положительный поворот
ведёт +X к -Z. Для поступательного движения достаточно
`set_next_kinematic_translation`. Для наклона используйте
`world.set_next_kinematic_transform(deck, pose)?`. Поле `rotation_xyzw` в
`yuyib_physics::queries3d::KinematicTransform` принимает единичный кватернион.
Для угла `a` вокруг Z это `[0., 0., (a * 0.5).sin(), (a * 0.5).cos()]`.

Персонаж сохраняет место на платформе с последнего успешного тика.
В начале тика центр перемещается по прямой, смещение от центра поворачивается
по кратчайшей дуге. Ввод остаётся в мировых осях, капсула вертикальна.
Прыжок получает последний перенос. После потери опоры или исключения её
фильтром перенос прекращается. Для нескольких оборотов задавайте на каждом
тике поворот меньше половины оборота. При наклоне опора переносит центр
нижней полусферы. Если поверхность стала слишком крутой, после переноса
персонаж теряет опору. Низкий потолок может заблокировать сам перенос.

Для проверки препятствий контроллер разбивает дугу на отрезки. Он увеличивает
радиус каждого запроса на верхнюю границу отклонения дуги от отрезка,
до 1 см и до 5 % радиуса. В пределах этого запаса возможен ранний отказ.
Проверка идёт по текущему снимку остальных тел. Их встречное движение
между снимками отдельно не проверяется.

## Обмен импульсами

Для одного контакта с динамическим телом за фиксированный тик вызовите
`step_with_impulses` вместо `step`. Приложение передаёт изменяемый мир.
При нескольких персонажах сохраняйте порядок вызовов. Следующий персонаж
увидит новые скорости. Положение тела изменит следующий `world.step`.

```rust
# #[cfg(feature = "rapier")]
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use yuyib_character_3d::{CharacterController3d, CharacterControllerConfig3d, CharacterInput3d};
use yuyib_physics::{DynamicsBackend3d, DynamicsWorldConfig3d, RapierDynamicsWorld3d, Vec2, Vec3};
use yuyib_profile_3d::{RapierCharacter3d, RapierCharacterConfig3d, RapierImpulseConfig3d};

let mut world = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
    gravity: [0.; 3], ..DynamicsWorldConfig3d::earth_60hz()
})?;
world.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 2.])?;
let cube = world.insert_dynamic_cuboid([0.85, 0.801, 0.], [0.5; 3])?;
let motor = CharacterController3d::new(CharacterControllerConfig3d {
    radius: 0.3, move_speed: 6., ..Default::default()
}, Vec3::new(0., 0.301, 0.))?;
let mut actor = RapierCharacter3d::new(motor, RapierCharacterConfig3d {
    half_height: 0.5, ..Default::default()
})?;
let options = RapierImpulseConfig3d { mass: 1., ..Default::default() };
world.step(None)?;
actor.step_with_impulses(CharacterInput3d::idle(), &mut world, options)?;
world.step(None)?;
let input = CharacterInput3d::new(Vec2::new(1., 0.), false)?;
let frame = actor.step_with_impulses(input, &mut world, options)?;
assert_eq!(frame.exchange.unwrap().hit.body, cube);
assert!((world.dynamic_motion(cube)?.linear_velocity.x - 3.).abs() < 0.001);
assert!((actor.controller().velocity().x - 3.).abs() < 0.001);
# Ok(())
# }
# #[cfg(not(feature = "rapier"))]
# fn main() {}
```

По умолчанию масса персонажа 75 кг, коэффициент восстановления 0,
предел импульса 150 Н с, допустимое начальное пересечение 10 см без отступа.
В примере обе массы равны 1 кг, поэтому скорость 6 м/с делится поровну.
Задайте `restitution` от 0 до 1. Удар вне центра масс меняет вращение.
Персонаж получает противоположный импульс. Пол может погасить движение вниз.
На следующем тике ввод снова задаёт горизонтальную скорость, вертикальная
скорость сохраняется с учётом тяжести. У `step_with_impulses` трение отключено.

## Несколько тел и трение

Для нескольких тел за тик используйте `step_with_contacts`. Задайте
`max_contacts` от 1 до 4 и конечный коэффициент трения `friction` от нуля.
По умолчанию это 4 и 0,5. Настройки массы и восстановления остаются в
`impulse`. Лимит `impulse.max_impulse` относится к сумме модулей всех
переданных импульсов с учётом трения. Встречные удары расходуют его оба.

```rust
# #[cfg(feature = "rapier")]
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use yuyib_character_3d::{CharacterController3d, CharacterControllerConfig3d, CharacterInput3d};
use yuyib_physics::{DynamicsBackend3d, DynamicsWorldConfig3d, RapierDynamicsWorld3d, Vec3};
use yuyib_profile_3d::{RapierCharacter3d, RapierCharacterConfig3d, RapierContactConfig3d,
    RapierImpulseConfig3d};

let mut world = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
    gravity: [0.; 3], ..DynamicsWorldConfig3d::earth_60hz()
})?;
world.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 2.])?;
let right = world.insert_dynamic_cuboid([0.85, 0.801, 0.], [0.5; 3])?;
let left = world.insert_dynamic_cuboid([-0.88, 0.801, 0.], [0.5; 3])?;
let motor = CharacterController3d::new(CharacterControllerConfig3d {
    radius: 0.3, ..Default::default()
}, Vec3::new(0., 0.301, 0.))?;
let mut actor = RapierCharacter3d::new(motor, RapierCharacterConfig3d {
    half_height: 0.5, ..Default::default()
})?;
let idle = CharacterInput3d::idle();
actor.step(idle, &world)?;
world.set_linear_velocity(left, [6., 0., 0.])?;
world.step(None)?;
let report = actor.step_with_contacts(idle, &mut world, RapierContactConfig3d {
    impulse: RapierImpulseConfig3d { mass: 1., max_impulse: 5., ..Default::default() },
    max_contacts: 2, friction: 0.2,
})?;
assert_eq!(report.exchanges.len(), 2);
assert_eq!(report.exchanges[0].hit.body, left);
assert_eq!(report.exchanges[1].hit.body, right);
assert!((report.total_impulse() - 4.5).abs() < 0.001);
# Ok(())
# }
# #[cfg(not(feature = "rapier"))]
# fn main() {}
```

Первый куб толкает капсулу со скоростью 3 м/с. Она успевает коснуться
второго куба в том же тике. В конце скорости кубов равны 3 и 1,5 м/с,
капсулы 1,5 м/с. Каждый объект участвует в обмене один раз за тик.
Одновременные контакты решаются совместно, в отчёте они упорядочены
по идентификатору тела. Последовательные идут по ходу движения.

`normal_impulse()` даёт модуль нормального импульса, `friction_impulse()`
возвращает вектор касательного импульса на тело. Его длина ограничена
произведением `friction` и `normal_impulse()`. Пока хватает сцепления,
касательная скорость в точке контакта выравнивается с учётом вращения.
Без прижима трения нет. Это трение удара, оно не тормозит ходьбу по полу.

Для собственного контроллера соберите разные тела через
`SceneQueries::sweep_upright_excluding`, рассчитайте одновременные контакты
через `contact_impulses` и один раз примените результат через
`RapierDynamicsWorld3d::apply_contact_impulses` до изменения мира.
После `step_with_contacts` повторять применение нельзя.

Действуют те же маски и исключения. Проверяются пройденные отрезки, включая
скольжение, и контакт в покое. Пробы подъёма и поиска пола не толкают тела.
До шага мира капсула останавливается у текущей границы тела. Динамические
тела не служат опорой. Пересечение при переносе платформой блокирует перенос.
Быстрое тело, целиком прошедшее сквозь персонажа между снимками, этот метод
не обнаружит. Для этого есть непрерывная проверка движения.

## Динамические опоры и CCD

Вызовите `step_with_motion` один раз за фиксированный тик и передайте один
кадр всем персонажам в постоянном порядке. В этом режиме `step_continuous`
заменяет остальные способы движения. Второй шаг мира не нужен.

```rust
# #[cfg(feature = "rapier")]
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use yuyib_character_3d::{CharacterController3d, CharacterControllerConfig3d, CharacterInput3d};
use yuyib_physics::{DynamicsWorldConfig3d, RapierDynamicsWorld3d, Vec3, queries3d::Limits};
use yuyib_profile_3d::{RapierCharacter3d, RapierCharacterConfig3d, RapierContactConfig3d};

let mut world = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
    gravity: [0.; 3], ..DynamicsWorldConfig3d::earth_60hz()
})?;
let deck = world.insert_dynamic_cuboid([0., -0.1, 0.], [2., 0.1, 2.])?;
let motor = CharacterController3d::new(CharacterControllerConfig3d {
    radius: 0.3, ..Default::default()
}, Vec3::new(0., 0.301, 0.))?;
let mut actor = RapierCharacter3d::new(motor, RapierCharacterConfig3d {
    half_height: 0.5, ..Default::default()
})?;
let options = RapierContactConfig3d::default();
let mut frame = world.step_with_motion(None, Limits::default())?;
actor.step_continuous(CharacterInput3d::idle(), &mut frame, options)?;
assert_eq!(actor.support(), Some(deck));
world.set_linear_velocity(deck, [3., 1., 0.])?;
let mut frame = world.step_with_motion(None, Limits::default())?;
let tick = actor.step_continuous(CharacterInput3d::idle(), &mut frame, options)?;
assert!((tick.result.motion.carried.x - 0.05).abs() < 0.0001);
# Ok(())
# }
# #[cfg(not(feature = "rapier"))]
# fn main() {}
```

Для динамической опоры берётся фактический перенос точки, включая наклон
и вращение. После прыжка, смены фильтра или телепортации привязка
сбрасывается. Пассажир остаётся кинематическим. При приземлении возможен
импульс, постоянная весовая нагрузка на опору не моделируется.

`impacts` содержит долю тика и нормаль в момент встречи. Сразу после шага
мира скорости меняются через `result.exchanges` в конечных позах тел.
Порядок персонажей важен для общих тел. Ошибка оставляет неизменными
персонажа и скорости на начало его вызова. Повторите только этот вызов
на том же кадре. Уже успешные вызовы повторять нельзя.

В `step_continuous` движение между двумя позами описывает отрезок и
кратчайшая дуга. Для повторных ударов и больших углов используйте общий тик.
Проверка не восстанавливает промежуточные отскоки симуляции. До четырёх
разных подвижных тел за тик, включая кинематические препятствия.
Проверки CCD и перенос входят в общий лимит запросов.

## Повторные удары и полные обороты

Для одного персонажа вызовите
`actor.step_ccd_tick(input, &mut world, tick, options)?`. Для группы от 1
до 256 персонажей передайте два среза одной длины в
`RapierCharacter3d::step_ccd_batch(&mut actors, &inputs, &mut world, tick, options)?`.
Один вызов продвигает и мир, и всех персонажей на `fixed_delta_seconds`.
Не вызывайте дополнительный шаг мира. Прыжок обрабатывается один раз.

`MotionTick3d` делит тик на 1..=64 равные части. Выбирайте число частей
так, чтобы между повторными ударами была граница шага. Внутри одной
части каждое тело участвует в обмене один раз. Для поворота на 360°
вокруг Y задайте `turn = Vec3::new(0., std::f32::consts::TAU, 0.)`
в `KinematicLeg3d` и не менее четырёх частей. Знак определяет направление.
При длинном плече используйте более частую сетку.

`steps()` даёт отчёт каждой части, `impacts()` возвращает контакты
в долях всего тика. Для каждой части действуют пределы запросов и числа
контактов. Лимит импульса действует на весь тик каждого персонажа.
Отказ откатывает мир и всех персонажей, включая уже выполненные части.
Цена отката включает копирование состояния мира. При зажатии капсулы
без места для реакции возможен `ReactionBlocked`.

Пример `physics_3d_lowlevel` одновременно проверяет упругие удары
одного шара и полный оборот опоры за 32 шага в одном тике.

## Бюджет и ошибки

По умолчанию допускается до 65 536 коллайдеров мира. Каждый запрос ограничен
131 072 узлами и 16 384 точными проверками. Уменьшайте `queries3d::Limits`
при подготовке пакета. `max_casts` допускает от 0 до 12 запросов за тик,
включая начальную проверку, перенос, лучи у кромки и обмен импульсами.
Ноль запрещает шаг.
Результат содержит события мотора, опору, перенос, высоту подъёма,
препятствия, число запросов и сумму счётчиков. При радиусе капсулы 30 см
поворот на 90° в двух метрах от оси занимает восемь запросов. Ещё два нужны
для проверки начального положения и пола без ввода. При нехватке 12 запросов
разделите поворот на несколько фиксированных тиков.

| Ошибка | Действие |
| --- | --- |
| `InvalidConfig`, `InvalidMotion`, `Controller` | Проверить настройки, конечность координат и ввода |
| `Query` | Проверить исходную ошибку, поколение тела или лимиты пакета |
| `CastLimit` | Изменить бюджет через `set_cast_limit` и повторить тик на том же снимке |
| `InitialPenetration` | Перенести персонажа в свободное место |
| `CarryBlocked` | Проверить препятствие по пути опоры и выбрать безопасное положение |
| `Impulse` | Проверить состояние тела и причину в `ImpulseError` |
| `Impulse(UnresolvedContacts)` | Решение не сошлось за 64 прохода. Проверить соотношение масс и геометрию |
| `ContactLimit` | Проверить тело `next`, маски и предел `max_contacts` |
| `ImpulseLimit` | Сверить требуемую сумму с `max_impulse` до повтора |
| `ReactionBlocked` | Освободить место для отдачи или разделить движение на меньшие шаги |

При ошибке сохраняются поза, скорость и привязка персонажа, а также
линейные и угловые скорости всех динамических тел. Уже сделанный
приложением шаг мира не откатывается. Повторять его вместе с вводом не нужно.

## Воспроизведение

`cargo run -p yuyib --no-default-features --features three-d,physics-rapier --example physics_3d_lowlevel`

Для замера добавьте `--release` до имени пакета и `-- --query-bench` в конце.
Семь серий по 60 тиков для 256 капсул используют готовое дерево одного мира.
На сетке измерение охватывает движение и проверку результата без симуляции мира.
В строках `turntable` один оборот проходит за 60 тиков сначала без наклона,
затем с переменным наклоном до 0,55 рад. Замеры включают шаг мира и сверку
положения каждой капсулы относительно вращающейся опоры. Строка `impulses`
охватывает 256 пар из капсулы и куба за 60 тиков. Строка `contacts` даёт
медиану семи отдельных тиков для 128 капсул и 512 скользящих кубов.
Время включает один шаг мира и проверку импульсов, скоростей и вращения.
Строка `CCD` охватывает 256 капсул и 256 шаров со скоростью 240 м/с.
Время включает шаг, построение индекса движения и проверку каждого удара.
Вывод кадра не нужен.
Статус `CodeOnly`. Приложение владеет миром и политикой шага, привязки в редакторе нет.
