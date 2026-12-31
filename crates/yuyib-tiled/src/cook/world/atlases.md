## Мир с общими PNG

`cook_ldtk_world_with_atlases(project, inputs, limits)` собирает обычный
`YPack` версии 1. Передайте ровно по одному `ImportSource` на каждый URI
внешнего уровня и использованной картинки. URI служат ключами. Читатель
не открывает по ним файлы. Сборка требует возможности `source-import`.

Записи раскладки и карт совпадают с результатом `cook_ldtk_world`.
Добавляются только уникальные PNG. Для пакета без изображений
используйте [`LdtkWorldPack`], для автономного пакета [`LdtkAtlasWorldPack`].

```sh
cargo run --locked -p yuyib-tiled --example ldtk_atlases -- build target/ldtk-atlases
cargo run --locked -p yuyib-tiled --no-default-features --example ldtk_atlases -- load target/ldtk-atlases
```

Второму процессу нужен только `atlas-floors.ypack`. Готовый образец лежит
в `tests/fixtures/cooked-v1`. Первый процесс читает проект и два внешних
этажа из `tests/fixtures/world`, PNG из `tests/fixtures/chunk-atlases`.
После каталога вывода можно передать каталог с таким же набором файлов.
Бюджеты примера рассчитаны на этот образец. Файл до `64 КиБ`, пять записей,
индекс и данные до `16 КиБ` каждый, два PNG до `1 КиБ` и 318 пикселей суммарно.

```rust
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_tiled::cook::world::LdtkAtlasWorldPack;

# let bytes = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cooked-v1/atlas-floors.ypack"));
let pack = LdtkAtlasWorldPack::open(bytes)?;
let mut textures = Assets::new();
let mut handles = Vec::new();
for image in pack.atlases.images() {
    let [w, h] = image.image_pixel_size;
    let handle = textures.insert(Texture::new(TextureSize::new(w, h)?));
    // Здесь хост декодирует image.png и загружает пиксели для handle.
    handles.push(handle);
}

let lower = "00000000-0000-4000-8000-000000000001";
let upper = "00000000-0000-4000-8000-000000000002";
let mut floors = pack.bind_levels(&[lower, upper], &textures, &handles, [1.; 2])?;
let pos = floors.activate_at_px(lower, [4., 4.])?;
let saved = floors.active_point(pos).ok_or("outside floor")?;
floors.activate_at_px(upper, [4., 4.])?;
let route = floors.navigation(upper)?.find_path([0, 0], [3, 0]);
assert_eq!(route.unwrap().len(), 4);
assert_eq!(floors.activate_at_px(&saved.iid, saved.local_px)?, pos);
# Ok(())
# }
```

Передайте по дескриптору на элемент `pack.atlases.images()`. Загрузчик
сортирует URI и пропускает повторы по содержимому PNG. Сохраняйте этот порядок
даже у картинок одинакового размера. Для конкретного
тайлсета ищите картинку через `pack.atlases.get(set.image_uri())`. Порядок
тайлсетов у каждого этажа свой. Для привязки части текстур передайте
пары из URI и дескриптора в `pack.world.bind_levels` для выбранных этажей.

В образце `tall.png` 10 × 19 и `wide.png` 16 × 8. Второй атлас используется
на обоих этажах. Пример проверяет маршруты из 8 и 4 клеток и сравнивает команды
`extract_tiles_2d` при переходе и возврате. Для области с началом `[-40, -16]`
и размером `[64, 48]` получается 2, 3 и снова 2 команды. На верхнем этаже
добавьте к основной сетке слои из `floors.layers(upper)`, поле `additional`. Повторный кадр
нижнего этажа должен совпасть с первым.

### Память и ошибки

- Сборщик принимает до 128 зависимостей. До устранения повторов их общий
  размер ограничен `64 МиБ`.
  Проект и каждый внешний уровень до `4 МиБ`, отдельный PNG до `16 МиБ`.
- Весь файл до `32 МиБ`, включая индекс до `512 КиБ`. До 129 записей,
  одна раскладка до `128 КиБ`, 64 карты до `8 МиБ` каждая и 64 уникальных PNG.
  Во всём мире до 64 URI изображений. Сторона PNG до 8192 пикселей,
  сумма площадей уникальных PNG до 16 777 216 пикселей.
- [`LdtkAtlasWorldPack::open_with_limits`] принимает `YPackDecodeLimits` и
  `AtlasLimits`. Ограничьте чтение файла до вызова. Открытие проверяет диапазоны,
  отпечатки, связи, области тайлов, структуру и размеры PNG на исходном буфере.
  Затем копирует записи карт и сжатые изображения. Исходный буфер можно освободить.
- До выбора этажа сетки и массивы регионов не создаются. На этаж до 1 048 576 визуальных
  клеток. На привязку до 8 этажей, `12 МиБ` карт, 4 194 304 визуальных клеток
  и 1 048 576 копий регионов, анимаций и кадров. Полная проверка клеток и объектов
  идёт при выборе. Заменяйте живой набор только после успешной привязки.
- Загрузчик отклоняет пакет при пропуске, конфликте или лишней записи. [`WorldError::Level`]
  указывает `iid`, [`WorldError::Texture`] указывает URI. Контрольные суммы
  обнаруживают повреждения. Для проверки происхождения пакета нужен внешний
  механизм доверия. Хост отвечает за декодирование PNG с проверкой CRC,
  ограничением памяти и сверкой размера, затем за загрузку на GPU.
