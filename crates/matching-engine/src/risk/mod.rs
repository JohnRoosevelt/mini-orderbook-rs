//! Deterministic pre-trade risk rules.

mod engine;
mod nats;

pub use engine::{Quote, RiskConfig, RiskDecision, RiskEngine, RiskReject};
pub use nats::{
    RiskAdapter, RiskAdapterMetrics, RiskAdapterMetricsSnapshot, RiskEvent, RiskExecutionSequence,
    RiskSubjects,
};
