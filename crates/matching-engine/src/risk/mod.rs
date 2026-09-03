//! Deterministic pre-trade risk rules.

mod engine;

pub use engine::{Quote, RiskConfig, RiskDecision, RiskEngine, RiskReject};
