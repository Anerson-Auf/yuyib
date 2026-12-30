use std::{
    io::{Read, Seek},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    task::Poll,
};

use super::{ChunkError, ChunkFrame, ChunkJob, ChunkMap, ChunkRequest, ChunkStreamError, Window};

type Outcome = Result<Option<ChunkFrame>, ChunkError>;

pub(super) struct Flight {
    pub request: ChunkRequest,
    result: Receiver<Outcome>,
    cancelled: Arc<AtomicBool>,
}

impl Flight {
    pub fn poll<R>(
        &self,
        worker: &Mutex<Worker<R>>,
    ) -> Poll<Result<Option<ChunkFrame>, ChunkStreamError>> {
        let request = self.request;
        Poll::Ready(match self.result.try_recv() {
            Err(TryRecvError::Empty) => return Poll::Pending,
            Err(TryRecvError::Disconnected) if worker.is_poisoned() => {
                Err(ChunkStreamError::WorkerPanicked {
                    generation: request.generation,
                })
            }
            Err(TryRecvError::Disconnected) => Err(ChunkStreamError::TaskDropped(request)),
            Ok(outcome) => outcome.map_err(|source| ChunkStreamError::Read { request, source }),
        })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        // The pool owns the job. Dropping its receiver never joins the worker.
        self.cancel();
    }
}

pub(super) struct Worker<R> {
    generation: u64,
    reader: ChunkMap<R>,
    partial: Option<(ChunkRequest, Window)>,
}

impl<R: Read + Seek + Send + 'static> Worker<R> {
    pub fn shared(reader: ChunkMap<R>, generation: u64) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            generation,
            reader,
            partial: None,
        }))
    }

    pub fn job(
        shared: &Arc<Mutex<Self>>,
        request: ChunkRequest,
        budget: usize,
    ) -> (Flight, ChunkJob) {
        let worker = Arc::clone(shared);
        let (sender, result) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let flight = Flight {
            request,
            result,
            cancelled: Arc::clone(&cancelled),
        };
        let job = Box::new(move || {
            // Only a pool job locks the reader. Release it before waking the
            // caller so a continuation can never queue behind this lock.
            let Ok(mut state) = worker.lock() else {
                return;
            };
            let outcome = state.step(request, budget, &cancelled);
            drop(state);
            let _ = sender.try_send(outcome);
        });
        (flight, job)
    }

    fn step(&mut self, request: ChunkRequest, budget: usize, cancelled: &AtomicBool) -> Outcome {
        let stopped = || cancelled.load(Ordering::Acquire);
        let partial = self.partial.take();
        if self.generation != request.generation {
            return Err(ChunkError::Invalid("chunk stream generation mismatch"));
        }
        if stopped() {
            return Ok(None);
        }
        let mut window = match partial {
            Some((ticket, window)) if ticket == request => window,
            other => {
                drop(other);
                Window::prepare(&self.reader, request.region)?
            }
        };
        let complete = window.advance(&mut self.reader, budget, stopped)?;
        if stopped() {
            return Ok(None);
        }
        if complete {
            Ok(Some(window.finish(&self.reader)))
        } else {
            self.partial = Some((request, window));
            Ok(None)
        }
    }
}
