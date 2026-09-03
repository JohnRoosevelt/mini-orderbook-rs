//! Repeatable in-memory load execution for the Tokio runner.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use mini_orderbook::{Order, OrderType, Price, Quantity, Side, TimeInForce, TimestampNs};

use crate::{
    Engine, EngineError, EngineRunner, RunnerConfigError, RunnerMetrics, SequencedEvent,
    SubmitError,
};

type PendingReply = (
    Instant,
    tokio::sync::oneshot::Receiver<Result<Vec<SequencedEvent>, EngineError>>,
);

/// Input parameters for one in-memory runner load run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadConfig {
    pub command_count: u64,
    pub capacity: usize,
}

/// Measurements collected after every configured command has completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadResult {
    pub elapsed: Duration,
    pub received: u64,
    pub metrics: RunnerMetrics,
    pub latency: LatencyMetrics,
}

/// Distribution of completed command latencies from one load run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LatencyMetrics {
    pub sample_count: u64,
    pub p50: Duration,
    pub p99: Duration,
    pub max: Duration,
}

impl LoadResult {
    /// Completed commands per second, or zero when elapsed time is zero.
    pub fn commands_per_second(&self) -> f64 {
        if self.elapsed.is_zero() {
            0.0
        } else {
            self.received as f64 / self.elapsed.as_secs_f64()
        }
    }
}

/// A load run could not start or complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    RunnerConfig(RunnerConfigError),
    Engine(EngineError),
    WorkerStopped,
}

/// Runs a deterministic, in-memory command stream through one runner.
pub async fn run_load(config: LoadConfig) -> Result<LoadResult, LoadError> {
    let (handle, worker) = EngineRunner::spawn(Engine::new("LOADTEST"), config.capacity)
        .map_err(LoadError::RunnerConfig)?;
    let started = Instant::now();
    let mut replies: VecDeque<PendingReply> =
        VecDeque::with_capacity(config.command_count as usize);
    let mut samples = Vec::with_capacity(config.command_count as usize);
    let mut received = 0;

    for sequence in 1..=config.command_count {
        let command = crate::SequencedCommand::submit(sequence, limit_buy(sequence));
        let submitted_at = Instant::now();
        let reply = loop {
            match handle.try_submit(command.clone()) {
                Ok(reply) => break reply,
                Err(SubmitError::Backpressure) => {
                    if let Some((submitted_at, reply)) = replies.pop_front() {
                        let result = reply.await;
                        result
                            .map_err(|_| LoadError::WorkerStopped)?
                            .map_err(LoadError::Engine)?;
                        samples.push(submitted_at.elapsed());
                        received += 1;
                    } else {
                        tokio::task::yield_now().await;
                    }
                }
                Err(SubmitError::Closed) => return Err(LoadError::WorkerStopped),
            }
        };
        replies.push_back((submitted_at, reply));
    }

    for (submitted_at, reply) in replies {
        let result = reply.await;
        result
            .map_err(|_| LoadError::WorkerStopped)?
            .map_err(LoadError::Engine)?;
        samples.push(submitted_at.elapsed());
        received += 1;
    }
    let metrics = handle.metrics();
    drop(handle);
    worker.await.map_err(|_| LoadError::WorkerStopped)?;

    Ok(LoadResult {
        elapsed: started.elapsed(),
        received,
        metrics,
        latency: LatencyMetrics::from_samples(samples),
    })
}

impl LatencyMetrics {
    fn from_samples(mut samples: Vec<Duration>) -> Self {
        samples.sort_unstable();
        let count = samples.len();
        if count == 0 {
            return Self::default();
        }
        let p50 = samples[(count - 1) / 2];
        let p99_index = ((count * 99).div_ceil(100)).saturating_sub(1);
        Self {
            sample_count: count as u64,
            p50,
            p99: samples[p99_index],
            max: samples[count - 1],
        }
    }
}

fn limit_buy(id: u64) -> Order {
    Order {
        client_order_id: id,
        side: Side::Buy,
        order_type: OrderType::Limit,
        price: Some(Price::new(100)),
        qty: Quantity::new(1),
        tif: TimeInForce::Gtc,
        post_only: false,
        ts: TimestampNs::new(id),
    }
}
