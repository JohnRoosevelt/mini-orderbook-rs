use std::{fs, path::PathBuf};

use matching_engine::{
    CommandEnvelope, CommandJournal, Engine, SequencedCommand, WireCommand, WireOrder,
};

#[test]
fn command_journal_replays_appended_envelopes_in_order() {
    let path = temporary_path("commands.jsonl");
    let mut journal = CommandJournal::open(&path).unwrap();
    let first = CommandEnvelope {
        sequence: 1,
        command: WireCommand::Submit {
            order: WireOrder::limit_buy(1, 100, 10),
        },
    };
    let second = CommandEnvelope {
        sequence: 2,
        command: WireCommand::Cancel { client_order_id: 1 },
    };
    journal.append(&first).unwrap();
    journal.append(&second).unwrap();
    drop(journal);

    assert_eq!(CommandJournal::load(&path).unwrap(), vec![first, second]);
    fs::remove_file(path).unwrap();
}

#[test]
fn engine_replay_restores_next_sequence_from_journal() {
    let path = temporary_path("replay.jsonl");
    let mut journal = CommandJournal::open(&path).unwrap();
    journal
        .append(&CommandEnvelope {
            sequence: 1,
            command: WireCommand::Submit {
                order: WireOrder::limit_buy(1, 100, 10),
            },
        })
        .unwrap();
    journal
        .append(&CommandEnvelope {
            sequence: 2,
            command: WireCommand::Cancel { client_order_id: 1 },
        })
        .unwrap();
    drop(journal);

    let commands = CommandJournal::load(&path)
        .unwrap()
        .into_iter()
        .map(SequencedCommand::try_from)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let engine = Engine::replay("BTCUSDT", commands).unwrap();
    assert_eq!(engine.next_sequence(), 3);
    assert_eq!(engine.best_bid(), None);
    fs::remove_file(path).unwrap();
}

#[test]
fn command_journal_rejects_corrupted_record() {
    let path = temporary_path("corrupted.jsonl");
    fs::write(&path, b"not-json\n").unwrap();
    assert!(CommandJournal::load(&path).is_err());
    fs::remove_file(path).unwrap();
}

fn temporary_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "matching-engine-journal-{}-{name}",
        std::process::id()
    ))
}
