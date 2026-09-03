use mini_orderbook::{OrderType, Side};
use serde::{Deserialize, Serialize};

use crate::{Command, SequencedCommand};

/// Latest normalized top-of-book quote for one instrument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quote {
    pub ts_ns: u64,
    pub bid_ticks: u64,
    pub ask_ticks: u64,
    pub bid_qty: u64,
    pub ask_qty: u64,
    pub price_scale: u32,
}

/// Fixed risk limits for one instrument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RiskConfig {
    pub price_scale: u32,
    pub max_quote_age_ns: u64,
    pub max_notional_ticks: u64,
}

/// A rejected request's machine-readable reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskReject {
    MissingQuote,
    StaleQuote,
    PriceScaleMismatch,
    InvalidQuantity,
    InvalidLimitPrice,
    NotionalOverflow,
    NotionalLimit,
}

/// A pre-trade decision for one sequenced command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RiskDecision {
    Accepted(SequencedCommand),
    Rejected { sequence: u64, reason: RiskReject },
}

/// Owns quote state and evaluates deterministic pre-trade rules.
pub struct RiskEngine {
    config: RiskConfig,
    quote: Option<Quote>,
}

impl RiskEngine {
    pub const fn new(config: RiskConfig) -> Self {
        Self {
            config,
            quote: None,
        }
    }

    pub fn on_quote(&mut self, quote: Quote) {
        self.quote = Some(quote);
    }

    pub fn evaluate(&mut self, command: SequencedCommand, now_ns: u64) -> RiskDecision {
        let Command::Submit(order) = &command.command else {
            return RiskDecision::Accepted(command);
        };
        if order.qty.get() == 0 {
            return Self::reject(command.sequence, RiskReject::InvalidQuantity);
        }
        let quote = match self.quote {
            Some(quote) if quote.price_scale == self.config.price_scale => quote,
            Some(_) => return Self::reject(command.sequence, RiskReject::PriceScaleMismatch),
            None => return Self::reject(command.sequence, RiskReject::MissingQuote),
        };
        if now_ns.saturating_sub(quote.ts_ns) > self.config.max_quote_age_ns {
            return Self::reject(command.sequence, RiskReject::StaleQuote);
        }
        let price_ticks = match order.order_type {
            OrderType::Limit => match order.price.map(|price| price.get()) {
                Some(price) if price > 0 => price,
                _ => return Self::reject(command.sequence, RiskReject::InvalidLimitPrice),
            },
            OrderType::Market => match order.side {
                Side::Buy => quote.ask_ticks,
                Side::Sell => quote.bid_ticks,
            },
        };
        let notional = match price_ticks.checked_mul(order.qty.get()) {
            Some(notional) => notional,
            None => return Self::reject(command.sequence, RiskReject::NotionalOverflow),
        };
        if notional > self.config.max_notional_ticks {
            return Self::reject(command.sequence, RiskReject::NotionalLimit);
        }
        RiskDecision::Accepted(command)
    }

    const fn reject(sequence: u64, reason: RiskReject) -> RiskDecision {
        RiskDecision::Rejected { sequence, reason }
    }
}
