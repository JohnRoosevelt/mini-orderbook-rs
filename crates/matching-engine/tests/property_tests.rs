use matching_engine::{Engine, SequencedCommand};
use mini_orderbook::{Order, OrderType, Price, Quantity, Side, TimeInForce, TimestampNs};
use proptest::prelude::*;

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

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn replay_matches_original_for_random_valid_command_streams(
        actions in prop::collection::vec((any::<bool>(), any::<bool>(), 90u8..111, 1u8..21, 1u16..128), 1..80)
    ) {
        let commands: Vec<_> = actions.into_iter().enumerate().map(
            |(index, (is_submit, is_buy, price, qty, cancel_id))| {
                let sequence = index as u64 + 1;
                if is_submit {
                    let side = if is_buy { Side::Buy } else { Side::Sell };
                    SequencedCommand::submit(sequence, limit(sequence, side, price.into(), qty.into()))
                } else {
                    SequencedCommand::cancel(sequence, cancel_id.into())
                }
            }
        ).collect();
        let mut original = Engine::new("BTCUSDT");
        for command in commands {
            original.process(command).unwrap();
        }

        let replayed = Engine::replay("BTCUSDT", original.commands().iter().cloned()).unwrap();

        prop_assert_eq!(replayed.commands(), original.commands());
        prop_assert_eq!(replayed.journal(), original.journal());
        prop_assert_eq!(replayed.best_bid(), original.best_bid());
        prop_assert_eq!(replayed.best_ask(), original.best_ask());
        prop_assert_eq!(replayed.next_sequence(), original.next_sequence());
    }

    #[test]
    fn invalid_sequence_never_changes_engine_state(gap in 3u64..32) {
        let mut engine = Engine::new("BTCUSDT");
        engine.process(SequencedCommand::submit(1, limit(1, Side::Buy, 100, 10))).unwrap();
        let commands_before = engine.commands().to_vec();
        let journal_before = engine.journal().to_vec();
        let bid_before = engine.best_bid();

        prop_assert!(engine.process(SequencedCommand::cancel(gap, 1)).is_err());
        prop_assert_eq!(engine.commands(), commands_before.as_slice());
        prop_assert_eq!(engine.journal(), journal_before.as_slice());
        prop_assert_eq!(engine.best_bid(), bid_before);
        prop_assert_eq!(engine.next_sequence(), 2);
    }
}
