//! Timestamp queries for complete command encoders and optional graph callbacks.

use std::{
    error::Error,
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

use wgpu::{Buffer, BufferUsages, CommandEncoder, Device, DeviceType, Features, QuerySet, Queue};

use crate::{RenderDeviceId, RenderFrame, RenderPassId, RenderPhase};

/// Pending readbacks, including finished samples that the caller has not polled.
pub const GPU_TIMING_SLOTS: usize = 4;
/// Graph callbacks measured per frame in [`GpuTimingMode::FrameAndGraph`].
pub const MAX_GPU_TIMED_PASSES: usize = 16;

/// Requested when creating a renderer. Existing constructors keep timings off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpuTimingMode {
    /// No extra device features, queries or readback buffers.
    #[default]
    Disabled,
    /// Two timestamps surrounding the frame, including clear and post-processing.
    Frame,
    /// Frame timestamps plus the first [`MAX_GPU_TIMED_PASSES`] graph callbacks.
    FrameAndGraph,
}

/// Why an optional timing request fell back to ordinary rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuTimingUnavailable {
    /// The adapter identifies itself as a software renderer.
    SoftwareAdapter,
    /// The adapter lacks timestamp queries.
    MissingTimestampQuery,
    /// Pass-boundary queries alone cannot bracket a complete encoder.
    MissingEncoderTimestamps,
    /// Device creation with the optional features failed. A baseline device was opened.
    DeviceRequestRejected,
    /// The created device does not expose both requested timestamp features.
    DeviceFeaturesMissing,
    /// The queue did not report a finite, positive number of nanoseconds per tick.
    InvalidTimestampPeriod,
}

/// Actual state of the timing path, independent of CPU graph diagnostics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GpuTimingStatus {
    /// Timing was not requested.
    Disabled,
    /// The renderer is functional without timing resources.
    Unavailable(GpuTimingUnavailable),
    /// Hardware queries are enabled on this renderer's device.
    Active {
        /// Requested recording scope.
        mode: GpuTimingMode,
        /// Nanoseconds per tick reported by the queue.
        period_ns: f32,
    },
    /// A readback failure disabled further queries for this device.
    Failed(GpuTimingError),
}

/// Bounded readback backlog and counters since the latest reset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuTimingStats {
    /// Current feature and readback status.
    pub status: GpuTimingStatus,
    /// Occupied slots, including discarded mappings awaiting completion.
    pub pending_frames: usize,
    /// Frames rendered without a sample because every slot was occupied.
    pub skipped_frames: u64,
    /// Frame timestamp pairs rejected during readback.
    pub invalid_frames: u64,
}

/// A counter pair cannot be interpreted as a positive GPU interval.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GpuTimestampError {
    /// The counter moved backwards or wrapped. Its hardware width is unknown.
    Reversed,
    /// The pair has no measurable elapsed time at nanosecond resolution.
    BelowResolution,
    /// The duration cannot be represented.
    Overflow,
}

impl fmt::Display for GpuTimestampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Reversed => "timestamp counter reversed or wrapped",
            Self::BelowResolution => "interval below timestamp resolution",
            Self::Overflow => "timestamp interval exceeds the duration range",
        })
    }
}

impl Error for GpuTimestampError {}

/// Errors reported by a non-blocking timing poll.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GpuTimingError {
    /// Polling the device failed.
    DevicePoll,
    /// The asynchronous mapping failed for this frame serial.
    MapFailed(u64),
    /// The completed mapping did not expose the requested range.
    MappedRange(u64),
    /// Too few timestamp bytes were available for the submitted queries.
    TruncatedReadback(u64),
    /// The frame was discarded. Following samples can still be read.
    InvalidTimestamps(u64, GpuTimestampError),
}

impl fmt::Display for GpuTimingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DevicePoll => f.write_str("GPU timing device poll failed"),
            Self::MapFailed(id) => write!(f, "GPU timestamp mapping failed for frame {id}"),
            Self::MappedRange(id) => write!(f, "GPU timestamp range unavailable for frame {id}"),
            Self::TruncatedReadback(id) => write!(f, "incomplete GPU timestamps for frame {id}"),
            Self::InvalidTimestamps(id, reason) => {
                write!(f, "invalid GPU timestamps for frame {id} ({reason})")
            }
        }
    }
}

impl Error for GpuTimingError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidTimestamps(_, error) => Some(error),
            _ => None,
        }
    }
}

/// GPU interval around a graph callback. Nested intervals can overlap.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GpuPassTiming {
    /// Zero-based graph invocation within the frame, including nested graphs.
    pub graph_index: u64,
    /// Pass ID local to the graph that recorded it.
    pub pass: RenderPassId,
    /// Render phase of this callback.
    pub phase: RenderPhase,
    /// Whether the callback completed successfully on the CPU.
    pub succeeded: bool,
    /// Hardware duration, or the reason this pair is unusable.
    pub gpu_duration: Result<Duration, GpuTimestampError>,
}

/// One completed GPU frame. No CPU timing is substituted for missing queries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GpuFrameTiming {
    /// Device on which this frame was recorded.
    pub device_id: RenderDeviceId,
    /// Same identity as [`RenderFrame::frame_serial`].
    pub frame_serial: u64,
    /// Physical dimensions of the outer target at submission.
    pub size: [u32; 2],
    /// Counter difference before conversion with the queue period.
    pub elapsed_ticks: u64,
    /// GPU interval from before the clear through the final rendering commands.
    pub gpu_duration: Duration,
    /// Graph timings in callback entry order, without copying arbitrary labels.
    pub passes: Vec<GpuPassTiming>,
    /// Additional callbacks rendered past the per-frame query budget.
    pub omitted_passes: u64,
}

fn timestamp_features() -> Features {
    Features::TIMESTAMP_QUERY | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
}

fn unsupported(device_type: DeviceType, features: Features) -> Option<GpuTimingUnavailable> {
    if device_type == DeviceType::Cpu {
        Some(GpuTimingUnavailable::SoftwareAdapter)
    } else if !features.contains(Features::TIMESTAMP_QUERY) {
        Some(GpuTimingUnavailable::MissingTimestampQuery)
    } else if !features.contains(Features::TIMESTAMP_QUERY_INSIDE_ENCODERS) {
        Some(GpuTimingUnavailable::MissingEncoderTimestamps)
    } else {
        None
    }
}

fn timing_status(
    mode: GpuTimingMode,
    unavailable: Option<GpuTimingUnavailable>,
    features: Features,
    period_ns: f32,
) -> GpuTimingStatus {
    if mode == GpuTimingMode::Disabled {
        GpuTimingStatus::Disabled
    } else if let Some(reason) = unavailable {
        GpuTimingStatus::Unavailable(reason)
    } else if !features.contains(timestamp_features()) {
        GpuTimingStatus::Unavailable(GpuTimingUnavailable::DeviceFeaturesMissing)
    } else if !period_ns.is_finite() || period_ns <= 0.0 {
        GpuTimingStatus::Unavailable(GpuTimingUnavailable::InvalidTimestampPeriod)
    } else {
        GpuTimingStatus::Active { mode, period_ns }
    }
}

pub(crate) async fn request_device<E>(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
    label: &str,
    mode: GpuTimingMode,
    adapter_error: fn(wgpu::RequestAdapterError) -> E,
    device_error: fn(wgpu::RequestDeviceError) -> E,
) -> Result<(wgpu::Adapter, Device, Queue, GpuTimer), E> {
    let options = wgpu::RequestAdapterOptions {
        compatible_surface: surface,
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    };
    let mut adapter = instance
        .request_adapter(&options)
        .await
        .map_err(adapter_error)?;
    let mut unavailable = if mode == GpuTimingMode::Disabled {
        None
    } else {
        unsupported(adapter.get_info().device_type, adapter.features())
    };
    let mut descriptor = wgpu::DeviceDescriptor {
        label: Some(label),
        required_limits: crate::required_device_limits(),
        ..Default::default()
    };
    if mode != GpuTimingMode::Disabled && unavailable.is_none() {
        descriptor.required_features = timestamp_features();
    }
    let (device, queue) = match adapter.request_device(&descriptor).await {
        Ok(pair) => pair,
        Err(error) if descriptor.required_features.is_empty() => return Err(device_error(error)),
        Err(_) => {
            // Each adapter can be used for only one device request.
            adapter = instance
                .request_adapter(&options)
                .await
                .map_err(adapter_error)?;
            descriptor.required_features = Features::empty();
            unavailable = Some(GpuTimingUnavailable::DeviceRequestRejected);
            adapter
                .request_device(&descriptor)
                .await
                .map_err(device_error)?
        }
    };
    let period_ns = if descriptor.required_features.is_empty() {
        0.0
    } else {
        queue.get_timestamp_period()
    };
    let status = timing_status(mode, unavailable, device.features(), period_ns);
    let timer = GpuTimer::new(&device, status);
    Ok((adapter, device, queue, timer))
}

const PENDING: u8 = 0;
const READY: u8 = 1;
const MAP_FAILED: u8 = 2;

struct Pass {
    graph_index: u64,
    id: RenderPassId,
    phase: RenderPhase,
    succeeded: bool,
}

struct Frame {
    serial: u64,
    size: [u32; 2],
    passes: Vec<Pass>,
    omitted: u64,
}

impl Frame {
    fn query_count(&self) -> u32 {
        2 + self.passes.len() as u32 * 2
    }

    fn decode(
        &self,
        bytes: &[u8],
        period_ns: f32,
        device_id: RenderDeviceId,
    ) -> Result<GpuFrameTiming, GpuTimingError> {
        let (words, _) = bytes.as_chunks::<8>();
        if words.len() < self.query_count() as usize {
            return Err(GpuTimingError::TruncatedReadback(self.serial));
        }
        let interval = |index: usize| {
            let start = u64::from_le_bytes(words[index * 2]);
            let end = u64::from_le_bytes(words[index * 2 + 1]);
            // Subtract as integers first. Absolute ticks need not fit in f64's mantissa.
            let ticks = end.checked_sub(start).ok_or(GpuTimestampError::Reversed)?;
            let seconds = ticks as f64 * f64::from(period_ns) / 1e9;
            let duration =
                Duration::try_from_secs_f64(seconds).map_err(|_| GpuTimestampError::Overflow)?;
            if duration.is_zero() {
                return Err(GpuTimestampError::BelowResolution);
            }
            Ok((ticks, duration))
        };
        let (elapsed_ticks, gpu_duration) =
            interval(0).map_err(|error| GpuTimingError::InvalidTimestamps(self.serial, error))?;
        let passes = self
            .passes
            .iter()
            .enumerate()
            .map(|(i, pass)| GpuPassTiming {
                graph_index: pass.graph_index,
                pass: pass.id,
                phase: pass.phase,
                succeeded: pass.succeeded,
                gpu_duration: interval(i + 1).map(|(_, duration)| duration),
            })
            .collect();
        Ok(GpuFrameTiming {
            device_id,
            frame_serial: self.serial,
            size: self.size,
            elapsed_ticks,
            gpu_duration,
            passes,
            omitted_passes: self.omitted,
        })
    }
}

/// A slot is owned by exactly one encoder until its mapping is consumed.
pub(crate) struct Slot {
    queries: QuerySet,
    resolve: Buffer,
    readback: Buffer,
    completion: Arc<AtomicU8>,
    frame: Frame,
    include_graph: bool,
    next_graph: u64,
    discard: bool,
}

impl Slot {
    fn new(device: &Device, include_graph: bool) -> Self {
        let passes = if include_graph {
            MAX_GPU_TIMED_PASSES
        } else {
            0
        };
        let count = 2 + 2 * passes as u32;
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("yuyib frame timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count,
        });
        let buffer = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: u64::from(count * wgpu::QUERY_SIZE),
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            queries,
            resolve: buffer(
                "yuyib timestamp resolve",
                BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
            ),
            readback: buffer(
                "yuyib timestamp readback",
                BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            ),
            completion: Arc::new(AtomicU8::new(PENDING)),
            frame: Frame {
                serial: 0,
                size: [0; 2],
                passes: Vec::with_capacity(passes),
                omitted: 0,
            },
            include_graph,
            next_graph: 0,
            discard: false,
        }
    }

    fn begin(&mut self, encoder: &mut CommandEncoder, serial: u64, size: [u32; 2]) {
        self.frame.serial = serial;
        self.frame.size = size;
        self.frame.passes.clear();
        self.frame.omitted = 0;
        self.next_graph = 0;
        self.discard = false;
        encoder.write_timestamp(&self.queries, 0);
    }

    fn submit(&mut self, mut encoder: CommandEncoder, queue: &Queue) {
        encoder.write_timestamp(&self.queries, 1);
        let count = self.frame.query_count();
        let bytes = u64::from(count * wgpu::QUERY_SIZE);
        encoder.resolve_query_set(&self.queries, 0..count, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, bytes);
        queue.submit([encoder.finish()]);
        self.map_readback(bytes);
    }

    fn map_readback(&self, bytes: u64) {
        self.completion.store(PENDING, Ordering::Relaxed);
        let completion = Arc::clone(&self.completion);
        self.readback
            .slice(..bytes)
            .map_async(wgpu::MapMode::Read, move |result| {
                let state = if result.is_ok() { READY } else { MAP_FAILED };
                completion.store(state, Ordering::Release);
            });
    }

    fn consume(
        &self,
        device_id: RenderDeviceId,
        period_ns: f32,
    ) -> Result<Option<GpuFrameTiming>, GpuTimingError> {
        let result = if self.discard {
            Ok(None)
        } else {
            let bytes = u64::from(self.frame.query_count() * wgpu::QUERY_SIZE);
            self.readback
                .slice(..bytes)
                .get_mapped_range()
                .map_err(|_| GpuTimingError::MappedRange(self.frame.serial))
                .and_then(|view| self.frame.decode(&view, period_ns, device_id))
                .map(Some)
        };
        self.readback.unmap();
        result
    }
}

impl RenderFrame<'_> {
    pub(crate) fn begin_gpu_graph(&mut self) -> Option<u64> {
        let slot = self.timing.as_deref_mut()?;
        if !slot.include_graph {
            return None;
        }
        let index = slot.next_graph;
        slot.next_graph = slot.next_graph.saturating_add(1);
        Some(index)
    }

    pub(crate) fn begin_gpu_pass(
        &mut self,
        graph: Option<u64>,
        id: RenderPassId,
        phase: RenderPhase,
    ) -> Option<usize> {
        let graph_index = graph?;
        let slot = self.timing.as_deref_mut()?;
        let index = slot.frame.passes.len();
        if index == MAX_GPU_TIMED_PASSES {
            slot.frame.omitted = slot.frame.omitted.saturating_add(1);
            return None;
        }
        slot.frame.passes.push(Pass {
            graph_index,
            id,
            phase,
            succeeded: false,
        });
        self.encoder
            .write_timestamp(&slot.queries, 2 + index as u32 * 2);
        Some(index)
    }

    pub(crate) fn end_gpu_pass(&mut self, index: Option<usize>, succeeded: bool) {
        if let (Some(slot), Some(index)) = (&mut self.timing, index) {
            self.encoder
                .write_timestamp(&slot.queries, 3 + index as u32 * 2);
            slot.frame.passes[index].succeeded = succeeded;
        }
    }
}

pub(crate) struct Recording<'a> {
    pub(crate) slot: Option<&'a mut Slot>,
    pending: &'a mut usize,
}

impl Recording<'_> {
    pub(crate) fn submit(self, encoder: CommandEncoder, queue: &Queue) {
        if let Some(slot) = self.slot {
            slot.submit(encoder, queue);
            *self.pending += 1;
        } else {
            queue.submit([encoder.finish()]);
        }
    }
}

pub(crate) struct GpuTimer {
    slots: Vec<Slot>,
    oldest: usize,
    stats: GpuTimingStats,
}

impl GpuTimer {
    fn new(device: &Device, status: GpuTimingStatus) -> Self {
        let slots = match status {
            GpuTimingStatus::Active { mode, .. } => (0..GPU_TIMING_SLOTS)
                .map(|_| Slot::new(device, mode == GpuTimingMode::FrameAndGraph))
                .collect(),
            _ => Vec::new(),
        };
        Self {
            slots,
            oldest: 0,
            stats: GpuTimingStats {
                status,
                pending_frames: 0,
                skipped_frames: 0,
                invalid_frames: 0,
            },
        }
    }

    pub(crate) fn stats(&self) -> GpuTimingStats {
        self.stats
    }

    pub(crate) fn begin(
        &mut self,
        encoder: &mut CommandEncoder,
        serial: u64,
        size: [u32; 2],
    ) -> Recording<'_> {
        let slot = if self.slots.is_empty() {
            None
        } else if self.stats.pending_frames == self.slots.len() {
            self.stats.skipped_frames = self.stats.skipped_frames.saturating_add(1);
            None
        } else {
            let index = (self.oldest + self.stats.pending_frames) % self.slots.len();
            let slot = &mut self.slots[index];
            slot.begin(encoder, serial, size);
            Some(slot)
        };
        Recording {
            slot,
            pending: &mut self.stats.pending_frames,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.stats.skipped_frames = 0;
        self.stats.invalid_frames = 0;
        // Don't cancel or reuse a pending mapping. The old callback still owns
        // its completion flag, and the same slot must survive repeated resizes.
        for slot in &mut self.slots {
            slot.discard = true;
        }
    }

    fn fail(&mut self, error: GpuTimingError) -> GpuTimingError {
        self.stats.status = GpuTimingStatus::Failed(error);
        self.stats.pending_frames = 0;
        self.slots.clear();
        error
    }

    pub(crate) fn poll(
        &mut self,
        device: &Device,
        device_id: RenderDeviceId,
    ) -> Result<Option<GpuFrameTiming>, GpuTimingError> {
        let GpuTimingStatus::Active { period_ns, .. } = self.stats.status else {
            return Ok(None);
        };
        if self.stats.pending_frames == 0 {
            return Ok(None);
        }
        if self.slots[self.oldest].completion.load(Ordering::Acquire) == PENDING
            && device.poll(wgpu::PollType::Poll).is_err()
        {
            return Err(self.fail(GpuTimingError::DevicePoll));
        }
        while self.stats.pending_frames != 0 {
            let slot = &self.slots[self.oldest];
            match slot.completion.load(Ordering::Acquire) {
                PENDING => return Ok(None),
                READY => {}
                _ => return Err(self.fail(GpuTimingError::MapFailed(slot.frame.serial))),
            }
            let result = slot.consume(device_id, period_ns);
            self.oldest = (self.oldest + 1) % self.slots.len();
            self.stats.pending_frames -= 1;
            match result {
                Ok(None) => continue,
                Ok(sample) => return Ok(sample),
                Err(error @ GpuTimingError::InvalidTimestamps(..)) => {
                    self.stats.invalid_frames = self.stats.invalid_frames.saturating_add(1);
                    return Err(error);
                }
                Err(error) => return Err(self.fail(error)),
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
