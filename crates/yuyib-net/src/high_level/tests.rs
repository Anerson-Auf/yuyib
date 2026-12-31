use std::{future::poll_fn, io, net::SocketAddr, pin::Pin, task::Poll, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, duplex},
    net::TcpStream,
    sync::mpsc,
    time::{advance, timeout},
};

use super::{
    ClientConfig, ClientEvent, ClientState, ConfigError, DisconnectReason, FrameCodec, JsonLimits,
    JsonSendError, MessageType, NetClient, NetServer, NetworkLimits, ProtocolVersion, SendError,
    ServerConfig, ServerEvent, WireFrame, session::Session,
};
use crate::{FrameEncodeError, FrameLimits};

const DEADLINE: Duration = Duration::from_secs(5);

fn address() -> SocketAddr {
    ([127, 0, 0, 1], 0).into()
}

fn codec() -> FrameCodec {
    FrameCodec::new(FrameLimits {
        max_frame_bytes: 64,
        max_type_name_bytes: 16,
    })
    .unwrap()
}

fn session() -> Session {
    Session {
        codec: codec(),
        heartbeat_interval: Duration::from_secs(1),
        heartbeat_timeout: Duration::ZERO,
        write_timeout: Duration::from_secs(2),
    }
}

fn frame(name: &str, data: &[u8]) -> WireFrame {
    WireFrame::new(
        ProtocolVersion::new(1),
        MessageType::new(name).unwrap(),
        data.to_vec(),
    )
}

async fn server_event(server: &mut NetServer) -> ServerEvent {
    loop {
        if let Some(event) = server.poll_event() {
            return event;
        }
        tokio::task::yield_now().await;
    }
}

async fn client_event(client: &mut NetClient) -> ClientEvent {
    loop {
        if let Some(event) = client.poll_event() {
            return event;
        }
        tokio::task::yield_now().await;
    }
}

#[test]
fn no_runtime_is_a_startup_error() {
    assert!(matches!(
        NetClient::try_connect(address(), codec(), ClientConfig::default()),
        Err(ConfigError::NoRuntime)
    ));
    let error = NetServer::bind(address(), codec(), ServerConfig::default())
        .err()
        .unwrap();
    assert_eq!(error.source.kind(), io::ErrorKind::InvalidInput);
}

#[tokio::test]
async fn registered_listener_exchanges_frames_and_shutdown_joins_sessions() {
    timeout(DEADLINE, async {
        let mut server = NetServer::bind(address(), codec(), ServerConfig::default()).unwrap();
        let bound = server.local_addr();
        assert_ne!(bound.port(), 0);
        assert!(NetServer::bind(bound, codec(), ServerConfig::default()).is_err());
        let mut client = NetClient::try_connect(bound, codec(), ClientConfig::default()).unwrap();
        assert!(matches!(client_event(&mut client).await, ClientEvent::Connected));
        let ServerEvent::ClientConnected(id) = server_event(&mut server).await else { panic!() };
        client.send("hello", &42).unwrap();
        server.send(id, "welcome", &true).unwrap();
        assert!(matches!(server_event(&mut server).await,
            ServerEvent::ClientMessage(sender, value) if sender == id && value == frame("hello", b"42")));
        assert!(matches!(client_event(&mut client).await,
            ClientEvent::Message(value) if value == frame("welcome", b"true")));
        client.shutdown().await;
        assert!(matches!(server_event(&mut server).await,
            ServerEvent::ClientDisconnectedWithReason(peer, _) if peer == id));

        // Stop the server with a live session blocked in a partial prefix.
        let mut raw = TcpStream::connect(bound).await.unwrap();
        assert!(matches!(server_event(&mut server).await, ServerEvent::ClientConnected(_)));
        raw.write_all(&[0, 0]).await.unwrap();
        server.shutdown().await;
        let mut bytes = Vec::new();
        if let Err(error) = raw.read_to_end(&mut bytes).await {
            assert_eq!(error.kind(), io::ErrorKind::ConnectionReset);
        }
        assert!(TcpStream::connect(bound).await.is_err());
    }).await.unwrap();
}

#[tokio::test]
async fn invalid_settings_fail_before_workers_start() {
    let bad_client = ClientConfig {
        heartbeat_interval: Duration::ZERO,
        ..ClientConfig::default()
    };
    assert!(matches!(
        NetClient::try_connect(address(), codec(), bad_client),
        Err(ConfigError::InvalidSetting("heartbeat_interval"))
    ));
    let mut inert = NetClient::connect(address(), codec(), bad_client);
    assert_eq!(inert.state(), ClientState::Disconnected);
    assert!(matches!(inert.poll_event(), Some(ClientEvent::Error(_))));
    assert!(matches!(inert.send("item", &1), Err(SendError::Closed)));

    let bad_server = ServerConfig {
        heartbeat_interval: Duration::ZERO,
        ..ServerConfig::default()
    };
    assert!(NetServer::bind(address(), codec(), bad_server).is_err());
    let defaults = NetworkLimits::default();
    for limits in [
        NetworkLimits {
            command_capacity: 0,
            ..defaults
        },
        NetworkLimits {
            event_capacity: usize::MAX,
            ..defaults
        },
        NetworkLimits {
            max_clients: 0,
            ..defaults
        },
        NetworkLimits {
            peer_capacity: 0,
            ..defaults
        },
        NetworkLimits {
            write_timeout: Duration::ZERO,
            ..defaults
        },
        NetworkLimits {
            json: JsonLimits { max_json_bytes: 0 },
            ..defaults
        },
    ] {
        assert!(
            NetServer::bind_with_limits(address(), codec(), ServerConfig::default(), limits)
                .is_err()
        );
    }
    let small = FrameCodec::new(FrameLimits {
        max_frame_bytes: 12,
        max_type_name_bytes: 7,
    })
    .unwrap();
    assert!(matches!(
        NetClient::try_connect(address(), small, ClientConfig::default()),
        Err(ConfigError::HeartbeatTypeTooLong)
    ));
}

#[derive(Default)]
struct CountedSequence(std::cell::Cell<usize>);

impl serde::Serialize for CountedSequence {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq((0..100).inspect(|_| self.0.set(self.0.get() + 1)))
    }
}

#[tokio::test]
async fn all_facade_sends_reject_oversize_before_enqueue_and_report_full() {
    let limits = NetworkLimits {
        command_capacity: 1,
        json: JsonLimits { max_json_bytes: 4 },
        ..NetworkLimits::default()
    };
    let server =
        NetServer::bind_with_limits(address(), codec(), ServerConfig::default(), limits).unwrap();
    let client = NetClient::try_connect_with_limits(
        server.local_addr(),
        codec(),
        ClientConfig::default(),
        limits,
    )
    .unwrap();
    let oversized = CountedSequence::default();
    for result in [
        client.send("x", &oversized),
        server.send(1, "x", &oversized),
        server.broadcast("x", &oversized),
        server.broadcast_except("x", &oversized, 1),
    ] {
        assert!(matches!(
            result,
            Err(SendError::Json(JsonSendError::PayloadTooLarge {
                limit: 4,
                ..
            }))
        ));
    }
    // A post-hoc check on an unbounded Vec would visit all 400 elements.
    assert!(oversized.0.get() < 20);
    assert!(matches!(
        client.send("a b", &1),
        Err(SendError::InvalidType(_))
    ));
    assert!(matches!(
        server.broadcast(&"x".repeat(17), &1),
        Err(SendError::Encode(FrameEncodeError::TypeNameTooLarge {
            limit: 16,
            ..
        }))
    ));
    // No yield on this current-thread runtime: exactly one free slot on each side.
    server.broadcast("x", &"ab").unwrap();
    client.send("x", &"ab").unwrap();
    assert!(matches!(client.send("x", &1), Err(SendError::QueueFull)));
    assert!(matches!(server.disconnect(1), Err(SendError::QueueFull)));

    let server = NetServer::bind(address(), codec(), ServerConfig::default()).unwrap();
    assert!(matches!(
        server.broadcast("type", &"x".repeat(55)),
        Err(SendError::Json(JsonSendError::PayloadTooLarge {
            limit: 56,
            ..
        }))
    ));
    server.broadcast("type", &"x".repeat(54)).unwrap();
}

// Poll the real shared client/server loop exactly once, through all ready
// branches, until the next I/O, timer or command is needed.
async fn drive_once<F: Future>(mut task: Pin<&mut F>) {
    poll_fn(|cx| {
        assert!(task.as_mut().poll(cx).is_pending(), "session ended early");
        Poll::Ready(())
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn every_split_survives_outbound_and_heartbeat_without_losing_the_next_frame() {
    let inbound = frame("event", b"fragmented");
    let bytes = codec().encode(&inbound).unwrap();
    let outgoing = frame("reply", b"ok");
    let ping = frame("sys.ping", b"");
    for cut in 1..bytes.len() {
        let (mut peer, stream) = duplex(256);
        let (reader, writer) = tokio::io::split(stream);
        let (tx, mut rx) = mpsc::channel(1);
        let (events, mut delivered) = mpsc::channel(2);
        let task = session().run(reader, writer, &mut rx, |value| {
            events.try_send(value)?;
            Ok(())
        });
        tokio::pin!(task);
        drive_once(task.as_mut()).await;
        advance(Duration::from_millis(1)).await;
        drive_once(task.as_mut()).await;
        assert_eq!(
            timeout(DEADLINE, codec().read_frame(&mut peer))
                .await
                .unwrap()
                .unwrap(),
            ping
        );

        peer.write_all(&bytes[..cut]).await.unwrap();
        drive_once(task.as_mut()).await;
        tx.try_send(codec().encode(&outgoing).unwrap().into())
            .unwrap();
        drive_once(task.as_mut()).await;
        assert_eq!(
            timeout(DEADLINE, codec().read_frame(&mut peer))
                .await
                .unwrap()
                .unwrap(),
            outgoing
        );
        advance(Duration::from_secs(1)).await;
        drive_once(task.as_mut()).await;
        assert_eq!(
            timeout(DEADLINE, codec().read_frame(&mut peer))
                .await
                .unwrap()
                .unwrap(),
            ping
        );
        assert!(delivered.try_recv().is_err());

        peer.write_all(&bytes[cut..]).await.unwrap();
        peer.write_all(&bytes).await.unwrap();
        drive_once(task.as_mut()).await;
        assert_eq!(delivered.try_recv().unwrap(), inbound, "cut {cut}");
        assert_eq!(
            delivered.try_recv().unwrap(),
            inbound,
            "next frame after cut {cut}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn stalled_write_is_terminal_for_heartbeat_and_application_frames() {
    for application in [true, false] {
        let (reader, _input) = duplex(1);
        let (writer, _blocked) = duplex(1);
        let (tx, mut rx) = mpsc::channel(1);
        if application {
            tx.try_send(codec().encode(&frame("data", b"hi")).unwrap().into())
                .unwrap();
        }
        let result = timeout(DEADLINE, session().run(reader, writer, &mut rx, |_| Ok(()))).await;
        assert!(matches!(result, Ok(Err(DisconnectReason::WriteTimeout))));
    }
}

#[tokio::test]
async fn admission_and_event_caps_are_observable_and_shutdown_never_waits_for_drain() {
    timeout(DEADLINE, async {
        for max_clients in [1, 2] {
            let limits = NetworkLimits {
                max_clients,
                event_capacity: 1,
                ..NetworkLimits::default()
            };
            let mut server =
                NetServer::bind_with_limits(address(), codec(), ServerConfig::default(), limits)
                    .unwrap();
            let mut accepted = TcpStream::connect(server.local_addr()).await.unwrap();
            while server.pending_events() == 0 {
                tokio::task::yield_now().await;
            }
            let _rejected = TcpStream::connect(server.local_addr()).await.unwrap();
            while server.stats().rejected_at_capacity + server.stats().rejected_event_queue_full
                == 0
            {
                tokio::task::yield_now().await;
            }
            assert_eq!(
                server.stats().rejected_at_capacity,
                u64::from(max_clients == 1)
            );
            assert_eq!(
                server.stats().rejected_event_queue_full,
                u64::from(max_clients == 2)
            );

            codec()
                .write_frame(&mut accepted, &frame("overflow", b"42"))
                .await
                .unwrap();
            // The socket closes even though the one event slot is still held by Connected.
            accepted.read_to_end(&mut Vec::new()).await.unwrap();
            if max_clients == 1 {
                assert!(matches!(
                    server_event(&mut server).await,
                    ServerEvent::ClientConnected(1)
                ));
                assert!(matches!(
                    server_event(&mut server).await,
                    ServerEvent::ClientDisconnectedWithReason(1, DisconnectReason::EventQueueFull)
                ));
            }
            server.shutdown().await;
        }
    })
    .await
    .unwrap();
}

#[cfg(feature = "ecs")]
#[tokio::test]
async fn ecs_respects_independent_budgets_and_keeps_backlog_in_order() {
    use crate::{
        EcsClientEvent, EcsServerEvent, NetworkClient, NetworkEventBudget, NetworkServer,
        poll_client_events_system, poll_server_events_system,
    };
    use bevy_ecs::{
        message::Messages,
        prelude::{Schedule, World},
    };

    timeout(DEADLINE, async {
        let server = NetServer::bind(address(), codec(), ServerConfig::default()).unwrap();
        let client =
            NetClient::try_connect(server.local_addr(), codec(), ClientConfig::default()).unwrap();
        while server.pending_events() != 1 || client.pending_events() != 1 {
            tokio::task::yield_now().await;
        }
        for index in 1..=3 {
            client.send("to-server", &index).unwrap();
            server.broadcast("to-client", &index).unwrap();
        }
        while server.pending_events() != 4 || client.pending_events() != 4 {
            tokio::task::yield_now().await;
        }

        let mut world = World::new();
        world.insert_resource(NetworkClient::new(client));
        world.insert_resource(NetworkServer::new(server));
        world.insert_resource(NetworkEventBudget {
            client: 1,
            server: 2,
        });
        world.init_resource::<Messages<EcsClientEvent>>();
        world.init_resource::<Messages<EcsServerEvent>>();
        let mut schedule = Schedule::default();
        schedule.add_systems((poll_client_events_system, poll_server_events_system));
        schedule.run(&mut world);
        assert_eq!(world.resource::<Messages<EcsClientEvent>>().len(), 1);
        assert_eq!(world.resource::<Messages<EcsServerEvent>>().len(), 2);
        world.resource_mut::<NetworkEventBudget>().client = 0;
        schedule.run(&mut world);
        assert_eq!(world.resource::<Messages<EcsClientEvent>>().len(), 1);
        assert_eq!(world.resource::<Messages<EcsServerEvent>>().len(), 4);
        world.remove_resource::<NetworkEventBudget>();
        schedule.run(&mut world);
        let mut messages = world.resource_mut::<Messages<EcsClientEvent>>();
        let mut drained = messages.drain();
        assert!(matches!(drained.next(), Some(EcsClientEvent::Connected)));
        for data in [b"1", b"2", b"3"] {
            assert!(matches!(drained.next(),
                Some(EcsClientEvent::Message(value)) if value.payload() == data));
        }
        assert!(drained.next().is_none());
    })
    .await
    .unwrap();
}

#[test]
fn sync_bind_inside_entered_runtime_registers_before_returning() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut server = {
        let _entered = runtime.enter();
        NetServer::bind(address(), codec(), ServerConfig::default()).unwrap()
    };
    runtime.block_on(async {
        timeout(DEADLINE, async {
            let mut socket = TcpStream::connect(server.local_addr()).await.unwrap();
            assert!(matches!(
                server_event(&mut server).await,
                ServerEvent::ClientConnected(1)
            ));
            socket.write_all(&65_u32.to_be_bytes()).await.unwrap();
            assert!(matches!(
                server_event(&mut server).await,
                ServerEvent::ClientDisconnectedWithReason(1, DisconnectReason::ProtocolError(_))
            ));
            server.shutdown().await;
        })
        .await
        .unwrap();
    });
}

#[tokio::test]
async fn client_shutdown_cancels_the_reconnect_delay_after_remote_close() {
    timeout(DEADLINE, async {
        let listener = tokio::net::TcpListener::bind(address()).await.unwrap();
        let config = ClientConfig {
            reconnect_interval: Duration::from_secs(60),
            ..ClientConfig::default()
        };
        let mut client =
            NetClient::try_connect(listener.local_addr().unwrap(), codec(), config).unwrap();
        let (mut socket, _) = listener.accept().await.unwrap();
        assert!(matches!(
            client_event(&mut client).await,
            ClientEvent::Connected
        ));
        socket.shutdown().await.unwrap();
        assert!(matches!(
            client_event(&mut client).await,
            ClientEvent::DisconnectedWithReason(DisconnectReason::RemoteClosed)
        ));
        assert_eq!(client.state(), ClientState::Reconnecting);
        client.shutdown().await;
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn missing_pongs_exhaust_the_heartbeat_budget() {
    let session = Session {
        heartbeat_timeout: Duration::from_secs(2),
        ..session()
    };
    let (reader, _input) = duplex(64);
    let (writer, _output) = duplex(64);
    let (_tx, mut rx) = mpsc::channel(1);
    let result = timeout(DEADLINE, session.run(reader, writer, &mut rx, |_| Ok(()))).await;
    assert!(matches!(
        result,
        Ok(Err(DisconnectReason::HeartbeatTimeout))
    ));
}
