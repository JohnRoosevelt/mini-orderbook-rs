use std::{
    error::Error,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::{CommandEnvelope, RiskDecision, RiskEngine, SequencedCommand};

/// NATS subject names for one instrument's pre-trade risk flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskSubjects {
    pub quotes: String,
    pub orders: String,
    pub commands: String,
    pub events: String,
}

impl RiskSubjects {
    pub fn for_instrument(instrument: &str) -> Self {
        Self {
            quotes: format!("market.quotes.{instrument}"),
            orders: format!("risk.orders.{instrument}"),
            commands: format!("exec.commands.{instrument}"),
            events: format!("risk.events.{instrument}"),
        }
    }
}

/// Wire representation of one risk decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiskEvent {
    pub sequence: u64,
    pub accepted: bool,
    pub reason: Option<String>,
}

/// Cumulative activity observed by one pre-trade risk adapter task.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RiskAdapterMetricsSnapshot {
    pub quotes_received: u64,
    pub orders_received: u64,
    pub accepted: u64,
    pub rejected: u64,
    pub invalid_messages: u64,
}

#[derive(Clone, Default)]
pub struct RiskAdapterMetrics {
    inner: Arc<RiskAdapterMetricsInner>,
}

/// Allocates the contiguous sequence consumed by the matching engine.
#[derive(Clone, Default)]
pub struct RiskExecutionSequence {
    next: Arc<AtomicU64>,
}

impl RiskExecutionSequence {
    pub fn next(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }
}

#[derive(Default)]
struct RiskAdapterMetricsInner {
    quotes_received: AtomicU64,
    orders_received: AtomicU64,
    accepted: AtomicU64,
    rejected: AtomicU64,
    invalid_messages: AtomicU64,
}

impl RiskAdapterMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> RiskAdapterMetricsSnapshot {
        let inner = &self.inner;
        RiskAdapterMetricsSnapshot {
            quotes_received: inner.quotes_received.load(Ordering::Relaxed),
            orders_received: inner.orders_received.load(Ordering::Relaxed),
            accepted: inner.accepted.load(Ordering::Relaxed),
            rejected: inner.rejected.load(Ordering::Relaxed),
            invalid_messages: inner.invalid_messages.load(Ordering::Relaxed),
        }
    }
}

/// Core-NATS boundary around a single-instrument risk engine.
pub struct RiskAdapter;

impl RiskAdapter {
    pub async fn run(
        client: async_nats::Client,
        engine: RiskEngine,
        subjects: RiskSubjects,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        Self::run_with_metrics(client, engine, subjects, RiskAdapterMetrics::default()).await
    }

    pub async fn run_with_metrics(
        client: async_nats::Client,
        engine: RiskEngine,
        subjects: RiskSubjects,
        metrics: RiskAdapterMetrics,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        Self::run_with_metrics_and_sequence(
            client,
            engine,
            subjects,
            metrics,
            RiskExecutionSequence::default(),
        )
        .await
    }

    pub async fn run_with_metrics_and_sequence(
        client: async_nats::Client,
        mut engine: RiskEngine,
        subjects: RiskSubjects,
        metrics: RiskAdapterMetrics,
        execution_sequence: RiskExecutionSequence,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        let mut quotes = client.subscribe(subjects.quotes.clone()).await?;
        let mut orders = client.subscribe(subjects.orders.clone()).await?;
        loop {
            tokio::select! {
                message = quotes.next() => match message {
                    Some(message) => {
                        metrics.inner.quotes_received.fetch_add(1, Ordering::Relaxed);
                        match serde_json::from_slice(&message.payload) {
                            Ok(quote) => engine.on_quote(quote),
                            Err(_) => {
                                metrics.inner.invalid_messages.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                    None => return Ok(()),
                },
                message = orders.next() => match message {
                    Some(message) => {
                        metrics.inner.orders_received.fetch_add(1, Ordering::Relaxed);
                        let envelope = serde_json::from_slice::<CommandEnvelope>(&message.payload);
                        match envelope.and_then(|envelope| {
                            let command = SequencedCommand::try_from(envelope.clone())
                                .map_err(|_| serde_json::Error::io(std::io::Error::other("invalid command")))?;
                            Ok((envelope, command))
                        }) {
                            Ok((envelope, command)) => {
                                let decision = engine.evaluate(command, now_ns());
                                let event = match &decision {
                                    RiskDecision::Accepted(command) => RiskEvent {
                                        sequence: command.sequence,
                                        accepted: true,
                                        reason: None,
                                    },
                                    RiskDecision::Rejected { sequence, reason } => RiskEvent {
                                        sequence: *sequence,
                                        accepted: false,
                                        reason: Some(format!("{reason:?}")),
                                    },
                                };
                                if event.accepted {
                                    metrics.inner.accepted.fetch_add(1, Ordering::Relaxed);
                                } else {
                                    metrics.inner.rejected.fetch_add(1, Ordering::Relaxed);
                                }
                                publish(&client, &subjects.events, &event).await?;
                                if matches!(decision, RiskDecision::Accepted(_)) {
                                    let mut execution_envelope = envelope;
                                    execution_envelope.sequence = execution_sequence.next();
                                    publish(&client, &subjects.commands, &execution_envelope).await?;
                                }
                            }
                            Err(_) => {
                                metrics.inner.invalid_messages.fetch_add(1, Ordering::Relaxed);
                                publish(&client, &subjects.events, &RiskEvent {
                                    sequence: 0,
                                    accepted: false,
                                    reason: Some("InvalidCommand".to_owned()),
                                }).await?;
                            }
                        }
                    }
                    None => return Ok(()),
                },
            }
        }
    }
}

async fn publish<T: Serialize>(
    client: &async_nats::Client,
    subject: &str,
    value: &T,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    client
        .publish(subject.to_owned(), serde_json::to_vec(value)?.into())
        .await?;
    Ok(())
}

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .try_into()
        .unwrap_or(u64::MAX)
}
