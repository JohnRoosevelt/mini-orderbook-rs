use std::{fs, path::PathBuf};

use matching_engine::{CommandEnvelope, CommandJournal, WireCommand, WireOrder};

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

fn temporary_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "matching-engine-journal-{}-{name}",
        std::process::id()
    ))
}
