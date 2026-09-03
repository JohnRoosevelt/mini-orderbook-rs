use matching_engine::{Quote, RiskConfig, RiskDecision, RiskEngine, RiskReject, SequencedCommand};
use mini_orderbook::{Order, OrderType, Price, Quantity, Side, TimeInForce, TimestampNs};

fn config() -> RiskConfig {
    RiskConfig {
        price_scale: 4,
        max_quote_age_ns: 10,
        max_notional_ticks: 1_000,
    }
}

fn quote(ts_ns: u64) -> Quote {
    Quote {
        ts_ns,
        bid_ticks: 99,
        ask_ticks: 101,
        bid_qty: 100,
        ask_qty: 100,
        price_scale: 4,
    }
}

fn limit(sequence: u64, price: u64, qty: u64) -> SequencedCommand {
    SequencedCommand::submit(
        sequence,
        Order {
            client_order_id: sequence,
            side: Side::Buy,
            order_type: OrderType::Limit,
            price: Some(Price::new(price)),
            qty: Quantity::new(qty),
            tif: TimeInForce::Gtc,
            post_only: false,
            ts: TimestampNs::new(0),
        },
    )
}

#[test]
fn accepts_limit_order_within_notional_limit() {
    let mut engine = RiskEngine::new(config());
    engine.on_quote(quote(100));

    assert!(matches!(
        engine.evaluate(limit(1, 100, 10), 105),
        RiskDecision::Accepted(_)
    ));
}

#[test]
fn rejects_limit_order_above_notional_limit() {
    let mut engine = RiskEngine::new(config());
    engine.on_quote(quote(100));

    assert!(matches!(
        engine.evaluate(limit(1, 101, 10), 105),
        RiskDecision::Rejected {
            reason: RiskReject::NotionalLimit,
            ..
        }
    ));
}

#[test]
fn market_buy_uses_latest_ask_for_notional() {
    let mut engine = RiskEngine::new(RiskConfig {
        max_notional_ticks: 1_000,
        ..config()
    });
    engine.on_quote(quote(100));
    let order = Order {
        client_order_id: 1,
        side: Side::Buy,
        order_type: OrderType::Market,
        price: None,
        qty: Quantity::new(10),
        tif: TimeInForce::Gtc,
        post_only: false,
        ts: TimestampNs::new(0),
    };

    assert!(matches!(
        engine.evaluate(SequencedCommand::submit(1, order), 105),
        RiskDecision::Rejected {
            reason: RiskReject::NotionalLimit,
            ..
        }
    ));
}

#[test]
fn rejects_market_order_when_quote_is_stale() {
    let mut engine = RiskEngine::new(config());
    engine.on_quote(quote(100));
    let order = Order {
        client_order_id: 1,
        side: Side::Sell,
        order_type: OrderType::Market,
        price: None,
        qty: Quantity::new(1),
        tif: TimeInForce::Gtc,
        post_only: false,
        ts: TimestampNs::new(0),
    };

    assert!(matches!(
        engine.evaluate(SequencedCommand::submit(1, order), 111),
        RiskDecision::Rejected {
            reason: RiskReject::StaleQuote,
            ..
        }
    ));
}

#[test]
fn cancel_bypasses_quote_and_notional_checks() {
    let mut engine = RiskEngine::new(config());
    let command = SequencedCommand::cancel(1, 42);

    assert_eq!(
        engine.evaluate(command.clone(), 1_000),
        RiskDecision::Accepted(command)
    );
}

#[test]
fn rejects_notional_multiplication_overflow() {
    let mut engine = RiskEngine::new(config());
    engine.on_quote(quote(100));

    assert!(matches!(
        engine.evaluate(limit(1, u64::MAX, 2), 105),
        RiskDecision::Rejected {
            reason: RiskReject::NotionalOverflow,
            ..
        }
    ));
}
