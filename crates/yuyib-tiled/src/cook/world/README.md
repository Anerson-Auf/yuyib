# Мир `LDtk` в одном `YPack`

Для поставки с изображениями используйте `cook_ldtk_world_with_atlases` и
[`LdtkAtlasWorldPack`]. Для текстур хоста подходит `cook_ldtk_world`.

`cook_ldtk_world` разбирает проект один раз. В стандартный `ypack` попадают
одна запись раскладки `yuyib.ldtk.world` версии 1 и по одной готовой карте
[YMAP](super) на уровень. В раскладке есть порядок, имена, постоянные `iid`,
размеры, координаты, глубина и соседи. Манифест связывает записи по ключам
и отпечаткам. Учитываются параметры импорта, проект, внешние уровни и атласы.
Тестовый проект использует [поля LDtk 1.5.3](https://ldtk.io/files/MINIMAL_JSON_SCHEMA.json).
Сборка и выбор уровней доступны из Rust. В редакторе отдельной команды нет.

## Два запуска

Из корня репозитория выполните команды в разных процессах.

```sh
cargo run --locked -p yuyib-tiled --example ldtk_world -- build
cargo run --locked -p yuyib-tiled --example ldtk_world -- load
```

Первый запуск читает `floors.ldtk` и два файла `.ldtkl`. Только после успешной
сборки пример заменяет `target/ldtk-world/floors.ypack` через временный файл.
Второму запуску нужен один `floors.ypack`. После `build` можно указать каталог
результата и каталог исходников, после `load` только каталог пакета.
Пример использует размеры текстур от хоста. Он входит на верхний этаж по метке,
проверяет маршруты из 8 и 4 клеток и возвращается в точку `[-28, -4]`.

## Выбор этажей

```rust,no_run
# use yuyib_assets::{Assets, ImportSource};
# use yuyib_2d::{Texture, TextureHandle};
# use yuyib_tiled::TiledImportLimits;
use yuyib_tiled::cook::world::{LdtkWorldPack, cook_ldtk_world};
# fn example(project: ImportSource<'_>, inputs: &[ImportSource<'_>],
#     textures: &Assets<Texture>, handles: &[(&str, TextureHandle)],
#     lower: &str, upper: &str) -> Result<(), Box<dyn std::error::Error>> {
let bytes = cook_ldtk_world(project, inputs, TiledImportLimits::default())?;
let pack = LdtkWorldPack::open(&bytes)?;
let mut floors = pack.bind_levels(&[lower, upper], textures, handles, [2.0, 0.5])?;
let pos = floors.activate_at_px(lower, [4.0, 4.0])?;
let saved = floors.active_point(pos).ok_or("outside floor")?;
let entry = floors.activate_at_px(upper, [4.0, 4.0])?;
let path = floors.navigation(upper)?.find_path([0, 0], [3, 0]);
let back = floors.activate_at_px(&saved.iid, saved.local_px)?;
assert_eq!(back, pos);
# Ok(())
# }
```

`inputs` содержит байты внешних уровней и изображений по точным URI.
Сборщик не открывает пути из проекта. Изображения в пакет не входят.
При загрузке хост передаёт `Assets<Texture>` и пары URI с дескриптором для
выбранных этажей. Размеры текстур должны совпадать с размерами атласов.

`open` проверяет диапазоны, версии, связи, отпечатки и заголовки всех карт.
Он хранит копии записей, исходный буфер можно освободить. Сетки и объекты
декодируются только для запрошенных `iid`. Метод `map(iid)` возвращает
`ImportedTiledMap` в локальных координатах. `bind_levels` собирает новый набор
целиком. При ошибке оставьте прежний набор. При успешной замене освободите его.
Память на две одновременно живые выборки учитывает хост.

Для более строгих бюджетов используйте [`LdtkWorldPack::open_with_limits`].
Передайте `yuyib_assets::YPackDecodeLimits` с пределами размера индекса,
числа записей и суммы их размеров в байтах. Раскладка входит в оба последних
бюджета. До копирования данных метод проверяет границы и отсутствие пересечений,
затем вызывает `decode_ypack_with_limits`. Ограничение всего пакета при чтении
из файла остаётся обязанностью хоста. Пример `ldtk_world` задаёт пределы
для 64 этажей и одной раскладки, индекс до 524 288 байт, пакет до 33 554 432 байт.

В `levels` лежат `TileLevels2d` с первой визуальной сеткой без смещения и
маской столкновений. `layers(iid)` даёт имена слоёв, дополнительные сетки
с исходным номером `layer` и объекты в локальных пикселях с учётом смещений.
Для дополнительных сеток хост выбирает видимость по активному `iid`.
`navigation(iid)` строит `TileNavGrid2d` по текущей маске, включая правки.

## Координаты и возврат

`layout()` хранит координаты проекта. `origin_px(iid)` возвращает начало этажа
по [раскладке LDtk](https://ldtk.io/docs/game-dev/json-overview/world-layout/).
Для `Free` и `GridVania` используются знаковые `worldX` и `worldY`.
Для линейных раскладок отсчёт начинается с нуля по порядку уровней.
`depth(iid)` возвращает `worldDepth`, при отсутствии поля ноль.

`active_point` сохраняет `iid` и локальные пиксели. Для возврата после смены
масштаба или положения этажа передайте их в `activate_at_px`. Прямой вызов
`TileLevels2d::activate_at` принимает локальные единицы мира. Верхняя и левая
границы включены, правая и нижняя исключены. Проходимость точки проверяет хост.

Если приложение использует `LocationStack2d` из `yuyib-profile-2d`, оно хранит
точку возврата рядом со стеком, а набор карт вне списка удаляемых сущностей. Ниже показан один вход и выход. В приложении
сущности и порталы добавляются при создании каждого кадра локации.

```rust,ignore
use yuyib_ecs::prelude::World;
use yuyib_profile_2d::{LocationFrame2d, LocationStack2d};
use yuyib_tiled::cook::world::LoadedLdtkLevels2d;

fn visit(
    loaded: &mut LoadedLdtkLevels2d,
    world: &mut World,
    stack: &mut LocationStack2d,
    player: [f32; 2],
    target: &str,
    entry_px: [f32; 2],
) -> Result<[f32; 2], Box<dyn std::error::Error>> {
    let saved = loaded.active_point(player).ok_or("outside floor")?;
    if saved.iid != stack.current().id {
        return Err("wrong location".into());
    }
    let spawn = loaded.activate_at_px(target, entry_px)?;
    stack.push(world, LocationFrame2d {
        id: target.to_owned(), spawn, entities: vec![], portals: vec![],
    });

    // При выходе сверяем ID и координаты до удаления сущностей.
    if stack.suspended_ids().last() != Some(&saved.iid) {
        return Err("wrong return floor".into());
    }
    let spawn = loaded.activate_at_px(&saved.iid, saved.local_px)?;
    let id = stack.pop(world)?;
    stack.replace_current(LocationFrame2d {
        id, spawn, entities: vec![], portals: vec![],
    });
    Ok(spawn)
}
```

## Пределы и отказы для мира с внешними текстурами

| Ресурс | Предел |
| --- | --- |
| Проект и каждый внешний уровень | По 4 МиБ |
| Входные зависимости | 256, суммарно 512 МиБ |
| Этажи | 64, до 63 соседей, имя и `iid` до 256 байт UTF-8 каждый |
| Пакет с индексом | 32 МиБ, до 65 записей |
| Индекс и раскладка | 512 КиБ и 128 КиБ |
| Карта этажа | 8 МиБ, 1 048 576 визуальных ячеек |
| Выборка | 8 этажей, 12 МиБ записей, 4 194 304 визуальные ячейки |
| Привязка | 256 дескрипторов, 1 048 576 копий регионов, анимаций и кадров |

Действуют также `TiledImportLimits` и [пределы YMAP](super). Поддержан один
мир с общей квадратной сеткой слоёв внутри каждого этажа. Размер уровня
должен совпадать с сеткой. Видимые `Tiles`, `AutoLayer` и автотайлы `IntGrid`
сохраняются. Смещения слоёв должны точно представляться в целых пикселях.
Смещённый `IntGrid` и несколько тайлов в одной ячейке одного
слоя отклоняются. Без визуального слоя с нулевым смещением доступны данные
`map`, привязка к `TileLevels2d` вернёт ошибку.

`WorldError::DuplicateIid` и `UnknownIid` различают повтор и пропуск.
`Level` содержит `iid` и причину ошибки карты. `Map(MapCookError::Limit { .. })`
сообщает ресурс, значение и предел. Неверный дескриптор даёт `Texture`,
непредставимые границы или недопустимая точка дают `Grid`. Ошибка входа
сохраняет активный этаж.
