use std::{fs, path::PathBuf, process::Command, time::Duration};

use futures_util::StreamExt;
use matching_engine::{
    CommandEnvelope, EventEnvelope, NatsSubjects, WireCommand, WireEvent, WireOrder,
};

#[tokio::test]
async fn matching_service_reconnects_and_publishes_events() {
    let service_binary = env!("CARGO_BIN_EXE_matching-service");
    let journal_path = std::env::temp_dir().join(format!(
        "matching-service-recovery-{}.jsonl",
        std::process::id()
    ));
    let mut service = Command::new(service_binary)
        .env("NATS_URL", "nats://127.0.0.1:4228")
        .env("ENGINE_RECONNECT_DELAY_MS", "25")
        .env("ENGINE_JOURNAL_PATH", &journal_path)
        .spawn()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;

    let nats_binary = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".tools/nats/nats-server-v2.14.5-darwin-amd64/nats-server");
    let mut nats = Command::new(nats_binary)
        .args(["-p", "4228"])
        .spawn()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;

    let client = async_nats::connect("nats://127.0.0.1:4228").await.unwrap();
    let subjects = NatsSubjects::for_instrument("BTCUSDT");
    let mut events = client.subscribe(subjects.events.clone()).await.unwrap();
    client
        .publish(
            subjects.commands.clone(),
            serde_json::to_vec(&CommandEnvelope {
                sequence: 1,
                command: WireCommand::Submit {
                    order: WireOrder::limit_buy(1, 100, 10),
                },
            })
            .unwrap()
            .into(),
        )
        .await
        .unwrap();
    client.flush().await.unwrap();

    let event: EventEnvelope = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), events.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    assert_eq!(event.sequence, 1);
    assert!(matches!(event.event, WireEvent::Accepted { order_id: 1 }));

    service.kill().unwrap();
    service.wait().unwrap();
    let mut recovered_service = Command::new(service_binary)
        .env("NATS_URL", "nats://127.0.0.1:4228")
        .env("ENGINE_RECONNECT_DELAY_MS", "25")
        .env("ENGINE_JOURNAL_PATH", &journal_path)
        .spawn()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    client
        .publish(
            subjects.commands.clone(),
            serde_json::to_vec(&CommandEnvelope {
                sequence: 2,
                command: WireCommand::Submit {
                    order: WireOrder::limit_buy(2, 99, 10),
                },
            })
            .unwrap()
            .into(),
        )
        .await
        .unwrap();
    client.flush().await.unwrap();
    let recovered: EventEnvelope = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), events.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    assert_eq!(recovered.sequence, 2);
    assert!(matches!(
        recovered.event,
        WireEvent::Accepted { order_id: 2 }
    ));

    recovered_service.kill().unwrap();
    recovered_service.wait().unwrap();
    nats.kill().unwrap();
    nats.wait().unwrap();
    fs::remove_file(journal_path).unwrap();
}

#[test]
fn matching_service_refuses_to_start_with_corrupted_journal() {
    let journal_path = std::env::temp_dir().join(format!(
        "matching-service-corrupted-{}.jsonl",
        std::process::id()
    ));
    fs::write(&journal_path, b"not-json\n").unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_matching-service"))
        .env("ENGINE_JOURNAL_PATH", &journal_path)
        .status()
        .unwrap();
    assert!(!status.success());
    fs::remove_file(journal_path).unwrap();
}
