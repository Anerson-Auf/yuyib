use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};

use serde::Serialize;
use tokio::{sync::mpsc, task::JoinHandle};

use super::{
    ClientConfig, ClientEvent, ClientState, ConfigError, DisconnectReason, Encoder, FrameCodec,
    NetworkLimits, Outbound, SendError, session::Session,
};

/// Client facade owning one reconnecting background worker.
pub struct NetClient {
    outbound_tx: mpsc::Sender<Outbound>,
    events_rx: mpsc::Receiver<ClientEvent>,
    state: Arc<AtomicU8>,
    encoder: Encoder,
    worker: Option<JoinHandle<()>>,
}

impl NetClient {
    /// Starts connecting on the current Tokio runtime (I/O and time required).
    ///
    /// For compatibility, invalid settings return a disconnected client with a
    /// queued [`ClientEvent::Error`]. Prefer [`Self::try_connect`] to check startup.
    #[must_use]
    pub fn connect(address: SocketAddr, codec: FrameCodec, config: ClientConfig) -> Self {
        Self::try_connect(address, codec, config).unwrap_or_else(|error| {
            let (outbound_tx, _) = mpsc::channel(1);
            let (events_tx, events_rx) = mpsc::channel(1);
            let _ = events_tx.try_send(ClientEvent::Error(error.to_string()));
            Self {
                outbound_tx,
                events_rx,
                state: Arc::new(AtomicU8::new(ClientState::Disconnected as u8)),
                encoder: Encoder {
                    codec,
                    json: crate::JsonLimits::default(),
                },
                worker: None,
            }
        })
    }

    /// Starts connecting with default limits. TCP establishment is asynchronous.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] for invalid settings or a missing runtime.
    pub fn try_connect(
        address: SocketAddr,
        codec: FrameCodec,
        config: ClientConfig,
    ) -> Result<Self, ConfigError> {
        Self::try_connect_with_limits(address, codec, config, NetworkLimits::default())
    }

    /// Starts connecting with explicit queue, deadline and serialization limits.
    /// The caller must enter a Tokio runtime with I/O and time enabled.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] for invalid settings or a missing runtime.
    pub fn try_connect_with_limits(
        address: SocketAddr,
        codec: FrameCodec,
        config: ClientConfig,
        limits: NetworkLimits,
    ) -> Result<Self, ConfigError> {
        limits.validate(codec, config.heartbeat_interval)?;
        let (outbound_tx, outbound_rx) = mpsc::channel(limits.command_capacity);
        let (events_tx, events_rx) = mpsc::channel(limits.event_capacity);
        let state = Arc::new(AtomicU8::new(ClientState::Connecting as u8));
        let session = Session {
            codec,
            heartbeat_interval: config.heartbeat_interval,
            heartbeat_timeout: config.heartbeat_timeout,
            write_timeout: limits.write_timeout,
        };
        let worker = tokio::spawn(client_worker_loop(
            address,
            session,
            config,
            outbound_rx,
            events_tx,
            Arc::clone(&state),
        ));
        Ok(Self {
            outbound_tx,
            events_rx,
            state,
            encoder: Encoder {
                codec,
                json: limits.json,
            },
            worker: Some(worker),
        })
    }

    /// Returns the current connection state.
    #[must_use]
    pub fn state(&self) -> ClientState {
        match self.state.load(Ordering::Relaxed) {
            1 => ClientState::Connecting,
            2 => ClientState::Connected,
            3 => ClientState::Reconnecting,
            _ => ClientState::Disconnected,
        }
    }

    /// Returns a snapshot of the event backlog for scheduling and diagnostics.
    #[must_use]
    pub fn pending_events(&self) -> usize {
        self.events_rx.len()
    }

    /// Polls for the next client event without blocking.
    pub fn poll_event(&mut self) -> Option<ClientEvent> {
        self.events_rx.try_recv().ok()
    }

    /// Enqueues a bounded JSON frame. Success does not acknowledge delivery.
    ///
    /// # Errors
    ///
    /// Returns [`SendError`] for invalid data or a full or closed command queue.
    pub fn send<T: Serialize>(&self, message_type: &str, payload: &T) -> Result<(), SendError> {
        let permit = self.outbound_tx.try_reserve()?;
        permit.send(self.encoder.encode(message_type, payload)?);
        Ok(())
    }

    /// Cancels pending I/O and retries, discards pending messages and waits for worker exit.
    pub async fn shutdown(mut self) {
        if let Some(worker) = &mut self.worker {
            worker.abort();
            let _ = worker.await;
        }
    }
}

impl Drop for NetClient {
    fn drop(&mut self) {
        if let Some(worker) = &self.worker {
            worker.abort();
        }
    }
}

async fn client_worker_loop(
    address: SocketAddr,
    session: Session,
    config: ClientConfig,
    mut outbound_rx: mpsc::Receiver<Outbound>,
    events_tx: mpsc::Sender<ClientEvent>,
    state: Arc<AtomicU8>,
) {
    let mut retries = 0;
    loop {
        match crate::connect(address, session.codec).await {
            Ok(connection) => {
                retries = 0;
                state.store(ClientState::Connected as u8, Ordering::Relaxed);
                if events_tx.send(ClientEvent::Connected).await.is_err() {
                    return;
                }
                let (reader, writer) = connection.into_inner().into_split();
                let result = session
                    .run(reader, writer, &mut outbound_rx, |frame| {
                        events_tx.try_send(ClientEvent::Message(frame))?;
                        Ok(())
                    })
                    .await;
                state.store(ClientState::Disconnected as u8, Ordering::Relaxed);
                let reason = result.err().unwrap_or(DisconnectReason::RemoteClosed);
                if let DisconnectReason::TransportError(error)
                | DisconnectReason::ProtocolError(error) = &reason
                {
                    let _ = events_tx.send(ClientEvent::Error(error.clone())).await;
                }
                if events_tx
                    .send(ClientEvent::DisconnectedWithReason(reason))
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Err(error) => {
                let _ = events_tx
                    .send(ClientEvent::Error(format!("Connection failed: {error}")))
                    .await;
                if retries >= config.max_reconnect_attempts {
                    state.store(ClientState::Disconnected as u8, Ordering::Relaxed);
                    let _ = events_tx
                        .send(ClientEvent::DisconnectedWithReason(
                            DisconnectReason::ReconnectExhausted,
                        ))
                        .await;
                    return;
                }
                retries += 1;
            }
        }
        // A server at capacity may accept TCP then immediately close it.
        // Back off after established sessions too, or that path loops at line rate.
        state.store(ClientState::Reconnecting as u8, Ordering::Relaxed);
        tokio::time::sleep(config.reconnect_interval).await;
    }
}
