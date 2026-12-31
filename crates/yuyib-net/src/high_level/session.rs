use std::time::Duration;

use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    sync::mpsc,
    time::{MissedTickBehavior, interval, timeout},
};

use super::{DisconnectReason, FrameCodec, MessageType, Outbound, ProtocolVersion, WireFrame};
use crate::FrameReadError;

#[derive(Clone, Copy)]
pub(super) struct Session {
    pub codec: FrameCodec,
    pub heartbeat_interval: Duration,
    pub heartbeat_timeout: Duration,
    pub write_timeout: Duration,
}

impl Session {
    // All writes, including control frames, are terminal on timeout. A cancelled
    // write_all may already have put a partial frame on the wire.
    async fn write(
        &self,
        output: &mut (impl AsyncWrite + Unpin),
        bytes: &[u8],
    ) -> Result<(), DisconnectReason> {
        timeout(self.write_timeout, output.write_all(bytes))
            .await
            .map_err(|_| DisconnectReason::WriteTimeout)?
            .map_err(|error| DisconnectReason::TransportError(error.to_string()))
    }

    fn control_frame(
        &self,
        version: ProtocolVersion,
        name: &str,
    ) -> Result<Vec<u8>, DisconnectReason> {
        let kind = MessageType::new(name).expect("static heartbeat message type");
        self.codec
            .encode(&WireFrame::new(version, kind, Vec::new()))
            .map_err(|error| DisconnectReason::ProtocolError(error.to_string()))
    }

    pub async fn run(
        self,
        mut input: impl AsyncRead + Unpin,
        mut output: impl AsyncWrite + Unpin,
        outbound: &mut mpsc::Receiver<Outbound>,
        mut deliver: impl FnMut(WireFrame) -> Result<(), DisconnectReason>,
    ) -> Result<(), DisconnectReason> {
        let ping = self.control_frame(ProtocolVersion::new(1), "sys.ping")?;
        let mut ticks = interval(self.heartbeat_interval);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let miss_limit = self
            .heartbeat_timeout
            .as_nanos()
            .div_ceil(self.heartbeat_interval.as_nanos());
        let mut missed = 0_u128;
        loop {
            // read_frame owns its partial prefix and body. Keep polling the same
            // future after EVERY outbound write and heartbeat until it completes.
            let read = self.codec.read_frame(&mut input);
            tokio::pin!(read);
            let frame = loop {
                tokio::select! {
                    result = &mut read => break result.map_err(read_failure)?,
                    next = outbound.recv() => {
                        let bytes = next.ok_or(DisconnectReason::LocalShutdown)?;
                        self.write(&mut output, &bytes).await?;
                    }
                    _ = ticks.tick() => {
                        if miss_limit != 0 && missed >= miss_limit {
                            return Err(DisconnectReason::HeartbeatTimeout);
                        }
                        missed = missed.saturating_add(1);
                        self.write(&mut output, &ping).await?;
                    }
                }
            };
            match frame.message_type().as_str() {
                "sys.ping" => {
                    let pong = self.control_frame(frame.version(), "sys.pong")?;
                    self.write(&mut output, &pong).await?;
                }
                "sys.pong" => missed = 0,
                _ => deliver(frame)?,
            }
        }
    }
}

fn read_failure(error: FrameReadError) -> DisconnectReason {
    match error {
        FrameReadError::EndOfStream => DisconnectReason::RemoteClosed,
        FrameReadError::Io { .. } => DisconnectReason::TransportError(error.to_string()),
        _ => DisconnectReason::ProtocolError(error.to_string()),
    }
}

impl<T> From<mpsc::error::TrySendError<T>> for DisconnectReason {
    fn from(error: mpsc::error::TrySendError<T>) -> Self {
        match error {
            mpsc::error::TrySendError::Full(_) => Self::EventQueueFull,
            mpsc::error::TrySendError::Closed(_) => Self::LocalShutdown,
        }
    }
}
