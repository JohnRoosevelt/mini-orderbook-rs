use matching_engine::{Command, Engine, EngineError, Event, SequencedCommand, SequencedEvent};
use mini_orderbook::{Fill, Order, OrderType, Price, Quantity, Side, TimeInForce, TimestampNs};

fn limit(id: u64, side: Side, price: u64, qty: u64) -> Order {
    Order {
        client_order_id: id,
        side,
        order_type: OrderType::Limit,
        price: Some(Price::new(price)),
        qty: Quantity::new(qty),
        tif: TimeInForce::Gtc,
        post_only: false,
        ts: TimestampNs::new(0),
    }
}

fn submit(sequence: u64, order: Order) -> SequencedCommand {
    SequencedCommand {
        sequence,
        command: Command::Submit(order),
    }
}

#[test]
fn sequence_gap_is_rejected_without_changing_engine_state() {
    let mut engine = Engine::new("BTCUSDT");
    engine
        .process(submit(1, limit(1, Side::Buy, 100, 10)))
        .unwrap();
    let before = engine.best_bid();

    assert!(matches!(
        engine.process(submit(3, limit(2, Side::Buy, 99, 5))),
        Err(EngineError::SequenceMismatch {
            expected: 2,
            received: 3
        })
    ));
    assert_eq!(engine.best_bid(), before);
    assert_eq!(engine.next_sequence(), 2);
}

#[test]
fn accepted_submit_emits_command_sequence_and_order_id() {
    let mut engine = Engine::new("BTCUSDT");

    let events = engine
        .process(submit(1, limit(41, Side::Buy, 100, 10)))
        .unwrap();

    assert_eq!(events, vec![SequencedEvent::new(1, Event::accepted(41))]);
}

#[test]
fn cancel_emits_canceled_or_cancel_rejected_event() {
    let mut engine = Engine::new("BTCUSDT");
    engine
        .process(submit(1, limit(41, Side::Buy, 100, 10)))
        .unwrap();

    let canceled = engine.process(SequencedCommand::cancel(2, 41)).unwrap();
    let rejected = engine.process(SequencedCommand::cancel(3, 999)).unwrap();

    assert_eq!(
        canceled,
        vec![SequencedEvent::new(2, Event::Canceled { order_id: 41 })]
    );
    assert_eq!(
        rejected,
        vec![SequencedEvent::new(
            3,
            Event::CancelRejected { order_id: 999 }
        )]
    );
}

#[test]
fn rejected_submit_emits_rejection_event() {
    let mut engine = Engine::new("BTCUSDT");

    let events = engine
        .process(submit(1, limit(41, Side::Buy, 100, 0)))
        .unwrap();

    assert_eq!(
        events,
        vec![SequencedEvent::new(
            1,
            Event::Rejected {
                order_id: 41,
                reason: "zero quantity".into(),
            }
        )]
    );
}

#[test]
fn crossing_submit_emits_trade_before_acceptance() {
    let mut engine = Engine::new("BTCUSDT");
    engine
        .process(submit(1, limit(1, Side::Sell, 100, 10)))
        .unwrap();

    let events = engine
        .process(submit(2, limit(2, Side::Buy, 100, 10)))
        .unwrap();

    assert_eq!(
        events,
        vec![
            SequencedEvent::new(
                2,
                Event::Trade(Fill {
                    aggressor_id: 2,
                    resting_id: 1,
                    price: Price::new(100),
                    qty: Quantity::new(10),
                })
            ),
            SequencedEvent::new(2, Event::accepted(2)),
        ]
    );
}
