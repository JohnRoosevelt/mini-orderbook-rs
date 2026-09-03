use matching_engine::{Engine, SequencedCommand};
use mini_orderbook::{Order, OrderType, Price, Quantity, Side, TimeInForce, TimestampNs};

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

#[test]
fn replay_produces_identical_events_and_final_top_of_book() {
    let commands = vec![
        SequencedCommand::submit(1, limit(1, Side::Sell, 100, 10)),
        SequencedCommand::submit(2, limit(2, Side::Buy, 100, 10)),
        SequencedCommand::cancel(3, 999),
    ];
    let mut original = Engine::new("BTCUSDT");
    for command in commands {
        original.process(command).unwrap();
    }

    let replayed = Engine::replay("BTCUSDT", original.commands().iter().cloned()).unwrap();

    assert_eq!(replayed.commands(), original.commands());
    assert_eq!(replayed.journal(), original.journal());
    assert_eq!(replayed.best_bid(), original.best_bid());
    assert_eq!(replayed.best_ask(), original.best_ask());
    assert_eq!(replayed.next_sequence(), original.next_sequence());
}

#[test]
fn failed_sequence_is_not_recorded_in_command_or_event_journal() {
    let mut engine = Engine::new("BTCUSDT");
    engine
        .process(SequencedCommand::submit(1, limit(1, Side::Buy, 100, 10)))
        .unwrap();

    assert!(engine.process(SequencedCommand::cancel(3, 1)).is_err());

    assert_eq!(engine.commands().len(), 1);
    assert_eq!(engine.journal().len(), 1);
}
