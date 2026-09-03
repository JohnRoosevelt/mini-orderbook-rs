use matching_engine::{
    CommandEnvelope, EventEnvelope, NatsSubjects, WireCommand, WireEvent, WireOrder,
};

#[test]
fn command_envelope_round_trips_as_integer_tick_json() {
    let envelope = CommandEnvelope {
        sequence: 7,
        command: WireCommand::Submit {
            order: WireOrder::limit_buy(41, 6_432_155, 123),
        },
    };

    let json = serde_json::to_string(&envelope).unwrap();
    assert!(json.contains("6432155"));
    assert_eq!(
        serde_json::from_str::<CommandEnvelope>(&json).unwrap(),
        envelope
    );
}

#[test]
fn event_envelope_round_trips_trade_and_adapter_error() {
    let trade = EventEnvelope::trade(7, 2, 1, 100, 10);
    assert_eq!(
        serde_json::from_slice::<EventEnvelope>(&serde_json::to_vec(&trade).unwrap()).unwrap(),
        trade
    );

    let error = EventEnvelope::adapter_error("invalid JSON");
    assert!(matches!(error.event, WireEvent::AdapterError { .. }));
}

#[test]
fn subjects_are_instrument_scoped() {
    assert_eq!(
        NatsSubjects::for_instrument("BTCUSDT"),
        NatsSubjects {
            commands: "exec.commands.BTCUSDT".into(),
            events: "exec.events.BTCUSDT".into(),
        }
    );
}
