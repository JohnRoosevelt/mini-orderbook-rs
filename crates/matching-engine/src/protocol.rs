//! Stable command and event vocabulary for the matching-engine boundary.

use mini_orderbook::{Fill, Order};

/// A command accepted by the single-threaded engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Submit(Order),
    Cancel { client_order_id: u64 },
}

/// A command with its externally assigned, total order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequencedCommand {
    pub sequence: u64,
    pub command: Command,
}

impl SequencedCommand {
    pub const fn cancel(sequence: u64, client_order_id: u64) -> Self {
        Self {
            sequence,
            command: Command::Cancel { client_order_id },
        }
    }

    pub fn submit(sequence: u64, order: Order) -> Self {
        Self {
            sequence,
            command: Command::Submit(order),
        }
    }
}

/// A business outcome emitted while processing one command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Accepted { order_id: u64 },
    Rejected { order_id: u64, reason: String },
    Trade(Fill),
    Canceled { order_id: u64 },
    CancelRejected { order_id: u64 },
}

impl Event {
    pub const fn accepted(order_id: u64) -> Self {
        Self::Accepted { order_id }
    }

    pub const fn order_id(&self) -> u64 {
        match self {
            Self::Accepted { order_id }
            | Self::Rejected { order_id, .. }
            | Self::Canceled { order_id }
            | Self::CancelRejected { order_id } => *order_id,
            Self::Trade(fill) => fill.aggressor_id,
        }
    }
}

/// An emitted event tagged with the command sequence that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequencedEvent {
    pub sequence: u64,
    pub event: Event,
}

impl SequencedEvent {
    pub const fn new(sequence: u64, event: Event) -> Self {
        Self { sequence, event }
    }
}
