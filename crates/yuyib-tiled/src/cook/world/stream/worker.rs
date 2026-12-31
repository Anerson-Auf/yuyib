use std::{
    collections::VecDeque,
    io::{Read, Seek},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
};

use yuyib_2d::TextureHandle;

use super::{
    Catalog, Floor, ResidentAtlas, Result, Selection, Snapshot, WorldError, WorldJob, WorldRequest,
    WorldStreamLimits, WorldStreamStats, catalog::read_record, floor::Binding, limit,
};
use crate::cook::{MapCookError, atlas, chunks::embedded};

pub(super) struct Report {
    pub result: Result<Snapshot>,
    pub stats: WorldStreamStats,
}

pub(super) struct Flight {
    pub ticket: Option<WorldRequest>,
    pub receiver: Receiver<Report>,
    cancelled: Arc<AtomicBool>,
}

impl Flight {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(super) struct Worker<R> {
    reader: R,
    catalog: Arc<Catalog>,
    handles: Vec<TextureHandle>,
    units: [f32; 2],
    limits: WorldStreamLimits,
    stats: WorldStreamStats,
    floors: Vec<Arc<Floor>>,
    images: VecDeque<Arc<ResidentAtlas>>,
}

impl<R: Read + Seek + Send + 'static> Worker<R> {
    pub fn new(
        reader: R,
        catalog: Arc<Catalog>,
        handles: &[TextureHandle],
        units: [f32; 2],
        limits: WorldStreamLimits,
        stats: WorldStreamStats,
    ) -> Self {
        Self {
            reader,
            catalog,
            handles: handles.to_vec(),
            units,
            limits,
            stats,
            floors: Vec::new(),
            images: VecDeque::new(),
        }
    }

    pub fn job(
        shared: &Arc<Mutex<Self>>,
        selection: Option<Selection>,
        empty_front: bool,
    ) -> (Flight, WorldJob) {
        let worker = Arc::clone(shared);
        let (sender, receiver) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let flight = Flight {
            ticket: selection.as_ref().map(|request| request.ticket),
            receiver,
            cancelled: Arc::clone(&cancelled),
        };
        let job = Box::new(move || {
            // Only a pool job locks the reader. A reader panic poisons the lock
            // and closes this private channel without publishing a partial set.
            let Ok(mut reader) = worker.lock() else {
                return;
            };
            let result = reader.step(selection, empty_front, &cancelled);
            let stats = reader.stats;
            drop(reader);
            let _ = sender.try_send(Report { result, stats });
        });
        (flight, job)
    }

    fn step(
        &mut self,
        selection: Option<Selection>,
        empty_front: bool,
        cancelled: &AtomicBool,
    ) -> Result<Snapshot> {
        let stopped = || cancelled.load(Ordering::Acquire);
        let Some(request) = selection else {
            self.collect(&[], empty_front);
            return Ok(Snapshot::default());
        };
        self.collect(&request.slots, false);
        let mut partial = request.partial;
        let mut read = false;
        for (i, &index) in request.levels.iter().enumerate().skip(partial.floors.len()) {
            let edits = request.edits[i].as_ref();
            if stopped() {
                return Ok(partial);
            }
            if let Some(floor) = self.floors.iter().find(|f| f.matches(index, edits)) {
                self.stats.level_hits = self.stats.level_hits.saturating_add(1);
                partial.floors.push(Arc::clone(floor));
            } else {
                if read {
                    return Ok(partial);
                }
                let floor = self.load_floor(i, &request.levels, &request.edits, &request.slots)?;
                partial.floors.push(floor);
                read = true;
            }
        }
        for &slot in &request.slots[partial.images.len()..] {
            if stopped() {
                return Ok(partial);
            }
            if let Some(at) = self.images.iter().position(|image| image.slot == slot) {
                let image = self.images.remove(at).expect("position in atlas cache");
                self.stats.atlas_hits = self.stats.atlas_hits.saturating_add(1);
                self.images.push_back(Arc::clone(&image));
                partial.images.push(image);
            } else {
                if read {
                    return Ok(partial);
                }
                partial.images.push(self.load_image(slot, &request.slots)?);
                read = true;
            }
        }
        Ok(partial)
    }

    // Only the current frame and an unfinished request can hold another Arc.
    // The last reference to a retired floor is always released in a pool job.
    fn collect(&mut self, protected: &[usize], purge: bool) {
        let stats = &mut self.stats;
        self.floors.retain(|floor| {
            if Arc::strong_count(floor) > 1 {
                return true;
            }
            stats.resident_bytes -= floor.bytes;
            stats.level_unloads = stats.level_unloads.saturating_add(1);
            false
        });
        stats.resident_levels = self.floors.len();
        let quota = if purge {
            0
        } else {
            self.limits.max_idle_atlas_bytes
        };
        let mut idle = self
            .images
            .iter()
            .filter(|image| Self::idle(image, protected))
            .map(|image| self.catalog.images[image.slot].bytes())
            .sum::<usize>();
        while idle > quota {
            let Some(released) = self.evict(protected) else {
                break;
            };
            idle -= released;
        }
    }

    fn idle(image: &Arc<ResidentAtlas>, protected: &[usize]) -> bool {
        Arc::strong_count(image) == 1 && !protected.contains(&image.slot)
    }

    fn evict(&mut self, protected: &[usize]) -> Option<usize> {
        let at = self
            .images
            .iter()
            .position(|image| Self::idle(image, protected))?;
        let image = self.images.remove(at)?;
        let bytes = self.catalog.images[image.slot].bytes();
        self.stats.cached &= !(1_u64 << image.slot);
        self.stats.resident_bytes -= bytes;
        self.stats.atlas_evictions = self.stats.atlas_evictions.saturating_add(1);
        Some(bytes)
    }

    fn available(&self) -> usize {
        self.limits.max_bytes - self.stats.resident_bytes
    }

    fn reserve(&mut self, bytes: usize, protected: &[usize]) -> Result<()> {
        while bytes > self.available() && self.evict(protected).is_some() {}
        let total = self.stats.resident_bytes + bytes;
        limit("world stream bytes", total, self.limits.max_bytes)?;
        self.stats.peak_bytes = self.stats.peak_bytes.max(total);
        Ok(())
    }

    fn load_image(&mut self, slot: usize, protected: &[usize]) -> Result<Arc<ResidentAtlas>> {
        let charge = self.catalog.images[slot].bytes();
        self.reserve(charge, protected)?;
        let info = &self.catalog.images[slot];
        let png = read_record(&mut self.reader, &info.span, || {
            WorldError::Texture(info.image_uri.clone(), "world PNG checksum mismatch")
        })?;
        self.stats.read_bytes = self.stats.read_bytes.saturating_add(png.len() as u64);
        self.stats.atlas_reads = self.stats.atlas_reads.saturating_add(1);
        embedded::check_png(info.image_pixel_size, &png).map_err(atlas::atlas_error)?;
        let image = Arc::new(ResidentAtlas {
            slot,
            handle: self.handles[slot],
            png,
        });
        self.images.push_back(Arc::clone(&image));
        self.stats.resident_bytes += charge;
        self.stats.cached |= 1_u64 << slot;
        Ok(image)
    }

    fn load_floor(
        &mut self,
        position: usize,
        selected: &[usize],
        edits: &[Option<Arc<super::ChunkEdits>>],
        protected: &[usize],
    ) -> Result<Arc<Floor>> {
        let index = selected[position];
        self.reserve(self.catalog.levels[index].span.len, protected)?;
        let bytes = read_record(&mut self.reader, &self.catalog.levels[index].span, || {
            WorldError::Level(
                self.catalog.directory.layout.levels[index].iid.clone(),
                MapCookError::Checksum,
            )
        })?;
        self.stats.read_bytes = self.stats.read_bytes.saturating_add(bytes.len() as u64);
        self.stats.level_reads = self.stats.level_reads.saturating_add(1);
        let prior = self.floors.iter().filter(|floor| {
            selected
                .iter()
                .zip(edits)
                .any(|(&i, rows)| floor.matches(i, rows.as_ref()))
        });
        let selected_cells = prior.clone().map(|floor| floor.loaded.visual_cells()).sum();
        let selected_items = prior.map(|floor| floor.binding_items).sum();
        let decode = |worker: &Self| {
            Binding {
                catalog: &worker.catalog,
                handles: &worker.handles,
                units: worker.units,
                selected_cells,
                selected_items,
            }
            .load(index, &bytes, worker.available(), edits[position].as_ref())
        };
        let floor = match decode(self) {
            // Sparse YMAP does not carry the expanded byte count. Retry at
            // most once, without another read, after freeing idle PNGs.
            Err(WorldError::Level(
                _,
                MapCookError::Limit {
                    field: "decoded level bytes" | "bound level bytes",
                    ..
                },
            )) if self.evict(protected).is_some() => {
                while self.evict(protected).is_some() {}
                decode(self)?
            }
            result => result?,
        };
        let floor = Arc::new(floor);
        self.stats.resident_bytes += floor.bytes;
        self.stats.peak_bytes = self.stats.peak_bytes.max(self.stats.resident_bytes);
        self.floors.push(Arc::clone(&floor));
        self.stats.resident_levels = self.floors.len();
        Ok(floor)
    }
}
