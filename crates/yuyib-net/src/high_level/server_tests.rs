use super::*;
use crate::{FrameLimits, MessageType, ProtocolVersion, WireFrame};
use tokio::time::timeout;

async fn sockets() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (client, accepted) = tokio::join!(
        TcpStream::connect(listener.local_addr().unwrap()),
        listener.accept()
    );
    (client.unwrap(), accepted.unwrap().0)
}

#[tokio::test]
async fn saturated_peer_is_cancelled_and_live_peer_receives_the_broadcast() {
    timeout(Duration::from_secs(5), async {
        let session = Session {
            codec: FrameCodec::new(FrameLimits::default()).unwrap(),
            heartbeat_interval: Duration::from_secs(10),
            heartbeat_timeout: Duration::ZERO,
            write_timeout: Duration::from_secs(2),
        };
        let expected = WireFrame::new(
            ProtocolVersion::new(1),
            MessageType::new("notice").unwrap(),
            b"42".to_vec(),
        );
        let packet = Arc::new(session.codec.encode(&expected).unwrap());
        let (events, mut received) = mpsc::channel(2);
        let mut clients = HashMap::new();
        let mut prepare = |id, stream| {
            let (outbound, rx) = mpsc::channel(1);
            let (stop, cancelled) = oneshot::channel();
            clients.insert(
                id,
                Peer {
                    outbound,
                    stop: Some(stop),
                },
            );
            serve_peer(id, stream, session, rx, cancelled, events.clone())
        };
        let (_slow, socket) = sockets().await;
        let slow = prepare(1, socket);
        let (mut live, socket) = sockets().await;
        let fast = prepare(2, socket);

        // Deliberately hold both session futures unpolled while filling only
        // peer 1. This cannot depend on OS socket buffers or scheduler timing.
        dispatch(
            &mut clients,
            Command::Broadcast(Arc::clone(&packet), Some(2)),
        );
        dispatch(&mut clients, Command::Broadcast(packet, None));
        let check = async {
            assert!(matches!(
                received.recv().await,
                Some(ServerEvent::ClientDisconnectedWithReason(
                    1,
                    DisconnectReason::PeerQueueFull
                ))
            ));
            loop {
                let frame = session.codec.read_frame(&mut live).await.unwrap();
                if frame.message_type().as_str() != "sys.ping" {
                    assert_eq!(frame, expected);
                    break;
                }
            }
            dispatch(&mut clients, Command::Disconnect(2));
            assert!(matches!(
                received.recv().await,
                Some(ServerEvent::ClientDisconnectedWithReason(
                    2,
                    DisconnectReason::AdminDisconnect
                ))
            ));
        };
        tokio::join!(slow, fast, check);
    })
    .await
    .unwrap();
}
