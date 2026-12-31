use std::{
    collections::HashMap,
    io,
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use serde::Serialize;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    task::{JoinHandle, JoinSet},
    time::{Instant, sleep_until},
};

use super::{
    ClientId, DisconnectReason, Encoder, FrameCodec, NetworkLimits, Outbound, SendError,
    ServerConfig, ServerEvent, session::Session,
};
use crate::BindError;

/// Cumulative admission diagnostics. Per-session failures carry a disconnect reason.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ServerStats {
    /// Connections refused because all session slots were occupied.
    pub rejected_at_capacity: u64,
    /// Connections refused because the application event queue was full.
    pub rejected_event_queue_full: u64,
    /// Operating system failures accepting connections.
    pub accept_errors: u64,
}

#[derive(Default)]
struct Counters {
    rejected_at_capacity: AtomicU64,
    rejected_event_queue_full: AtomicU64,
    accept_errors: AtomicU64,
}

/// Server facade owning the listener, dispatcher and all peer sessions.
pub struct NetServer {
    events_rx: mpsc::Receiver<ServerEvent>,
    commands_tx: mpsc::Sender<Command>,
    local_addr: SocketAddr,
    encoder: Encoder,
    counters: Arc<Counters>,
    worker: JoinHandle<()>,
}

impl NetServer {
    /// Binds and registers the listener with the current Tokio runtime before
    /// spawning any tasks. Both I/O and time drivers must be enabled.
    ///
    /// # Errors
    ///
    /// Returns [`BindError`] for invalid settings, missing runtime or socket errors.
    pub fn bind(
        address: SocketAddr,
        codec: FrameCodec,
        config: ServerConfig,
    ) -> Result<Self, BindError> {
        Self::bind_with_limits(address, codec, config, NetworkLimits::default())
    }

    /// Like [`Self::bind`], with explicit admission, queue and I/O limits.
    ///
    /// # Errors
    ///
    /// Returns [`BindError`] for invalid settings, missing runtime or socket errors.
    pub fn bind_with_limits(
        address: SocketAddr,
        codec: FrameCodec,
        config: ServerConfig,
        limits: NetworkLimits,
    ) -> Result<Self, BindError> {
        let bind_error = |source| BindError { address, source };
        limits
            .validate(codec, config.heartbeat_interval)
            .map_err(|error| bind_error(io::Error::new(io::ErrorKind::InvalidInput, error)))?;
        let listener = std::net::TcpListener::bind(address).map_err(bind_error)?;
        listener.set_nonblocking(true).map_err(bind_error)?;
        let listener = TcpListener::from_std(listener).map_err(bind_error)?;
        let local_addr = listener.local_addr().map_err(bind_error)?;

        let (events_tx, events_rx) = mpsc::channel(limits.event_capacity);
        let (commands_tx, commands_rx) = mpsc::channel(limits.command_capacity);
        let counters = Arc::new(Counters::default());
        let session = Session {
            codec,
            heartbeat_interval: config.heartbeat_interval,
            heartbeat_timeout: config.heartbeat_timeout,
            write_timeout: limits.write_timeout,
        };
        let worker = tokio::spawn(server_worker_loop(
            listener,
            session,
            limits,
            commands_rx,
            events_tx,
            Arc::clone(&counters),
        ));
        Ok(Self {
            events_rx,
            commands_tx,
            local_addr,
            encoder: Encoder {
                codec,
                json: limits.json,
            },
            counters,
            worker,
        })
    }

    /// Returns the actual listener address, including a dynamically allocated port.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Takes a non-blocking snapshot of admission counters.
    #[must_use]
    pub fn stats(&self) -> ServerStats {
        ServerStats {
            rejected_at_capacity: self.counters.rejected_at_capacity.load(Ordering::Relaxed),
            rejected_event_queue_full: self
                .counters
                .rejected_event_queue_full
                .load(Ordering::Relaxed),
            accept_errors: self.counters.accept_errors.load(Ordering::Relaxed),
        }
    }

    /// Returns a snapshot of the event backlog for scheduling and diagnostics.
    #[must_use]
    pub fn pending_events(&self) -> usize {
        self.events_rx.len()
    }

    /// Polls for the next server event without blocking.
    pub fn poll_event(&mut self) -> Option<ServerEvent> {
        self.events_rx.try_recv().ok()
    }

    /// Enqueues a JSON frame for one client. Disconnected IDs are ignored by the worker.
    ///
    /// # Errors
    ///
    /// Returns [`SendError`] for invalid data or a full or closed command queue.
    pub fn send<T: Serialize>(
        &self,
        id: ClientId,
        name: &str,
        payload: &T,
    ) -> Result<(), SendError> {
        let permit = self.commands_tx.try_reserve()?;
        permit.send(Command::Send(id, self.encoder.encode(name, payload)?));
        Ok(())
    }

    /// Enqueues one JSON frame for all currently connected peers.
    ///
    /// # Errors
    ///
    /// Returns [`SendError`] for invalid data or a full or closed command queue.
    pub fn broadcast<T: Serialize>(&self, name: &str, payload: &T) -> Result<(), SendError> {
        self.enqueue_broadcast(name, payload, None)
    }

    /// Enqueues one JSON frame for all peers except the given client.
    ///
    /// # Errors
    ///
    /// Returns [`SendError`] for invalid data or a full or closed command queue.
    pub fn broadcast_except<T: Serialize>(
        &self,
        name: &str,
        payload: &T,
        except: ClientId,
    ) -> Result<(), SendError> {
        self.enqueue_broadcast(name, payload, Some(except))
    }

    fn enqueue_broadcast<T: Serialize>(
        &self,
        name: &str,
        payload: &T,
        except: Option<ClientId>,
    ) -> Result<(), SendError> {
        let permit = self.commands_tx.try_reserve()?;
        permit.send(Command::Broadcast(
            self.encoder.encode(name, payload)?,
            except,
        ));
        Ok(())
    }

    /// Requests immediate cancellation of a peer, even if its write is blocked.
    ///
    /// # Errors
    ///
    /// Returns [`SendError`] for a full or closed server command queue.
    pub fn disconnect(&self, id: ClientId) -> Result<(), SendError> {
        self.commands_tx.try_send(Command::Disconnect(id))?;
        Ok(())
    }

    /// Stops accepting, discards pending messages and waits for all sessions to exit.
    pub async fn shutdown(mut self) {
        self.events_rx.close();
        let _ = (&mut self.worker).await;
    }
}

impl Drop for NetServer {
    fn drop(&mut self) {
        // The worker's JoinSet aborts every child when dropped.
        self.worker.abort();
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;

enum Command {
    Send(ClientId, Outbound),
    Broadcast(Outbound, Option<ClientId>),
    Disconnect(ClientId),
}

struct Peer {
    outbound: mpsc::Sender<Outbound>,
    stop: Option<oneshot::Sender<DisconnectReason>>,
}

impl Peer {
    fn stop(&mut self, reason: DisconnectReason) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(reason);
        }
    }

    fn enqueue(&mut self, frame: Outbound) {
        if self.stop.is_some()
            && matches!(
                self.outbound.try_send(frame),
                Err(mpsc::error::TrySendError::Full(_))
            )
        {
            self.stop(DisconnectReason::PeerQueueFull);
        }
    }
}

// Neither network I/O nor a peer's available capacity can suspend the dispatcher.
fn dispatch(clients: &mut HashMap<ClientId, Peer>, command: Command) {
    match command {
        Command::Send(id, frame) => {
            if let Some(peer) = clients.get_mut(&id) {
                peer.enqueue(frame);
            }
        }
        Command::Broadcast(frame, except) => {
            for (&id, peer) in clients {
                if Some(id) != except {
                    peer.enqueue(Arc::clone(&frame));
                }
            }
        }
        Command::Disconnect(id) => {
            if let Some(peer) = clients.get_mut(&id) {
                peer.stop(DisconnectReason::AdminDisconnect);
            }
        }
    }
}

async fn server_worker_loop(
    listener: TcpListener,
    session: Session,
    limits: NetworkLimits,
    mut commands: mpsc::Receiver<Command>,
    events: mpsc::Sender<ServerEvent>,
    counters: Arc<Counters>,
) {
    let mut clients = HashMap::new();
    let mut sessions = JoinSet::new();
    let mut next_id = 1;
    let mut retry_at = None;
    loop {
        tokio::select! {
            () = events.closed() => break,
            finished = sessions.join_next(), if !sessions.is_empty() => {
                match finished {
                    Some(Ok(id)) => { clients.remove(&id); }
                    Some(Err(_)) => clients.retain(|_, peer: &mut Peer| !peer.outbound.is_closed()),
                    None => {}
                }
            }
            accepted = async {
                if let Some(at) = retry_at { sleep_until(at).await; }
                listener.accept().await
            } => {
                let Ok((stream, _)) = accepted else {
                    counters.accept_errors.fetch_add(1, Ordering::Relaxed);
                    retry_at = Some(Instant::now() + Duration::from_millis(100));
                    continue;
                };
                retry_at = None;
                if sessions.len() >= limits.max_clients {
                    counters.rejected_at_capacity.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                let id = next_id;
                if events.try_send(ServerEvent::ClientConnected(id)).is_err() {
                    counters.rejected_event_queue_full.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                next_id += 1;
                let _ = stream.set_nodelay(true);
                let (outbound, rx) = mpsc::channel(limits.peer_capacity);
                let (stop, cancelled) = oneshot::channel();
                clients.insert(id, Peer { outbound, stop: Some(stop) });
                sessions.spawn(serve_peer(id, stream, session, rx, cancelled, events.clone()));
            }
            command = commands.recv() => {
                let Some(command) = command else { break };
                dispatch(&mut clients, command);
                // Give ready writers a turn even when the facade has queued a burst.
                tokio::task::yield_now().await;
            }
        }
    }
    drop(listener);
    sessions.shutdown().await;
}

async fn serve_peer(
    id: ClientId,
    stream: TcpStream,
    session: Session,
    mut outbound: mpsc::Receiver<Outbound>,
    stop: oneshot::Receiver<DisconnectReason>,
    events: mpsc::Sender<ServerEvent>,
) -> ClientId {
    let (reader, writer) = stream.into_split();
    let reason = tokio::select! {
        biased;
        reason = stop => reason.unwrap_or(DisconnectReason::LocalShutdown),
        result = session.run(reader, writer, &mut outbound, |frame| {
            events.try_send(ServerEvent::ClientMessage(id, frame))?;
            Ok(())
        }) => result.err().unwrap_or(DisconnectReason::RemoteClosed),
    };
    // Only this bounded session slot may wait for a terminal event. Its socket
    // and queued payloads are released before waiting for the application.
    drop(outbound);
    let _ = events
        .send(ServerEvent::ClientDisconnectedWithReason(id, reason))
        .await;
    id
}
