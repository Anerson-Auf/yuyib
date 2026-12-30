# Запросы к 3D-уровню

Включите `rapier` в `yuyib-physics` или `physics-rapier` в `yuyib`.
Статус `CodeOnly`. Форму, фильтр и момент запроса выбирает приложение.
В фасаде те же типы доступны через `yuyib::physics`. Уровень хранится один раз
в Rapier. Для неизменяемого уровня без симуляции остаётся `TriangleMesh3d`.

```rust
use yuyib_physics::{
    DynamicsWorldConfig3d, RapierDynamicsWorld3d, Ray3d, Vec3,
    queries3d::{Bodies, Filter, Limits},
};

let mut world = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
let floor = world.insert_fixed_trimesh(
    &[[-2., 0., -2.], [2., 0., -2.], [0., 0., 2.]],
    &[[0, 2, 1]],
)?;
let q = world.queries(Limits::default())?;
let down = Ray3d::new(Vec3::new(0., 3., 0.), Vec3::new(0., -1., 0.))?;
let f = Filter { bodies: Bodies::FixedAndKinematic, ..Filter::default() };
let surface = q.raycast(down, 3., f)?.hit.unwrap();
let ball = q.sweep_ball(down, 0.25, 3., f)?.hit.unwrap();
let capsule = q.sweep_capsule_y(down, 0.5, 0.25, 3., f)?.hit.unwrap();
assert_eq!(surface.body, floor);
assert_eq!([surface.distance, ball.distance, capsule.distance], [3., 2.75, 2.25]);
assert_eq!(capsule.position, Vec3::ZERO);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Когда читать мир

Подготовьте один пакет на все запросы текущей позы. До первого шага, после
вставки или `set_translation` пакет строит временное дерево границ коллайдеров.
После `step` он заимствует дерево симуляции. Меш и дерево его треугольников
используются напрямую в обоих случаях. Запрос не меняет время и события.
`set_next_kinematic_translation` меняет только следующую позицию.
`set_next_kinematic_pose` одновременно задаёт позицию и абсолютный поворот
вокруг Y. Положительный угол ведёт +X к -Z. Телепортация через
`set_translation` видна сразу, сохраняет текущий угол и сбрасывает обе цели.

## Поворот платформы

```rust
use yuyib_physics::{
    DynamicsBackend3d, DynamicsWorldConfig3d, RapierDynamicsWorld3d, Vec3,
    queries3d::{Filter, KinematicPose, Limits},
};

let mut world = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
let deck = world.insert_kinematic_position_cuboid([0.; 3], [3., 0.1, 1.])?;
let pose = KinematicPose {
    translation: Vec3::new(1., 0.5, 0.),
    yaw_radians: std::f32::consts::FRAC_PI_2,
};
world.set_next_kinematic_pose(deck, pose)?;
world.step(None)?;
let q = world.queries(Limits::default())?;
let actual = q.kinematic_pose(deck, Filter::default())?.unwrap();
assert_eq!(actual.translation, pose.translation);
assert!((actual.yaw_radians - pose.yaw_radians).abs() < 1e-5);
# Ok::<(), Box<dyn std::error::Error>>(())
```

Для цели нужен кинематический объект с управлением позицией.
`KinematicPoseError` различает неверные числа, устаревший идентификатор
и неподходящий тип тела. Предыдущая цель при ошибке сохраняется.
Чтение через `kinematic_pose` учитывает тот же фильтр, что и
`kinematic_translation`. Угол описывает ориентацию без счётчика оборотов.

Для наклона передайте в `set_next_kinematic_transform` значение
`KinematicTransform { translation, rotation_xyzw }` с единичным кватернионом.
Прочитайте полную позу через `q.kinematic_transform(deck, filter)?`.
`before.point_motion(after, point)?` задаёт сдвиг точки по кратчайшей дуге
вместе с переносом центра. Для поворота ровно на половину оборота знак
первой ненулевой компоненты оси выбирается положительным.

## Как читать контакт

Длина в метрах задаёт замкнутый интервал от нуля. Луч задаёт траекторию центра.
Полная высота вертикальной капсулы равна `2 * (half_height + radius)`.
`position` лежит на цели. Центр в момент удара даёт `ray.point_at(hit.distance)`.
Нормаль направлена от цели к форме, при пересечении лучом направлена против луча.
В центре сферы для луча выбирается локальная ось +X.

Треугольники двусторонние, без заполнения объёма. Параллельный грани луч её
не пересекает. Индекс грани относится к мешу после удаления вырожденных граней.
При равной дистанции выигрывает меньший индекс тела, затем поколение и индекс
грани. Идентификаторы действуют в пределах одного мира.

По умолчанию учитываются твёрдые тела. Маски проверяются в обе стороны.
Через `Filter` можно ограничить класс тел, исключить себя или включить датчики.
`InitialContact::Report` возвращает исходное пересечение с глубиной и нулевым
путём. Если сама ось капсулы пересекает грань, глубина соответствует выходу
за плоскость этой грани. После коррекции заново проверьте соседние грани.
`IgnoreSeparating` пропускает выход и касательную при скалярном
произведении нормали и направления от `-0.00001`. `Ignore` пропускает только
стартовые контакты. Другие грани того же меша остаются доступны.

## Ограничения

По умолчанию пакет принимает до 65 536 коллайдеров до фильтрации.
Один запрос посещает до 131 072 узлов обоих деревьев и выполняет до 16 384
точных проверок. Ноль запрещает соответствующую работу. Проверяйте `stats`
и подбирайте `Limits` по нагрузке уровня. `ColliderLimit`, `NodeLimit`
и `TestLimit` прерывают операцию без частичного попадания. Успешный промах
возвращает `hit = None`.

Ошибки размеров и пути возвращаются как `InvalidRadius`, `InvalidHalfHeight`,
`InvalidDistance` или `InvalidBounds`. Устаревший идентификатор исключения
даёт `UnknownBody`. Проверки выполняются до обхода деревьев.

Цели зафиксированы в текущей позе на весь запрос. Для меша проверяется
непрерывный путь до каждой отобранной грани с уточнением расстояния до
40 раз. Для выпуклых тел используется узкая фаза Rapier. Некорректная
геометрия контакта даёт `InvalidContact`, неподдерживаемая пара форм
даёт `UnsupportedShape`.

## Пример контроллера

```text
cargo run -p yuyib --no-default-features --features three-d,physics-rapier --example physics_3d_lowlevel
```

В примере `CharacterController3d::step_with_collision` получает результат
движения шара или капсулы. Положение контроллера совпадает с центром нижней
полусферы. Проверяются пол, стена, прыжок, уклоны, ступенька со свободным
пространством над головой и перенос платформой. Перенос берётся из фактической
разницы поз опоры после шага. Если перенос блокирует стена или исчерпан бюджет,
контроллер и выбранная опора остаются прежними. Сам шаг мира уже выполнен.
Запросы не прикладывают импульс к другим телам. Стандартное движение по
`TriangleMesh3d` сохраняется.

Для замеров добавьте `--release` перед `-p` и `-- --query-bench` в конец команды.
Сценарий сравнивает наклонный меш из 32 768 граней со статическими запросами
и проверяет выборку из 10 000 блоков. Время подготовки пакета выводится отдельно.
