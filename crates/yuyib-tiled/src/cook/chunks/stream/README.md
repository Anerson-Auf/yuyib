# Окна готовой карты в пуле приложения

Откройте неизменяемый пакет через [`ChunkMap::open`] или
[`ChunkMap::open_with_limits`] до начала кадров.
Открытие синхронно читает индекс и общие данные. [`ChunkMap::into_stream`]
переносит единственный `Read + Seek + Send + 'static` вместе с прогретым LRU.
Для чтения всех версий пакета достаточно `--no-default-features`.

[`ChunkStream::atlases`] и [`ChunkStream::take_atlases`] доступны на потоке
приложения даже во время чтения чанка. Для одиночного PNG также подходят
[`ChunkStream::atlas`] и [`ChunkStream::take_atlas`]. [`ChunkStream::replace_map`]
заменяет набор вместе с поколением карты. Храните уже отображаемые текстуры,
пока первое окно и все текстуры нового поколения не готовы одновременно.
Отмена окна не удаляет атласы. [`ChunkStream::close`] освобождает незабранный набор.

## Один кадр

Передайте в `submit` замыкание `|job| pool.try_spawn(job).map(drop).map_err(Into::into)`
для `yuyib_tasks::TaskPool` приложения. Пул должен принять задачу без ожидания
или вернуть отказ и уничтожить её. Не запускайте `job` в потоке кадра.
В каждом кадре вызывайте [`ChunkStream::poll`] один раз, даже при неподвижной
камере. Успешный результат содержит обычную карту для привязки и навигации.

```rust
use std::io::{Read, Seek};
use yuyib_tiled::cook::chunks::stream::{
    AssetLoadSubmitError, ChunkDelivery, ChunkJob, ChunkStream, ChunkStreamError,
};

fn frame<R: Read + Seek + Send + 'static>(
    stream: &mut ChunkStream<R>,
    center: [f64; 2],
    visible: &mut Option<ChunkDelivery>,
    submit: impl FnOnce(ChunkJob) -> Result<(), AssetLoadSubmitError>,
) -> Result<(), ChunkStreamError> {
    stream.update_camera(center, [24., 8.], [8.; 2])?;
    match stream.poll(submit) {
        Ok(Some(ready)) => *visible = Some(ready),
        Ok(None) | Err(ChunkStreamError::Submit(AssetLoadSubmitError::Full { .. })) => {}
        Err(error) => return Err(error),
    }
    Ok(())
}
# let pack = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cooked-v1/chunks.ypack"));
# let mut stream = yuyib_tiled::cook::chunks::ChunkMap::open(std::io::Cursor::new(pack)).unwrap().into_stream();
# let mut visible = None;
# let mut host = yuyib_assets::AssetLoader::<(), ()>::new(Default::default()).unwrap();
# let (done, event) = std::sync::mpsc::sync_channel(1);
# frame(&mut stream, [-4.; 2], &mut visible, |job| {
#     host.try_load("camera", move |_| { job(); done.send(()).unwrap(); Ok(()) }).map(drop)
# }).unwrap();
# assert!(visible.is_none());
# event.recv().unwrap();
# frame(&mut stream, [-4.; 2], &mut visible, |_| panic!("unexpected job")).unwrap();
# assert_eq!(visible.unwrap().frame.map.solid(), [false, true, false]);
```

[`ChunkStream::update_camera`] объединяет запросы одного окна. Возврат к уже
выданному окну отменяет промежуточную цель. Для явного повтора используйте
[`ChunkStream::request`]. При замене пакета откройте новый читатель и передайте
его в [`ChunkStream::replace_map`]. Даже при совпадении координат новое
поколение получит только собственные данные. Опрос сверяет поколение, номер
запроса, начало и размер окна. Ошибки и результаты вытесненных задач пропускаются.

## Нагрузка и остановка

- У потока карты одно место для отправленной задачи и один последний запрос.
  Смена цели вытесняет ожидающий запрос без добавления задач в пул. Опрос
  отправляет не более одной порции. Отказ пула сохраняет запрос и продолжение.
- Первая порция готовит сетку и объекты окна. Каждая обрабатывает до 8 чанков
  по умолчанию, включая попадания. [`ChunkStream::set_chunks_per_task`] принимает
  от 1 до 64. Большое окно потребует нескольких опросов. Между порциями
  рабочий поток свободен для других задач.
- Дополнительно к LRU и индексу хранится до одного собираемого или готового
  окна. После отмены незавершённое окно может оставаться до следующей задачи
  или закрытия. Выданными окнами владеет приложение. Счётчики [`ChunkFrame`]
  относятся к одному успешному запросу, без чтений вытесненных запросов.
- [`ChunkStream::cancel`] снимает запрос. Уже начатый ввод одного чанка
  завершится в пуле. Проверенные данные останутся в кэше. Следующая задача
  дождётся освобождения места через опрос. При замене пакета работающая
  задача может временно удерживать предыдущий читатель и его кэш.
- [`ChunkStream::close`] и `Drop` не ждут завершения задачи и не закрывают
  пул приложения. После ошибки чтения можно повторить запрос. После паники
  читателя в сборке с раскруткой стека требуется замена карты. При потере
  принятой задачи без запуска возвращается [`ChunkStreamError::TaskDropped`].

## Запуск

```sh
cargo run --locked -p yuyib-tiled --example pack_chunks -- target/map-delivery
cargo run --locked -p yuyib-tiled --no-default-features --example stream_chunks -- target/map-delivery/chunks.ypack
```

Консольный пример использует пул `yuyib_assets::AssetLoader` для конечной
серии запросов. Загрузчик хранит историю, поэтому в постоянном цикле удобнее
вызывать `TaskPool::try_spawn` напрямую. Между опросами пример ждёт уведомление
вне кадра. Он считает байты файла, меняет цель четыре раза, сравнивает каждое
окно с отдельным синхронным читателем и показывает попадания в кэш.
Каждый из двух читателей загружает встроенные PNG один раз при открытии.
Счётчик `physical` относится к фоновому читателю после открытия. Для обычной
работы достаточно одного читателя. В `chunks-atlas.ypack` первое окно и
расширение читают по 1153 байта. В `chunks-atlases.ypack` со стороной окна 4
они читают по 2306 байт. Повтор и пустая область в обоих случаях читают ноль.
После пути можно указать сторону квадратного окна вокруг нуля от 2 до
1024 тайлов. Учитывается также общий лимит ячеек визуальных слоёв.
