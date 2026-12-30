//! One worker per open world, one pending camera position and one completed snapshot.

mod world;

use std::{
    error::Error,
    fmt,
    sync::{
        Arc, Condvar, Mutex, TryLockError,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
};

use super::{
    ExternalTilesetBytes, ImportSource, ImportedTiledMap, ImporterOutput, TiledImportError,
    TiledImportLimits, TiledMapImporter, TiledRegion,
};
use TiledImportError::Unsupported;

/// Limits for a single camera stream. The document and output have separate [TiledImportLimits].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TiledStreamConfig {
    /// Maximum retained decoded GID bytes. Zero disables caching.
    pub cache_bytes: usize,
    /// Extra tiles on each side. The padded window must fit the grid limits.
    pub margin_tiles: [u32; 2],
}

impl Default for TiledStreamConfig {
    fn default() -> Self {
        Self {
            cache_bytes: 8 * 1024 * 1024,
            margin_tiles: [2, 2],
        }
    }
}

/// Residency changes relative to the last snapshot taken by the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TiledStreamStats {
    /// Indexed tile chunks in visible layers and the collision layer.
    pub indexed_chunks: usize,
    /// Encoded payload bytes in the immutable source index.
    pub source_bytes: usize,
    /// Chunks intersecting this snapshot, including the margin.
    pub active_chunks: usize,
    /// Newly active chunks.
    pub loaded_chunks: usize,
    /// Chunks no longer part of the active window.
    pub unloaded_chunks: usize,
    /// Decoded chunks reused for this snapshot.
    pub cache_hits: usize,
    /// Chunks decoded for this snapshot, including cache bypasses.
    pub decoded_chunks: usize,
    /// Chunks discarded by the LRU during this request.
    pub evictions: usize,
    /// Retained GID arrays, including recently inactive chunks.
    pub cached_chunks: usize,
    /// Total payload bytes of retained GID arrays.
    pub cache_bytes: usize,
}

/// Complete CPU snapshot. Swap it in as a unit so objects and collision follow the same window.
#[derive(Debug)]
pub struct TiledStreamFrame {
    /// Imported window and host-resolved dependency list.
    pub output: ImporterOutput<ImportedTiledMap>,
    /// Worker counters for this snapshot.
    pub stats: TiledStreamStats,
}

/// Failure to start, index or update an infinite map stream.
#[derive(Debug)]
pub enum TiledStreamError {
    /// Invalid source or camera window.
    Import(TiledImportError),
    /// A chunk in the requested window could not be decoded.
    Chunk {
        /// Tiled layer name.
        layer: String,
        /// Chunk origin in map tiles after applying inherited offsets.
        origin: [i32; 2],
        /// Invalid payload or GID.
        source: TiledImportError,
    },
    /// The OS could not start the worker.
    Spawn(std::io::Error),
    /// The worker stopped unexpectedly or after an indexing error.
    Stopped,
}

impl From<TiledImportError> for TiledStreamError {
    fn from(error: TiledImportError) -> Self {
        Self::Import(error)
    }
}
impl fmt::Display for TiledStreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Import(error) => error.fmt(f),
            Self::Chunk {
                layer,
                origin,
                source,
            } => {
                write!(f, "Tiled layer {layer:?}, chunk at {origin:?}: {source}")
            }
            Self::Spawn(error) => write!(f, "failed to start Tiled worker: {error}"),
            Self::Stopped => f.write_str("Tiled worker stopped"),
        }
    }
}
impl Error for TiledStreamError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Import(error) | Self::Chunk { source: error, .. } => Some(error),
            Self::Spawn(error) => Some(error),
            Self::Stopped => None,
        }
    }
}

impl TiledMapImporter {
    /// Copies bounded source bytes and starts indexing one infinite map in the background.
    /// The caller can release its source buffers on return.
    ///
    /// # Errors
    ///
    /// Oversized inputs and thread startup failures are immediate. [TiledMapStream::try_next]
    /// reports indexing errors and malformed payloads when their chunks are first requested.
    pub fn stream(
        &self,
        source: ImportSource<'_>,
        config: TiledStreamConfig,
    ) -> Result<TiledMapStream, TiledStreamError> {
        self.stream_with_external_tilesets(source, config, &[])
    }

    /// Starts a stream using host-provided TSJ or TSX documents.
    ///
    /// # Errors
    ///
    /// As for [Self::stream]. The number and size of external documents are also bounded.
    pub fn stream_with_external_tilesets(
        &self,
        source: ImportSource<'_>,
        config: TiledStreamConfig,
        external: &[ExternalTilesetBytes<'_>],
    ) -> Result<TiledMapStream, TiledStreamError> {
        let limits = self.limits;
        let check_size = |bytes: usize| {
            if bytes > limits.max_manifest_bytes {
                Err(TiledImportError::ManifestTooLarge {
                    bytes,
                    limit: limits.max_manifest_bytes,
                })
            } else {
                Ok(())
            }
        };
        check_size(source.bytes().len())?;
        if external.len() > limits.max_tilesets {
            return Err(TiledImportError::TilesetLimit {
                limit: limits.max_tilesets,
                actual: external.len(),
            }
            .into());
        }
        for (index, doc) in external.iter().enumerate() {
            check_size(doc.bytes.len())?;
            if doc.uri.is_empty()
                || doc.uri.len() > limits.max_image_uri_bytes
                || external[..index].iter().any(|d| d.uri == doc.uri)
            {
                return Err(TiledImportError::ExternalTilesetUri.into());
            }
        }
        let bytes = source.bytes().to_vec();
        let docs: Vec<_> = external
            .iter()
            .map(|d| (d.uri.to_owned(), d.bytes.to_vec()))
            .collect();
        let shared = Arc::new(Shared::default());
        let background = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("tiled-stream".into())
            .spawn(move || {
                let world =
                    world::World::open(bytes, docs, limits, config.cache_bytes, &background);
                match world {
                    Ok(world) => background.run(world),
                    Err(error) => background.lock().fatal = Some(error),
                }
            })
            .map_err(TiledStreamError::Spawn)?;
        Ok(TiledMapStream {
            config,
            limits,
            shared,
            worker: Some(worker),
            coverage: None,
            active: Arc::from([]),
        })
    }
}

/// Camera-driven background loader. Dropping signals cancellation without joining on the render thread.
pub struct TiledMapStream {
    config: TiledStreamConfig,
    limits: TiledImportLimits,
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
    coverage: Option<TiledRegion>,
    active: Arc<[usize]>,
}

impl TiledMapStream {
    /// Requests the visible rectangle in world units, with Y increasing downwards.
    /// The center, viewport dimensions and tile dimensions use the same units.
    /// Returns false while the current or pending window still covers the camera.
    ///
    /// # Errors
    ///
    /// Rejects invalid camera geometry, coordinate overflow and oversized windows.
    pub fn update_camera(
        &mut self,
        center: [f64; 2],
        viewport: [f64; 2],
        tile_size: [f64; 2],
    ) -> Result<bool, TiledStreamError> {
        let mut view = TiledRegion::new([0; 2], [0; 2]);
        for axis in 0..2 {
            let (c, v, t) = (center[axis], viewport[axis], tile_size[axis]);
            if !c.is_finite() || !v.is_finite() || !t.is_finite() || v <= 0.0 || t <= 0.0 {
                return Err(Unsupported("invalid Tiled camera geometry").into());
            }
            let start = ((c - v * 0.5) / t).floor();
            let end = ((c + v * 0.5) / t).ceil();
            if start < f64::from(i32::MIN)
                || end > f64::from(i32::MAX) + 1.0
                || end <= start
                || end - start > f64::from(u32::MAX)
            {
                return Err(Unsupported("Tiled camera exceeds tile coordinates").into());
            }
            view.origin[axis] = start as i32;
            view.size[axis] = (end - start) as u32;
        }
        self.request(view)
    }

    /// Requests a viewport in tiles without waiting for decoding. A newer viewport
    /// supersedes pending work. A covered viewport can reuse the previous snapshot.
    ///
    /// # Errors
    ///
    /// Rejects an invalid or oversized window, including its configured margin.
    pub fn request(&mut self, view: TiledRegion) -> Result<bool, TiledStreamError> {
        view.validate(&self.limits)?;
        let mut state = self.shared.lock();
        if let Some(error) = state.fatal.take() {
            state.stopped = true;
            return Err(error.into());
        }
        if state.stopped || self.worker.as_ref().is_none_or(JoinHandle::is_finished) {
            return Err(TiledStreamError::Stopped);
        }
        if let Some(window) = self.coverage
            && (window == view || (self.config.margin_tiles != [0; 2] && contains(window, view)))
        {
            return Ok(false);
        }
        let mut window = view;
        for axis in 0..2 {
            let pad = i64::from(self.config.margin_tiles[axis]);
            let left = i64::from(view.origin[axis]);
            let start = (left - pad).max(i64::from(i32::MIN));
            let end = (left + i64::from(view.size[axis]) + pad).min(i64::from(i32::MAX) + 1);
            window.origin[axis] = start as i32;
            window.size[axis] =
                u32::try_from(end - start).map_err(|_| Unsupported("Tiled margin overflow"))?;
        }
        window.validate(&self.limits)?;
        let id = self
            .shared
            .epoch
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        state.pending = Some(Request {
            id,
            window,
            previous: Arc::clone(&self.active),
        });
        self.coverage = Some(window);
        self.shared.wake.notify_one();
        Ok(true)
    }

    /// Takes the latest complete snapshot without waiting. Keep displaying the last
    /// successful frame while this returns None. Obsolete results are never delivered.
    ///
    /// # Errors
    ///
    /// A malformed chunk fails only its window. A source indexing failure ends the stream.
    pub fn try_next(&mut self) -> Result<Option<TiledStreamFrame>, TiledStreamError> {
        let mut state = match self.shared.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(_)) => return Err(TiledStreamError::Stopped),
        };
        if let Some(error) = state.fatal.take() {
            state.stopped = true;
            return Err(error.into());
        }
        if let Some((id, _)) = &state.ready
            && *id == self.shared.epoch.load(Ordering::Acquire)
        {
            let (_, result) = state.ready.take().expect("ready slot is locked");
            drop(state);
            match result {
                Ok((frame, active)) => {
                    self.active = active;
                    return Ok(Some(frame));
                }
                Err(error) => {
                    self.coverage = None;
                    return Err(error);
                }
            }
        }
        if state.stopped || self.worker.as_ref().is_none_or(JoinHandle::is_finished) {
            return Err(TiledStreamError::Stopped);
        }
        Ok(None)
    }

    /// Cancels pending work and joins the worker at a host-controlled shutdown point.
    ///
    /// # Errors
    ///
    /// Returns [TiledStreamError::Stopped] if the worker panicked.
    pub fn shutdown(mut self) -> Result<(), TiledStreamError> {
        self.shared.stop();
        if let Some(worker) = self.worker.take() {
            worker.join().map_err(|_| TiledStreamError::Stopped)?;
        }
        Ok(())
    }
}

impl Drop for TiledMapStream {
    fn drop(&mut self) {
        self.shared.stop();
    }
}

fn contains(outer: TiledRegion, inner: TiledRegion) -> bool {
    (0..2).all(|axis| {
        let offset = i64::from(inner.origin[axis]) - i64::from(outer.origin[axis]);
        offset >= 0 && offset + i64::from(inner.size[axis]) <= i64::from(outer.size[axis])
    })
}

struct Request {
    id: u64,
    window: TiledRegion,
    previous: Arc<[usize]>,
}
type Completion = Result<(TiledStreamFrame, Arc<[usize]>), TiledStreamError>;

#[derive(Default)]
struct Mailbox {
    pending: Option<Request>,
    ready: Option<(u64, Completion)>,
    fatal: Option<TiledImportError>,
    stopped: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<Mailbox>,
    wake: Condvar,
    epoch: AtomicU64,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Mailbox> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn stop(&self) {
        let mut state = self.lock();
        state.stopped = true;
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.wake.notify_one();
    }
    fn run(&self, mut world: world::World) {
        loop {
            let (request, obsolete) = {
                let mut state = self
                    .wake
                    .wait_while(self.lock(), |state| {
                        state.pending.is_none() && !state.stopped
                    })
                    .unwrap_or_else(|e| e.into_inner());
                if state.stopped {
                    return;
                }
                let request = state
                    .pending
                    .take()
                    .expect("worker woke for pending request");
                (request, state.ready.take())
            };
            // Release a superseded grid on the worker before allocating the next window.
            drop(obsolete);
            let current = || self.epoch.load(Ordering::Acquire) == request.id;
            let result = world.load(&request, current);
            let mut state = self.lock();
            if state.stopped {
                return;
            }
            if current() {
                state.ready = Some((request.id, result));
            }
        }
    }
}

#[cfg(test)]
mod tests;
