Фоновая подгрузка и выгрузка этажей `LDtk` из одного `YPack` с общими PNG.
Статус `CodeOnly`. Выбор этажей, очередь задач и время жизни текстур
задаёт приложение. В редакторе для этого пока нет отдельной команды.

Пример двух процессов из корня репозитория. Переносить достаточно файла
`atlas-floors.ypack`. Второй процесс работает с отключённым `source-import`.

```sh
cargo run --locked -p yuyib-tiled --example ldtk_atlases -- build target/ldtk-atlases
cargo run --locked -p yuyib-tiled --no-default-features --example stream_ldtk -- target/ldtk-atlases/atlas-floors.ypack
```

## Подключение к кадру

1. Вне кадра передайте неизменяемый файл с `Read + Seek` в [`LdtkWorldReader::open`].
   Он читает индекс, раскладку и первые 33 байта каждого PNG. Для старого мира
   без PNG остаётся [`super::LdtkWorldPack`]. Версии и байты записей не меняются.
2. Создайте по одному `TextureHandle` на слот [`LdtkWorldReader::atlases`]
   с указанными размерами. Разные URI с одним содержимым делят один слот.
   Передайте таблицу в [`LdtkWorldReader::into_stream`]. Сохраняйте дескрипторы
   действительными до закрытия потока. URI из пакета не открываются как пути.
3. В [`LdtkWorldStream::request`] укажите до восьми `iid`. Первый этаж будет
   активным, остальные доступны через [`LdtkWorldStream::level`]. Повторный
   выбор уже загруженных этажей в другом порядке обходится без чтения.
4. Раз в кадр вызывайте [`LdtkWorldStream::poll`]. Передавайте `WorldJob`
   существующему пулу без ожидания места. На одну задачу приходится максимум
   одна запись YMAP или PNG. При занятой очереди повторите опрос в следующем кадре.
   Один поток держит одну задачу в пуле и один актуальный выбор. Новый выбор
   отменяет прежний после текущей операции. Закрытие не ждёт завершения чтения.
5. При `Ok(Some(ticket))` используйте [`LdtkWorldStream::active`] и
   [`LdtkWorldStream::images`]. Дескрипторы привязаны к сеткам с учётом
   начала этажа и масштаба. Хост проверяет CRC, декодирует PNG и загружает
   пиксели на GPU при первом использовании слота. [`WorldStreamStats::is_cached`]
   подсказывает, какие текстуры можно освободить после завершения их отрисовки.
6. Продолжайте опрос до [`LdtkWorldStream::is_idle`], чтобы пул освободил
   прежние сетки и вытеснил лишние PNG. `request(&[])` выгружает всё.
   [`LdtkWorldStream::cancel`] сохраняет последний выданный набор.

```rust
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_tiled::cook::world::stream::{
    AssetLoadSubmitError, LdtkWorldReader, LdtkWorldStream, WorldJob, WorldStreamLimits,
};

type Stream = LdtkWorldStream<std::fs::File>;

fn open(file: std::fs::File, textures: &mut Assets<Texture>)
    -> Result<Stream, Box<dyn std::error::Error>>
{
    let reader = LdtkWorldReader::open(file)?;
    let mut handles = Vec::new();
    for info in reader.atlases() {
        let [w, h] = info.image_pixel_size;
        handles.push(textures.insert(Texture::new(TextureSize::new(w, h)?)));
    }
    let mut stream = reader.into_stream(textures, &handles, [1.; 2], WorldStreamLimits::default())?;
    let iid = stream.layout().levels[0].iid.clone();
    stream.request(&[&iid])?;
    Ok(stream)
}

fn tick(stream: &mut Stream, textures: &Assets<Texture>,
        submit: impl FnOnce(WorldJob) -> Result<(), AssetLoadSubmitError>)
    -> Result<(), Box<dyn std::error::Error>>
{
    if stream.poll(textures, submit)?.is_some() {
        if let Some(floor) = stream.active() {
            let level = floor.levels.active().ok_or("missing active floor")?;
            let navigation = floor.navigation(&level.id)?;
            let origin = floor.world_at_px(&level.id, [0.; 2])?;
        }
    }
    Ok(())
}
```

## Сохранение правок этажей

Создайте набор через [`LdtkWorldStream::edits`]. Храните его между
переходами. [`LdtkWorldEdits::apply_batch`] принимает команды для одного
выданного этажа по `iid`. Координаты отсчитываются от начала сетки слоя,
включая слои со смещением. Нумерация с нуля в порядке `layers(iid).names`.
Индекс региона общий для всех тайлсетов этажа. Изменение плитки и флагов
независимо от проходимости. Две команды по одному адресу в одной транзакции
отклоняют всю транзакцию. Для сброса есть `ResetTile` и `ResetSolid`.

```rust
use yuyib_tiled::cook::world::stream::{
    LdtkWorldEdits, LdtkWorldStream, LevelEdit, WorldEditError, WorldRequest,
};

fn open_passage(stream: &mut LdtkWorldStream<std::fs::File>,
                edits: &mut LdtkWorldEdits, iid: &str)
                -> Result<WorldRequest, WorldEditError> {
    edits.apply_batch(stream, iid, &[
        LevelEdit::Erase { layer: 0, cell: [1, 0] },
        LevelEdit::Solid { cell: [1, 0], solid: false },
    ])?;
    stream.request_with_edits(&[iid], edits)
}
```

Для каждого перехода используйте [`LdtkWorldStream::request_with_edits`].
Запрос фиксирует версию правок. При изменении набора повторите запрос.
Фоновая задача заново читает YMAP изменённого этажа, накладывает правки
до привязки и сохраняет прежний кадр до успешной выдачи. Готовые соседи
и общие PNG остаются в кэше. При нехватке места на две версии сначала
выполните пустой запрос и дождитесь `is_idle()`. Обычный `request`
показывает исходные данные и не очищает сохранение.

Момент записи выбирает хост. Вне кадра передайте [`LdtkWorldEdits::entry`]
в [`yuyib_assets::write_ypack`] по отдельному пути либо используйте
[`LdtkWorldEdits::encode`]. При следующем открытии перед `into_stream`
вызовите [`LdtkWorldReader::read_edits`] или [`LdtkWorldReader::restore_edits`].
Проверка читает по одному YMAP каждого изменённого этажа без развёртывания
сеток и без чтения тел PNG. Эти чтения предшествуют счётчикам потока.
Отпечаток раскладки и YMAP выявляет несовместимость мира. Аутентификацию
источника обеспечивает хост. Ссылка на набор другого открытия отклоняется.

Отдельный YPack v1 содержит одну запись `yuyib.ldtk.world_edits` версии 1.
Индекс ограничен 2048 байтами. Для всего мира допускается до 65 536 правок
по 16 байт и до 4096 команд на одну транзакцию. Уменьшить оба предела можно
через [`WorldEditLimits`]. Записи упорядочены по этажам раскладки и адресам.
Набор удерживает каталог и разреженные строки отдельно от бюджета этажей.
Старая версия строк остаётся у запроса до конца его обработки. Новая версия
создаётся только для изменяемого этажа. Сериализация и проверка сохранения
требуют временных буферов вне бюджета потока.

## Границы памяти и целостности

- Независимые пределы формата действуют при открытии. Файл до `32 МиБ`,
  индекс до `512 КиБ`, раскладка до `128 КиБ`, до 64 этажей и 64 уникальных
  PNG. Площадь PNG до 16 777 216 пикселей суммарно, сторона до 8192.
  [`LdtkWorldReader::open_with_limits`] позволяет уменьшить бюджеты PNG.
- Один YMAP до `8 МиБ` и 1 048 576 визуальных клеток. На набор до `12 МиБ` YMAP,
  4 194 304 клеток и 1 048 576 элементов привязки регионов и анимаций.
  Контрольные суммы, связи с тайлсетами и полная структура записи проверяются
  при загрузке. Ошибка не меняет показанный набор. Проверки целостности
  предполагают доверенный источник пакета.
- [`WorldStreamLimits::max_bytes`] по умолчанию `128 МиБ`, максимум `256 МиБ`.
  Учитываются одновременно удерживаемые этажи, включая старые до замены.
  Для каждого резервируются длина YMAP, массивы и строки декодера, сетки
  привязки и временные буферы регионов и флагов. Резерв сохраняется до
  выгрузки этажа. Каждый PNG учитывается один раз по сжатой длине плюс
  четыре байта на пиксель. Если наборам тесно вместе, сначала выгрузите
  старые этажи пустым запросом и дождитесь `is_idle()`.
- [`WorldStreamLimits::max_idle_atlas_bytes`] ограничивает часть общего
  бюджета для неиспользуемых PNG, по умолчанию `8 МиБ`. Сначала вытесняются
  давно не использованные слоты. Укажите ноль для освобождения PNG сразу
  после ухода последнего использующего его этажа.
- Счётчики относятся к резервам данных. Отдельно расходуют память индекс
  и служебные структуры, аллокатор, сам читатель, пул задач, декодер
  изображений, GPU и копии, которые создаёт приложение.
