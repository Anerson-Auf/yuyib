# TCP и доставка сообщений

`yuyib-net` — экспериментальный TCP transport. Приложение выбирает
`SocketAddr` и владеет Tokio runtime. Для high-level API войдите в runtime
с включёнными I/O и time (`Builder::enable_all()`). Если вы используете
`current_thread`, runtime выполняет задачи только во время `block_on`.
Сам по себе `enter()` на таком runtime не запускает обмен.

## Выбор API

| API | Кто управляет соединением | Как ограничивается нагрузка |
| --- | --- | --- |
| `FrameCodec`, `TcpServer`, `TcpConnection` | Приложение вызывает async accept, read и write | `FrameLimits` и ожидание записи в TCP |
| `JsonConnection` | Приложение задаёт `JsonMessageSpec` для каждой операции | Дополнительно `JsonLimits` при сериализации и перед разбором JSON |
| `NetServer`, `NetClient` | Фоновые задачи принимают подключения, обрабатывают heartbeat и события. Клиент повторяет подключение | `NetworkLimits`, очереди, deadline записи и отключение при перегрузке |

### Последовательный обмен

Все три API используют один wire format с полями в big-endian.

```text
u32 body_length | u16 protocol_version | u16 type_length | UTF-8 type | payload
```

`body_length` исключает сам префикс. `MessageType` принимает непустые
ASCII-имена по грамматике `[A-Za-z0-9._-]+`. По умолчанию body ограничен
1 MiB, имя типа — 256 байтами. Перед выделением памяти под body
`read_frame` проверяет заявленную длину. EOF между кадрами даёт
`FrameReadError::EndOfStream`, внутри префикса или body —
`FrameReadError::Truncated`.

```rust,no_run
use yuyib_net::{FrameCodec, FrameLimits, TcpServer};

# async fn run() -> Result<(), Box<dyn std::error::Error>> {
let codec = FrameCodec::new(FrameLimits::default())?;
let server = TcpServer::bind(([127, 0, 0, 1], 43000).into(), codec).await?;
let mut peer = server.accept().await?.connection;
let frame = peer.read_frame().await?;
peer.write_frame(&frame).await?;
# Ok(())
# }
```

Пока выполняется `read_frame`, часть кадра может находиться внутри future.
При использовании `select!` закрепите эту future через `tokio::pin!` и
продолжайте опрашивать её после других ветвей. При отмене незавершённой
записи закройте соединение, поскольку часть кадра могла уйти в сеть.
Low-level API оставляет таймауты и очереди приложению.

`JsonConnection` проверяет version и type до десериализации. Стандартный
предел JSON равен 512 KiB. При выборе собственного лимита учитывайте ещё
четыре байта фиксированных полей и длину имени внутри body.

## Фоновые сессии

`NetServer::bind` регистрирует неблокирующий listener в Tokio до возврата
`Ok`. Для настройки лимитов есть `bind_with_limits` и
`NetClient::try_connect_with_limits`. Они проверяют параметры до запуска
задач. Успешный `try_connect` означает запуск клиента, установку TCP
подтверждает `ClientEvent::Connected`. Совместимый `NetClient::connect`
при неверных настройках возвращает отключённый клиент с событием
`ClientEvent::Error`.

```rust,no_run
use yuyib_net::{
    ClientConfig, FrameCodec, FrameLimits, NetClient, NetServer,
    NetworkLimits, ServerConfig,
};

# async fn run() -> Result<(), Box<dyn std::error::Error>> {
let codec = FrameCodec::new(FrameLimits::default())?;
let limits = NetworkLimits { max_clients: 16, peer_capacity: 8, ..NetworkLimits::default() };
let server = NetServer::bind_with_limits(
    ([127, 0, 0, 1], 0).into(), codec, ServerConfig::default(), limits,
)?;
let client = NetClient::try_connect(server.local_addr(), codec, ClientConfig::default())?;
// Сохраните оба объекта на время работы приложения и регулярно вызывайте poll_event().
# client.shutdown().await;
# server.shutdown().await;
# Ok(())
# }
```

Исходящие сообщения используют версию 1. Имена `sys.ping` и `sys.pong`
зарезервированы для heartbeat. Имя должно помещаться в лимит типа
(минимум 8 байт). По умолчанию ping отправляется сразу и затем раз в
4 секунды. Проверка ответа выполняется на очередном tick с таймаутом
8 секунд. Нулевой `heartbeat_interval` недопустим. Нулевой
`heartbeat_timeout` отключает проверку ответа, ping продолжает отправляться.

### Что означает успешный send

`send`, `broadcast` и `broadcast_except` сериализуют JSON в ограниченный
буфер до помещения кадра в очередь. Эффективный предел равен меньшему из
`json.max_json_bytes` и `max_frame_bytes - 4 - type_length`. Для broadcast
байты одного кадра разделяются между адресатами.

`Ok(())` подтверждает только постановку команды в локальную очередь.
Сервер выбирает адресатов при обработке команды и игнорирует уже
отключённые ID. Протокол не подтверждает приём сообщения и не повторяет
частично отправленный кадр после разрыва. Ещё не извлечённые из очереди
клиента команды могут попасть в следующую сессию. Проверяйте актуальность
таких команд в прикладном протоколе.

| Ситуация | Поведение |
| --- | --- |
| Некорректный тип, превышение лимита или ошибка сериализации | Синхронный `SendError::InvalidType`, `Encode` или `Json` |
| Локальная очередь заполнена или worker остановлен | `SendError::QueueFull` или `Closed`. Команда не принята |
| Очередь конкретного peer заполнена | Сервер отменяет его сессию с `PeerQueueFull` и продолжает доставку остальным |
| Истёк deadline записи, в том числе ping или pong | Сессия закрывается с `WriteTimeout` |
| Очередь событий не вмещает очередное сообщение | Сессия закрывается с `EventQueueFull`. Событие отключения ждёт свободного места без удержания сокета |
| Нет места для сессии или события подключения | Сервер закрывает новый сокет. Счётчики отказов и ошибок accept доступны в `server.stats()` |

Читайте причины через `ClientEvent::DisconnectedWithReason` и
`ServerEvent::ClientDisconnectedWithReason`. Клиент повторяет неудачные
попытки TCP-подключения с интервалом `reconnect_interval` до
`max_reconnect_attempts`. Успешное подключение сбрасывает счётчик.
После разрыва установленной сессии первая попытка также ждёт
`reconnect_interval`, чтобы не перегружать сервер при отказе в приёме.
Для завершения вызовите `shutdown().await` до остановки runtime. Метод
отменяет задачи и ожидает их завершения. При обычном `drop` отмена
запрашивается без ожидания. В обоих случаях очередь не досылается.

### Лимиты и ECS

По умолчанию `NetworkLimits` допускает 64 сессии, 16 исходящих кадров
на серверную сессию, 128 команд и 256 событий на каждый объект API.
Deadline записи одного кадра равен 5 секундам. В лимит сессий входят
задачи, ожидающие публикации события отключения. Все ёмкости и deadline
записи должны быть положительными.

Ёмкости измеряются в элементах. Например, 16 различных исходящих payload
по 512 KiB занимают до 8 MiB на peer плюс заголовки и служебные данные.
Подбирайте размеры кадров, число сессий и очереди вместе. Входящие события
содержат `WireFrame`, ограниченный `FrameLimits`. До вызова `MessageRouter`
приложение отвечает за проверку версии, допустимого размера и смысла
сообщений. Router выбирает обработчик по имени типа и разбирает JSON.

С feature `ecs` добавьте ресурсы `NetworkClient` или `NetworkServer`,
зарегистрируйте соответствующие `EcsClientEvent` и `EcsServerEvent` и
запускайте `poll_client_events_system` и `poll_server_events_system`
перед обработчиками. По умолчанию каждая система переносит до 64 событий
за вызов. Ресурс `NetworkEventBudget { client: 16, server: 32 }`
задаёт независимые бюджеты. Ноль приостанавливает опрос этой стороны.
Остаток сохраняет порядок в ограниченной очереди. Длину очереди можно
проверить через `pending_events()`. При длительной паузе очередь может
заполниться.

TCP transport не включает TLS, аутентификацию, rate limiting, репликацию
ECS или matchmaking. Выбор доступных интерфейсов и контроль доступа
остаются за приложением.

[Справочник yuyib-net](../api/yuyib_net/index.html)
