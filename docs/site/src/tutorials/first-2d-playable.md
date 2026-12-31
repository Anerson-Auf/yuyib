# Tutorial: первый 2D playable

> **Статус** — Experimental

Запустите «Дальний свет», проложите путь к трём маякам, затем добавьте
препятствие в маленькую игровую комнату. Для обоих примеров достаточно
чистого клона. Карта, герой и графика уже в коде. Папка `for_tests/2d`
не нужна. Выполняйте команды из корня репозитория, где лежит `Cargo.lock`.

## Без окна

```powershell
cargo run --locked -p yuyib --no-default-features --features two-d-runtime,ui --example beacons_2d -- --check
```

`--` передаёт `--check` самой игре. Она пройдёт остров, восстановит сохранение
после первого маяка и сверит путь с маршрутом из трёх точек. Окно, GPU
и системные шрифты для этой проверки не нужны. Успешный запуск завершается
с кодом 0 и такой строкой в терминале.

```text
3/3 beacons, 58 steps, 1013 explored cells
```

## С окном

В Windows игра по умолчанию использует Segoe UI и Segoe UI Symbol.
На других ОС перед запуском задайте переменную окружения `YUYIB_DEMO_FONT`
с полным путём к файлу шрифта, в котором есть кириллица, стрелка и галочка.
Для отрисовки нужен графический адаптер с поддерживаемым драйвером.

```powershell
cargo run --locked -p yuyib --no-default-features --features two-d-runtime,ui --example beacons_2d
```

Откроется остров с героем и панелью управления. Нажмите `1` и дождитесь,
пока загорится первый маяк. Повторите с `2` и `3`. Для паузы нажмите `P`.
Закройте окно, чтобы вернуться в терминал. В [руководстве по «Дальнему свету»](../guides/beacons-2d.md)
есть снимки экрана, мини-карта и управление маршрутом.

**Дальше** можно изменить [комнату](#1-модель-2d-в-yuyib-коротко),
[проверить камеру без окна](#4-рекомендуемый-hl-stack-для-прототипа)
или [загрузить карту Tiled](../guides/tilemaps.md).

## 1. Модель 2D в Yuyib (коротко)

Откройте файл
[`crates/yuyib/examples/two_d_tile_playground.rs`](https://github.com/Anerson-Auf/yuyib/blob/main/crates/yuyib/examples/two_d_tile_playground.rs).
В нём один встроенный PNG размером 32 × 16 пикселей и карта 30 × 20 клеток.

```powershell
cargo run --locked -p yuyib --no-default-features --features app,two-d-runtime --example two_d_tile_playground
```

В окне **2D playground** появится жёлтое поле. Персонаж в центре меняет цвет.
Удерживайте `WASD` или стрелки. Камера следует за персонажем, а крайние
клетки не дают ему покинуть комнату. Пол и стены пока выглядят одинаково.
Закройте окно перед повторным запуском.

Откройте `create_playground()`. Функция собирает мир из компонентов ECS.
`Game2dProfile` хранит `World` и `Game2dScene`, а `PlayableLoop2d` связывает
события окна, обновление мира и отрисовку.

| Callback у `Application` | Вызов в примере | Результат |
| --- | --- | --- |
| `on_window_event` | `playable.handle_window_event(event)` | Обновляет состояние клавиш движения |
| `on_frame` | `playable.step(profile, context.frame().delta)` | Обрабатывает движение, столкновения, анимацию и камеру |
| `on_render` | `playable.render(profile, frame)` | Синхронизирует камеру с размером окна и рисует кадр |

В таблице `profile` имеет тип `&mut Game2dProfile`. Если вы владеете профилем,
передайте `&mut profile`. Обе операции `step` и `render` возвращают `Result`.

## 2. Минимальный sprite path

В готовой комнате персонаж уже создан. Чтобы изменить карту, сразу
[перейдите к стене](#3-добавить-tilemap). Для своей сцены можно собрать
персонажа из первого кадра атласа. Функция ниже принимает байты PNG,
например `DEMO_ATLAS_PNG` из комнаты.

```rust,no_run
use yuyib::{
    assets::Assets,
    game_2d::{KinematicSpriteController2d, Sprite2d},
    image::{DecodePolicy, decode_bytes},
    profile_2d::{Game2dProfile, PlayableLoop2d, PlayableLoopDesc2d},
    two_d::{PixelPoint, Texture, TextureRegion, TextureSize},
};

fn spawn_player(
    profile: &mut Game2dProfile,
    textures: &mut Assets<Texture>,
    atlas_png: &[u8],
) -> Result<PlayableLoop2d, Box<dyn std::error::Error>> {
    let image = decode_bytes(atlas_png, DecodePolicy::default())?;
    let size = image.texture().size();
    let handle = textures.insert(image.texture().clone());
    let region = TextureRegion::new(
        handle, size, PixelPoint::default(), TextureSize::new(8, 16)?,
    )?;
    profile.queue_texture(handle, image)?;

    let player_size = [28.0, 40.0];
    let actor = profile
        .world_mut()
        .spawn((
            Sprite2d::new(region)
                .with_position([480.0, 320.0])
                .with_size(player_size)
                .with_layer(10),
            KinematicSpriteController2d::new(player_size, 220.0)?,
        ))
        .id();
    Ok(PlayableLoop2d::new(PlayableLoopDesc2d::new(actor, 256)?))
}
```

### Почему эти типы

- `decode_bytes` декодирует PNG на CPU с ограничениями `DecodePolicy`.
  Для своего файла есть `decode_path(path, policy)`. Подготовьте изображение
  до отрисовки и сохраните `Assets<Texture>` вместе со сценой.
- `TextureHandle` указывает на метаданные в `Assets`. `TextureRegion` проверяет
  границы прямоугольника в пикселях. Один handle можно использовать для всех
  кадров атласа. `queue_texture` ставит изображение в очередь загрузки один раз.
- `Sprite2d::with_position` задаёт центр в мировых единицах. Ось Y направлена
  вниз. `KinematicSpriteController2d::new(size, speed)` принимает **полный**
  размер коллайдера и скорость в единицах мира в секунду. В исходной комнате
  передаётся половина `PLAYER_SIZE`, поэтому коллайдер меньше изображения.
  Чтобы их края совпали, передайте `PLAYER_SIZE` целиком, как в листинге.
- `256` в `PlayableLoopDesc2d::new` ограничивает число прямоугольников
  столкновений при движении. Размер сетки задаётся отдельно.

## 3. Добавить tilemap

Поставьте синюю стену справа от старта. В `create_playground()` измените
`let cells` на `let mut cells`. Сохраните цикл, помечающий границы комнаты.
Вставьте этот фрагмент сразу после цикла, перед вызовом `profile.world_mut().spawn`.

```rust,ignore
let block = sheet.region(3).expect("fourth atlas cell");
for row in 8..12 {
    let i = (row * GRID[0] + 18) as usize;
    cells[i] = Some(1);
    solid[i] = true;
}
```

В вызове `TileMap2d::new` замените `vec![wall]` на `vec![wall, block]`.
Здесь `Some(1)` выбирает второй элемент этого вектора. Номер `3` в `sheet.region(3)`
относится к исходному атласу. Индексы в обоих случаях начинаются с нуля.

Снова запустите `two_d_tile_playground` той же командой. Удерживайте `D`.
Герой упрётся в стену из четырёх клеток. Обойдите её сверху или снизу.
Если убрать только новую строку `solid[i] = true;`, стена останется видимой,
но через неё можно будет пройти. Так можно отдельно проверять `TileMap2d`
и `TileCollision2d` на одной сущности.

## 4. Рекомендуемый HL stack для прототипа

Для проверки игрового цикла и камеры без окна есть отдельный пример со встроенным
PNG. Он делает два шага по 16 мс без нажатых клавиш и сверяет центр камеры
с начальной позицией героя.

```powershell
cargo run --locked -p yuyib --no-default-features --features profile-2d --example playable_loop_2d_smoke
```

При успехе увидите `playable_loop_2d_smoke OK: camera=(64.0,64.0) actor=…`
и код выхода 0. Эта проверка использует собственную сетку 8 × 8.
Стену из предыдущего шага проверяйте в окне комнаты.

| Задача | Cargo features пакета `yuyib` |
| --- | --- |
| Окно, спрайты, готовые карты и `PlayableLoop2d` | `app,two-d-runtime` |
| То же с Native UI | `two-d-runtime,ui`, поскольку `ui` включает `app` |
| Импорт исходных карт Tiled и LDtk | `two-d` включает `two-d-runtime` и импортёры |
| Запуск `playable_loop_2d_smoke` | `profile-2d` явно указан в `required-features` этого примера и включает `two-d` |

Модуль `yuyib::profile_2d` доступен уже с `two-d-runtime`. Именно поэтому
комната использует `Game2dProfile` без явного флага `profile-2d`.
Для платформера с `PlatformerPlayable2d` дополнительно включите `character-2d`.
Если у вас есть собственный игровой цикл, можно напрямую вызвать
`scene.render(frame, &mut world)` у `Game2dScene`.

## 5. Animation

Комната использует `SpriteSheet::from_grid` для нарезки атласа на четыре кадра
8 × 16. `AnimatedSprite2d` и `Sprite2d` находятся на одной сущности.
Поменяйте `Duration::from_millis(140)` на `Duration::from_millis(280)`,
чтобы цвет менялся вдвое медленнее.

`PlayableLoop2d::step` уже вызывает `profile.step_animations(delta)`.
В собственном цикле для простых анимированных спрайтов можно вызвать
`step_sprite_animations_2d(&mut world, delta)`. Передавайте `Duration`
из симуляции и продвигайте анимацию один раз за шаг.

Подробнее в [анимации ECS](../guides/ecs-sprite-animation.md)
и [руководстве по SpriteAnimator2d](../guides/sprites-and-animation.md).

## Limits & Caveats

В `Game2dSceneStats` сравните `visible_sprites` и `visible_tiles` с
`missing_texture_draws` и `budget_limited_draws`. Первые два поля показывают,
что попало в камеру. Последние два объясняют пропуски из-за загрузки текстур
или лимита отрисовки. Расходы кадра видны в `draw_calls` и `uploaded_bytes`.

Пример `two_d_tiled_playable` требует пять сторонних PNG из `for_tests/2d`.
Перед запуском проверьте [пути к графике фермы](../guides/tilemaps.md#ферма-с-окном).
На чистом клоне доступна [проверка импорта без окна](../guides/tilemaps.md#проверка-импорта-без-окна).

## См. также

- [Первое окно](first-window.md), [первая игра](first-game.md) и [сцена glTF](load-gltf-scene.md)
- [Game2dScene](../guides/game-2d-scene.md)
- [Tilemaps](../guides/tilemaps.md)
- [Tilemap kinematic physics](../guides/tilemap-kinematic-physics.md)
- [2D concepts](../concepts/two-d.md)
- [Сценарии 2D](../wiki/use-case-index.md#2d)
