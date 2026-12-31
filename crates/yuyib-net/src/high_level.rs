use std::{collections::HashMap, error::Error, fmt, sync::Arc, time::Duration};

use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::{Semaphore, mpsc};

use crate::{
    FRAME_FIXED_BYTES, FrameCodec, FrameEncodeError, JsonLimits, JsonSendError, MessageType,
    MessageTypeError, ProtocolVersion, WireFrame, encode_json_bounded,
};

mod client;
mod server;
mod session;
#[cfg(test)]
mod tests;

pub use client::NetClient;
pub use server::{NetServer, ServerStats};

/// Unique identifier for a connected client session.
pub type ClientId = u64;

/// Connection lifecycle states of a network client.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClientState {
    /// Client is not connected and is not attempting to connect.
    Disconnected = 0,
    /// Client is attempting to establish the initial connection.
    Connecting = 1,
    /// Client is actively connected to the server.
    Connected = 2,
    /// Client has lost connection and is trying to reconnect.
    Reconnecting = 3,
}

/// Events emitted by a high-level client.
#[derive(Clone, Debug)]
pub enum ClientEvent {
    /// Dispatched once connection is established.
    Connected,
    /// Dispatched when disconnected from the server.
    Disconnected,
    /// Disconnected with a detailed reason.
    DisconnectedWithReason(DisconnectReason),
    /// Dispatched when a custom application message frame is received.
    Message(WireFrame),
    /// Dispatched when an error occurs during connection or I/O.
    Error(String),
}

/// Events emitted by a high-level server.
#[derive(Clone, Debug)]
pub enum ServerEvent {
    /// Dispatched when a new client connects.
    ClientConnected(ClientId),
    /// Dispatched when a client session terminates.
    ClientDisconnected(ClientId),
    /// Dispatched when a client session terminates with a reason.
    ClientDisconnectedWithReason(ClientId, DisconnectReason),
    /// Dispatched when a client sends a custom application message frame.
    ClientMessage(ClientId, WireFrame),
}

/// Reason why a network session ended.
#[derive(Clone, Debug)]
pub enum DisconnectReason {
    /// Local shutdown requested.
    LocalShutdown,
    /// The connection was explicitly terminated by the server.
    AdminDisconnect,
    /// Remote side closed the transport socket.
    RemoteClosed,
    /// Heartbeat timeout while waiting for pong.
    HeartbeatTimeout,
    /// Retry budget exhausted while reconnecting (client-side only).
    ReconnectExhausted,
    /// The peer failed to consume its bounded outbound queue.
    PeerQueueFull,
    /// The application did not drain its bounded event queue in time.
    EventQueueFull,
    /// A frame could not be fully written before its deadline.
    WriteTimeout,
    /// Underlying transport error.
    TransportError(String),
    /// Unexpected protocol parsing or decoding error.
    ProtocolError(String),
}

/// Configuration settings for the network client.
#[derive(Clone, Copy, Debug)]
pub struct ClientConfig {
    /// Interval at which the client sends ping heartbeats.
    pub heartbeat_interval: Duration,
    /// Timeout duration to wait for a pong response before disconnecting.
    pub heartbeat_timeout: Duration,
    /// Delay between consecutive reconnection attempts.
    pub reconnect_interval: Duration,
    /// Maximum number of reconnect retries before giving up.
    pub max_reconnect_attempts: usize,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            heartbeat_interval: Duration::from_secs(4),
            heartbeat_timeout: Duration::from_secs(8),
            reconnect_interval: Duration::from_secs(2),
            max_reconnect_attempts: 5,
        }
    }
}

/// Configuration settings for the network server.
#[derive(Clone, Copy, Debug)]
pub struct ServerConfig {
    /// Interval at which the server sends ping heartbeats.
    pub heartbeat_interval: Duration,
    /// Timeout duration to wait for a client's pong response.
    pub heartbeat_timeout: Duration,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            heartbeat_interval: Duration::from_secs(4),
            heartbeat_timeout: Duration::from_secs(8),
        }
    }
}

/// Limits for the high-level TCP workers. Queue capacities count items, not bytes.
#[derive(Clone, Copy, Debug)]
pub struct NetworkLimits {
    /// Maximum queued commands per facade.
    pub command_capacity: usize,
    /// Maximum queued events per facade.
    pub event_capacity: usize,
    /// Maximum simultaneous sessions, including sessions reporting termination (server only).
    pub max_clients: usize,
    /// Maximum queued outbound frames per client on the server.
    pub peer_capacity: usize,
    /// Deadline for writing one complete frame, including heartbeat traffic.
    pub write_timeout: Duration,
    /// Additional bound for outgoing JSON, clamped to the available frame payload.
    pub json: JsonLimits,
}

impl Default for NetworkLimits {
    fn default() -> Self {
        Self {
            command_capacity: 128,
            event_capacity: 256,
            max_clients: 64,
            peer_capacity: 16,
            write_timeout: Duration::from_secs(5),
            json: JsonLimits::default(),
        }
    }
}

/// Invalid high-level configuration or missing Tokio context.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigError {
    /// A named setting is outside its supported range.
    InvalidSetting(&'static str),
    /// The codec cannot carry the built-in ping and pong frames.
    HeartbeatTypeTooLong,
    /// There is no current Tokio runtime.
    NoRuntime,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSetting(name) => write!(f, "invalid network setting: {name}"),
            Self::HeartbeatTypeTooLong => f.write_str("message type limit cannot hold sys.ping"),
            Self::NoRuntime => f.write_str("enter a Tokio runtime with I/O and time enabled"),
        }
    }
}

impl Error for ConfigError {}

impl NetworkLimits {
    fn validate(self, codec: FrameCodec, interval: Duration) -> Result<(), ConfigError> {
        for (name, value) in [
            ("command_capacity", self.command_capacity),
            ("event_capacity", self.event_capacity),
            ("peer_capacity", self.peer_capacity),
            ("max_clients", self.max_clients),
        ] {
            if !(1..=Semaphore::MAX_PERMITS).contains(&value) {
                return Err(ConfigError::InvalidSetting(name));
            }
        }
        for (name, duration) in [
            ("heartbeat_interval", interval),
            ("write_timeout", self.write_timeout),
        ] {
            if duration.is_zero() || std::time::Instant::now().checked_add(duration).is_none() {
                return Err(ConfigError::InvalidSetting(name));
            }
        }
        self.json
            .validate()
            .map_err(|_| ConfigError::InvalidSetting("max_json_bytes"))?;
        if codec.limits().max_type_name_bytes < "sys.ping".len() {
            return Err(ConfigError::HeartbeatTypeTooLong);
        }
        tokio::runtime::Handle::try_current().map_err(|_| ConfigError::NoRuntime)?;
        Ok(())
    }
}

/// Synchronous failure to prepare or enqueue a high-level command.
#[derive(Debug)]
pub enum SendError {
    /// The message type violates the wire grammar.
    InvalidType(MessageTypeError),
    /// The message exceeds the JSON budget or could not be serialized.
    Json(JsonSendError),
    /// The message type or frame exceeds the codec limits.
    Encode(FrameEncodeError),
    /// The local command queue is full. No message was enqueued.
    QueueFull,
    /// The background worker has stopped.
    Closed,
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidType(error) => error.fmt(f),
            Self::Json(error) => error.fmt(f),
            Self::Encode(error) => error.fmt(f),
            Self::QueueFull => f.write_str("network command queue full"),
            Self::Closed => f.write_str("network worker stopped"),
        }
    }
}

impl Error for SendError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidType(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::Encode(error) => Some(error),
            Self::QueueFull | Self::Closed => None,
        }
    }
}

impl<T> From<mpsc::error::TrySendError<T>> for SendError {
    fn from(error: mpsc::error::TrySendError<T>) -> Self {
        match error {
            mpsc::error::TrySendError::Full(_) => Self::QueueFull,
            mpsc::error::TrySendError::Closed(_) => Self::Closed,
        }
    }
}

// Encode once per command. A broadcast shares this allocation across all peers.
type Outbound = Arc<Vec<u8>>;

#[derive(Clone, Copy)]
struct Encoder {
    codec: FrameCodec,
    json: JsonLimits,
}

impl Encoder {
    fn encode<T: Serialize>(&self, name: &str, value: &T) -> Result<Outbound, SendError> {
        let limits = self.codec.limits();
        if name.len() > limits.max_type_name_bytes {
            return Err(SendError::Encode(FrameEncodeError::TypeNameTooLarge {
                actual: name.len(),
                limit: limits.max_type_name_bytes,
            }));
        }
        let message_type = MessageType::new(name).map_err(SendError::InvalidType)?;
        let available = limits.max_frame_bytes - FRAME_FIXED_BYTES - name.len();
        let payload = encode_json_bounded(value, available.min(self.json.max_json_bytes))
            .map_err(SendError::Json)?;
        let frame = WireFrame::new(ProtocolVersion::new(1), message_type, payload);
        self.codec
            .encode(&frame)
            .map(Arc::new)
            .map_err(SendError::Encode)
    }
}

type MessageHandler<Ctx> =
    Box<dyn FnMut(&mut Ctx, ClientId, &[u8]) -> Result<(), serde_json::Error> + Send + Sync>;

/// Message router dispatcher to register type-safe JSON callback handlers.
pub struct MessageRouter<Ctx> {
    handlers: HashMap<String, MessageHandler<Ctx>>,
}

impl<Ctx> Default for MessageRouter<Ctx> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Ctx> MessageRouter<Ctx> {
    /// Creates a new empty message router.
    #[must_use]
    pub fn new() -> Self {
        Self {
            handlers: HashMap::new(),
        }
    }

    /// Registers a handler for a given message type name.
    pub fn register<T, F>(&mut self, message_type: impl Into<String>, mut handler: F)
    where
        T: DeserializeOwned + 'static,
        F: FnMut(&mut Ctx, ClientId, T) + Send + Sync + 'static,
    {
        let wrapped = move |ctx: &mut Ctx, client_id: ClientId, payload: &[u8]| {
            let value: T = serde_json::from_slice(payload)?;
            handler(ctx, client_id, value);
            Ok(())
        };
        self.handlers.insert(message_type.into(), Box::new(wrapped));
    }

    /// Handles an incoming wire frame by routing it to its registered callback.
    ///
    /// Returns `Ok(true)` if the message was routed successfully, `Ok(false)` if
    /// no handler matches, or `Err` if deserialization fails.
    ///
    /// # Errors
    ///
    /// Returns a `serde_json::Error` if payload parsing fails.
    pub fn handle(
        &mut self,
        context: &mut Ctx,
        client_id: ClientId,
        frame: &WireFrame,
    ) -> Result<bool, serde_json::Error> {
        if let Some(handler) = self.handlers.get_mut(frame.message_type().as_str()) {
            handler(context, client_id, frame.payload())?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}
