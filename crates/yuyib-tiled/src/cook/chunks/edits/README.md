# Локальные правки чанков Tiled

[`ChunkEdits`] хранит изменения отдельно от пакета карты. [`EditableWindow`]
применяет их после синхронного чтения или выдачи окна из пула приложения.
Исходные страницы остаются в LRU. Правки переживают вытеснение страницы
и работают даже на пустом участке, где в пакете нет чанка.

Статус `CodeOnly`. Решение о сохранении и месте хранения принимает приложение.

```rust
use std::io::Cursor;
use yuyib_game_2d::TileFlip2d;
use yuyib_tiled::{TiledRegion, cook::chunks::{ChunkMap, edits::{ChunkEdit, ChunkEditLimits}}};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
# let pack = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cooked-v1/chunks-atlases.ypack"));
let mut map = ChunkMap::open(Cursor::new(pack))?;
let limits = ChunkEditLimits { max_edits: 128, max_batch: 8 };
let mut edits = map.edits(limits)?;
let mut window = map.load_editable(TiledRegion::new([-2, -1], [2, 1]))?;
let cell = [-1, -1];
edits.apply_batch(&[
    ChunkEdit::Paint { layer: 0, cell, region: 1, flip: TileFlip2d::NONE },
    ChunkEdit::Solid { cell, solid: false },
])?;
assert_eq!(window.apply(&edits)?, 2);
assert_eq!(window.frame().map.cells()[1], Some(1));
assert!(!window.frame().map.solid()[1]);
let bytes = edits.encode()?;
edits.apply_batch(&[ChunkEdit::ResetTile { layer: 0, cell }])?;
assert_eq!(window.apply(&edits)?, 1);
assert_eq!(window.frame().map.cells()[1], Some(2));
assert!(!window.frame().map.solid()[1]);

let mut reopened = ChunkMap::open(Cursor::new(pack))?;
let mut saved = reopened.edits(limits)?;
saved.restore(&bytes)?;
let mut next = reopened.load_editable(TiledRegion::new(cell, [1, 1]))?;
next.apply(&saved)?;
assert_eq!(next.into_frame().map.cells(), [Some(1)]);
# Ok(())
# }
```

## Когда применять правки

Ключ плитки состоит из номера визуального слоя в `visual_layers()` и мировых
координат клетки `[x, y]` в тайлах карты. Координаты имеют тип `i32`. Из них
не нужно вычитать начало окна. Нумерация слоёв и регионов начинается с нуля.
`layer` задаёт позицию в готовой карте, исходный `id` Tiled не используется.
`region` выбирает регион в общем списке всех тайлсетов в порядке привязки.
Смещения слоёв, параллакс, анимации, объекты и порядок текстур сохраняются.

- `Paint` заменяет плитку и три флага отражения. `Erase` очищает её вместе
  с флагами. `ResetTile` возвращает исходное значение.
- `Solid` задаёт общий для всех слоёв запрет прохода. `ResetSolid` возвращает
  исходную маску. Смена картинки сама по себе не меняет проходимость.
  Если после наложения вызвать `apply_collision_layers`, эта политика может
  снова заблокировать проход.
- [`ChunkEdits::apply_batch`] проверяет все команды до замены набора. Один ключ
  можно указать один раз за транзакцию. Плитка и проходимость в одной клетке
  имеют разные ключи. Для лимита записей важен итог после всех сбросов.

Держите набор у хоста. [`ChunkMap::into_stream`] сохраняет поколение карты.
После [`ChunkStream::poll_editable`] вызовите [`EditableWindow::apply`] с
актуальными правками, даже если они появились во время чтения. При изменении
набора повторите `apply` для уже показанного окна. Ввод с диска не нужен.
[`EditableWindow::restore_source`] снимает правки только с этого окна.
Передайте `window.into_frame().map` обычным методам привязки текстур.

## Сохранение и границы

[`ChunkEdits::map_id`] использует проверенный отпечаток каталога `YDIR`.
Он учитывает шаблон карты, привязки, координаты и контрольные суммы страниц.
Это дешёвая проверка совместимости. Подлинность файла должен проверять хост.
Байты самих страниц проверяются при обращении или через [`ChunkMap::verify_all`].
Чужой каталог даёт `WrongMap`, повторное открытие того же пакета или замена
через [`ChunkStream::replace_map`] создаёт новое поколение. Попытка применить
старый набор к его окну даёт `WrongGeneration`. Создайте новый набор через
[`ChunkMap::edits`] или [`ChunkStream::edits`] и явно восстановите сохранение.

Отдельный `YPack` версии 1 содержит одну запись `yuyib.tiled.chunk_edits`
схемы 1. Для атомарной записи по выбранному хостом пути передайте
`&[edits.entry()]` в [`yuyib_assets::write_ypack`]. [`ChunkEdits::read_from`]
читает с начала `Read + Seek` и проверяет размер, заголовок, число строк,
индекс и привязку к карте до выделения буфера данных. Для памяти есть [`ChunkEdits::encode`] и
[`ChunkEdits::restore`]. Повреждённые записи, неверные индексы, повторы
и превышение бюджета оставляют прежний набор целым. Пути из пакета не открываются.

- До 65 536 записей по 16 байт, до 4096 команд на транзакцию. Хост может
  снизить оба предела. Нулевой `max_batch` допускает загрузку без команд.
- В памяти до `1 МиБ` под записи и до `1 МиБ` на исходные значения каждого
  редактируемого окна. Окно сохраняет ёмкость под максимальное число
  наложенных записей. Слияние временно держит старый и новый наборы
  плюс до `64 КиБ` на сортировку команд.
- В файле 12 байт заголовка, до 2048 байт индекса, 71 байт отпечатка и
  по 16 байт на запись. Верхняя граница 1 050 707 байт уменьшается вместе
  с `max_edits`. `read_from` выделяет один буфер данных после проверки индекса.
  `restore` использует переданный срез без копирования. Эти расходы учитываются
  отдельно от кэша страниц.

## Два процесса без исходников

Из корня репозитория подготовьте каталог только с `chunks-atlases.ypack`
из `crates/yuyib-tiled/tests/fixtures/cooked-v1`. Первый запуск создаёт
или заменяет в нём `edits.ypack`. Второй читает оба файла.

```sh
cargo run --locked -p yuyib-tiled --no-default-features --example chunk_edits -- save target/map-delivery
cargo run --locked -p yuyib-tiled --no-default-features --example chunk_edits -- load target/map-delivery
```

При кэше на одну страницу повторное обращение к левому окну читает 0 байт.
Переход вправо и возврат читают по 1153 байта. Оба процесса сверяют правки,
привязку двух текстур, путь через открытую клетку и сброс к исходнику.
