use std::{
    error::Error,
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

/// Core-NATS boundary around a single-instrument risk engine.
pub struct RiskAdapter;

impl RiskAdapter {
    pub async fn run(
        client: async_nats::Client,
        mut engine: RiskEngine,
        subjects: RiskSubjects,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        let mut quotes = client.subscribe(subjects.quotes.clone()).await?;
        let mut orders = client.subscribe(subjects.orders.clone()).await?;
        loop {
            tokio::select! {
                message = quotes.next() => match message {
                    Some(message) => {
                        if let Ok(quote) = serde_json::from_slice(&message.payload) {
                            engine.on_quote(quote);
                        }
                    }
                    None => return Ok(()),
                },
                message = orders.next() => match message {
                    Some(message) => {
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
                                publish(&client, &subjects.events, &event).await?;
                                if matches!(decision, RiskDecision::Accepted(_)) {
                                    publish(&client, &subjects.commands, &envelope).await?;
                                }
                            }
                            Err(_) => {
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
