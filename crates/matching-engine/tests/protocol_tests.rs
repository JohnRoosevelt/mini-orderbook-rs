use matching_engine::{Command, Event, SequencedCommand, SequencedEvent};

#[test]
fn command_and_event_keep_the_trigger_sequence() {
    let command = SequencedCommand::cancel(7, 41);

    assert_eq!(command.sequence, 7);
    assert!(matches!(
        command.command,
        Command::Cancel {
            client_order_id: 41
        }
    ));

    let event = SequencedEvent::new(7, Event::accepted(41));
    assert_eq!(event.sequence, 7);
    assert_eq!(event.event.order_id(), 41);
}
