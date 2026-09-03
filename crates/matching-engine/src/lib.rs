//! Deterministic matching-engine protocol and engine layers.

mod engine;
mod journal;
mod load;
mod nats;
mod protocol;
mod risk;
mod runtime;

pub use engine::{Engine, EngineError};
pub use journal::{CommandJournal, JournalError};
pub use load::{run_load, LatencyMetrics, LoadConfig, LoadError, LoadResult};
pub use nats::{
    CommandEnvelope, EventEnvelope, NatsAdapter, NatsAdapterMetrics, NatsAdapterMetricsSnapshot,
    NatsSubjects, WireCommand, WireEvent, WireOrder, WireOrderType, WireSide, WireTif,
};
pub use protocol::{Command, Event, SequencedCommand, SequencedEvent};
pub use risk::{
    Quote, RiskAdapter, RiskAdapterMetrics, RiskAdapterMetricsSnapshot, RiskConfig, RiskDecision,
    RiskEngine, RiskEvent, RiskExecutionSequence, RiskReject, RiskSubjects,
};
pub use runtime::{EngineHandle, EngineRunner, RunnerConfigError, RunnerMetrics, SubmitError};
