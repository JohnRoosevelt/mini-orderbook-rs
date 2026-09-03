use std::{
    error::Error,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

use futures_util::StreamExt;
use mini_orderbook::{Fill, Order, OrderType, Price, Quantity, Side, TimeInForce, TimestampNs};
use serde::{Deserialize, Serialize};

use crate::{
    Command, CommandJournal, EngineHandle, Event, SequencedCommand, SequencedEvent, SubmitError,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NatsSubjects {
    pub commands: String,
    pub events: String,
}
impl NatsSubjects {
    pub fn for_instrument(instrument: &str) -> Self {
        Self {
            commands: format!("exec.commands.{instrument}"),
            events: format!("exec.events.{instrument}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandEnvelope {
    pub sequence: u64,
    pub command: WireCommand,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WireCommand {
    Submit { order: WireOrder },
    Cancel { client_order_id: u64 },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireOrder {
    pub client_order_id: u64,
    pub side: WireSide,
    pub order_type: WireOrderType,
    pub price: Option<u64>,
    pub qty: u64,
    pub tif: WireTif,
    pub post_only: bool,
    pub ts: u64,
}
impl WireOrder {
    pub fn limit_buy(id: u64, price: u64, qty: u64) -> Self {
        Self {
            client_order_id: id,
            side: WireSide::Buy,
            order_type: WireOrderType::Limit,
            price: Some(price),
            qty,
            tif: WireTif::Gtc,
            post_only: false,
            ts: 0,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireSide {
    Buy,
    Sell,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireOrderType {
    Market,
    Limit,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireTif {
    Gtc,
    Ioc,
    Fok,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub sequence: u64,
    pub event: WireEvent,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WireEvent {
    Accepted {
        order_id: u64,
    },
    Rejected {
        order_id: u64,
        reason: String,
    },
    Trade {
        aggressor_id: u64,
        resting_id: u64,
        price: u64,
        qty: u64,
    },
    Canceled {
        order_id: u64,
    },
    CancelRejected {
        order_id: u64,
    },
    AdapterError {
        reason: String,
    },
}
impl EventEnvelope {
    pub fn trade(sequence: u64, aggressor_id: u64, resting_id: u64, price: u64, qty: u64) -> Self {
        Self {
            sequence,
            event: WireEvent::Trade {
                aggressor_id,
                resting_id,
                price,
                qty,
            },
        }
    }
    pub fn adapter_error(reason: impl Into<String>) -> Self {
        Self {
            sequence: 0,
            event: WireEvent::AdapterError {
                reason: reason.into(),
            },
        }
    }
}

impl TryFrom<CommandEnvelope> for SequencedCommand {
    type Error = String;
    fn try_from(value: CommandEnvelope) -> Result<Self, Self::Error> {
        let command = match value.command {
            WireCommand::Cancel { client_order_id } => Command::Cancel { client_order_id },
            WireCommand::Submit { order } => Command::Submit(Order {
                client_order_id: order.client_order_id,
                side: match order.side {
                    WireSide::Buy => Side::Buy,
                    WireSide::Sell => Side::Sell,
                },
                order_type: match order.order_type {
                    WireOrderType::Market => OrderType::Market,
                    WireOrderType::Limit => OrderType::Limit,
                },
                price: order.price.map(Price::new),
                qty: Quantity::new(order.qty),
                tif: match order.tif {
                    WireTif::Gtc => TimeInForce::Gtc,
                    WireTif::Ioc => TimeInForce::Ioc,
                    WireTif::Fok => TimeInForce::Fok,
                },
                post_only: order.post_only,
                ts: TimestampNs::new(order.ts),
            }),
        };
        Ok(Self {
            sequence: value.sequence,
            command,
        })
    }
}
impl From<SequencedEvent> for EventEnvelope {
    fn from(value: SequencedEvent) -> Self {
        let event = match value.event {
            Event::Accepted { order_id } => WireEvent::Accepted { order_id },
            Event::Rejected { order_id, reason } => WireEvent::Rejected { order_id, reason },
            Event::Trade(Fill {
                aggressor_id,
                resting_id,
                price,
                qty,
            }) => WireEvent::Trade {
                aggressor_id,
                resting_id,
                price: price.get(),
                qty: qty.get(),
            },
            Event::Canceled { order_id } => WireEvent::Canceled { order_id },
            Event::CancelRejected { order_id } => WireEvent::CancelRejected { order_id },
        };
        Self {
            sequence: value.sequence,
            event,
        }
    }
}

pub struct NatsAdapter;

/// Cumulative activity observed by one NATS adapter task.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NatsAdapterMetricsSnapshot {
    pub received: u64,
    pub decode_errors: u64,
    pub runner_backpressure: u64,
    pub runner_closed: u64,
    pub engine_errors: u64,
    pub reply_dropped: u64,
    pub events_published: u64,
}

#[derive(Clone, Default)]
pub struct NatsAdapterMetrics {
    inner: Arc<NatsAdapterMetricsInner>,
}

#[derive(Default)]
struct NatsAdapterMetricsInner {
    received: AtomicU64,
    decode_errors: AtomicU64,
    runner_backpressure: AtomicU64,
    runner_closed: AtomicU64,
    engine_errors: AtomicU64,
    reply_dropped: AtomicU64,
    events_published: AtomicU64,
}

impl NatsAdapterMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> NatsAdapterMetricsSnapshot {
        let inner = &self.inner;
        NatsAdapterMetricsSnapshot {
            received: inner.received.load(Ordering::Relaxed),
            decode_errors: inner.decode_errors.load(Ordering::Relaxed),
            runner_backpressure: inner.runner_backpressure.load(Ordering::Relaxed),
            runner_closed: inner.runner_closed.load(Ordering::Relaxed),
            engine_errors: inner.engine_errors.load(Ordering::Relaxed),
            reply_dropped: inner.reply_dropped.load(Ordering::Relaxed),
            events_published: inner.events_published.load(Ordering::Relaxed),
        }
    }
}

impl NatsAdapter {
    pub async fn run(
        client: async_nats::Client,
        handle: EngineHandle,
        subjects: NatsSubjects,
        metrics: NatsAdapterMetrics,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        Self::run_inner(client, handle, subjects, metrics, None).await
    }

    pub async fn run_with_journal(
        client: async_nats::Client,
        handle: EngineHandle,
        subjects: NatsSubjects,
        metrics: NatsAdapterMetrics,
        journal: CommandJournal,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        Self::run_inner(client, handle, subjects, metrics, Some(journal)).await
    }

    async fn run_inner(
        client: async_nats::Client,
        handle: EngineHandle,
        subjects: NatsSubjects,
        metrics: NatsAdapterMetrics,
        mut journal: Option<CommandJournal>,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        let mut sub = client.subscribe(subjects.commands.clone()).await?;
        while let Some(message) = sub.next().await {
            metrics.inner.received.fetch_add(1, Ordering::Relaxed);
            let command = serde_json::from_slice::<CommandEnvelope>(&message.payload)
                .map_err(|e| e.to_string())
                .and_then(SequencedCommand::try_from)
                .map_err(|e| e.to_string());
            match command {
                Err(reason) => {
                    metrics.inner.decode_errors.fetch_add(1, Ordering::Relaxed);
                    publish_event(
                        &client,
                        &subjects.events,
                        EventEnvelope::adapter_error(reason),
                        &metrics,
                    )
                    .await?;
                }
                Ok(command) => match handle.try_submit(command) {
                    Ok(reply) => match reply.await {
                        Ok(Ok(events)) => {
                            if let Some(journal) = journal.as_mut() {
                                journal.append_encoded(&message.payload)?;
                            }
                            for event in events {
                                publish_event(
                                    &client,
                                    &subjects.events,
                                    EventEnvelope::from(event),
                                    &metrics,
                                )
                                .await?;
                            }
                        }
                        Ok(Err(error)) => {
                            metrics.inner.engine_errors.fetch_add(1, Ordering::Relaxed);
                            publish_event(
                                &client,
                                &subjects.events,
                                EventEnvelope::adapter_error(format!("{error:?}")),
                                &metrics,
                            )
                            .await?;
                        }
                        Err(_) => {
                            metrics.inner.reply_dropped.fetch_add(1, Ordering::Relaxed);
                            publish_event(
                                &client,
                                &subjects.events,
                                EventEnvelope::adapter_error("runner reply dropped"),
                                &metrics,
                            )
                            .await?;
                        }
                    },
                    Err(SubmitError::Backpressure) => {
                        metrics
                            .inner
                            .runner_backpressure
                            .fetch_add(1, Ordering::Relaxed);
                        publish_event(
                            &client,
                            &subjects.events,
                            EventEnvelope::adapter_error("backpressure"),
                            &metrics,
                        )
                        .await?;
                    }
                    Err(SubmitError::Closed) => {
                        metrics.inner.runner_closed.fetch_add(1, Ordering::Relaxed);
                        publish_event(
                            &client,
                            &subjects.events,
                            EventEnvelope::adapter_error("runner closed"),
                            &metrics,
                        )
                        .await?;
                    }
                },
            }
        }
        Ok(())
    }
}

async fn publish_event(
    client: &async_nats::Client,
    subject: &str,
    event: EventEnvelope,
    metrics: &NatsAdapterMetrics,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    client
        .publish(subject.to_owned(), serde_json::to_vec(&event)?.into())
        .await?;
    metrics
        .inner
        .events_published
        .fetch_add(1, Ordering::Relaxed);
    Ok(())
}
