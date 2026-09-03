//! Tokio boundary for the synchronous matching engine.

use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::{Engine, EngineError, SequencedCommand, SequencedEvent};

struct Request {
    command: SequencedCommand,
    reply: oneshot::Sender<Result<Vec<SequencedEvent>, EngineError>>,
}

/// A submission could not enter the runner queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitError {
    Backpressure,
    Closed,
}

/// Runner configuration prevented startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerConfigError {
    ZeroCapacity,
}

/// A point-in-time view of one runner's cumulative activity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunnerMetrics {
    pub submitted: u64,
    pub backpressure: u64,
    pub processed: u64,
    pub engine_errors: u64,
    pub events: u64,
}

#[derive(Default)]
struct RunnerMetricsInner {
    submitted: AtomicU64,
    backpressure: AtomicU64,
    processed: AtomicU64,
    engine_errors: AtomicU64,
    events: AtomicU64,
}

impl RunnerMetricsInner {
    fn snapshot(&self) -> RunnerMetrics {
        RunnerMetrics {
            submitted: self.submitted.load(Ordering::Relaxed),
            backpressure: self.backpressure.load(Ordering::Relaxed),
            processed: self.processed.load(Ordering::Relaxed),
            engine_errors: self.engine_errors.load(Ordering::Relaxed),
            events: self.events.load(Ordering::Relaxed),
        }
    }
}

/// Cloneable non-blocking command entrypoint for one engine worker.
#[derive(Clone)]
pub struct EngineHandle {
    sender: mpsc::Sender<Request>,
    metrics: Arc<RunnerMetricsInner>,
}

impl EngineHandle {
    /// Enqueues one command or immediately reports capacity/closure failure.
    pub fn try_submit(
        &self,
        command: SequencedCommand,
    ) -> Result<oneshot::Receiver<Result<Vec<SequencedEvent>, EngineError>>, SubmitError> {
        let (reply, receiver) = oneshot::channel();
        let request = Request { command, reply };
        match self.sender.try_send(request) {
            Ok(()) => {
                self.metrics.submitted.fetch_add(1, Ordering::Relaxed);
                Ok(receiver)
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.metrics.backpressure.fetch_add(1, Ordering::Relaxed);
                Err(SubmitError::Backpressure)
            }
            Err(mpsc::error::TrySendError::Closed(_)) => Err(SubmitError::Closed),
        }
    }

    /// Returns cumulative activity observed by this runner.
    pub fn metrics(&self) -> RunnerMetrics {
        self.metrics.snapshot()
    }
}

/// Spawns one ordered Tokio worker around a synchronous engine.
pub struct EngineRunner;

impl EngineRunner {
    pub fn spawn(
        engine: Engine,
        capacity: usize,
    ) -> Result<(EngineHandle, JoinHandle<Engine>), RunnerConfigError> {
        if capacity == 0 {
            return Err(RunnerConfigError::ZeroCapacity);
        }
        let (sender, mut receiver) = mpsc::channel(capacity);
        let metrics = Arc::new(RunnerMetricsInner::default());
        let worker_metrics = Arc::clone(&metrics);
        let worker = tokio::spawn(async move {
            let mut engine = engine;
            while let Some(Request { command, reply }) = receiver.recv().await {
                let result = engine.process(command);
                worker_metrics.processed.fetch_add(1, Ordering::Relaxed);
                match &result {
                    Ok(events) => {
                        worker_metrics
                            .events
                            .fetch_add(events.len() as u64, Ordering::Relaxed);
                    }
                    Err(_) => {
                        worker_metrics.engine_errors.fetch_add(1, Ordering::Relaxed);
                    }
                }
                let _ = reply.send(result);
            }
            engine
        });
        Ok((EngineHandle { sender, metrics }, worker))
    }
}
