use std::{path::PathBuf, process::Command, time::Duration};

use futures_util::StreamExt;
use matching_engine::{CommandEnvelope, Quote, RiskEvent, RiskSubjects, WireCommand, WireOrder};

#[tokio::test]
async fn risk_service_reconnects_when_nats_starts_after_it() {
    let service_binary = env!("CARGO_BIN_EXE_risk-service");
    let mut service = Command::new(service_binary)
        .env("NATS_URL", "nats://127.0.0.1:4227")
        .env("RISK_RECONNECT_DELAY_MS", "25")
        .spawn()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;

    let nats_binary = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".tools/nats/nats-server-v2.14.5-darwin-amd64/nats-server");
    let mut nats = Command::new(nats_binary)
        .args(["-p", "4227"])
        .spawn()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;

    let client = async_nats::connect("nats://127.0.0.1:4227").await.unwrap();
    let subjects = RiskSubjects::for_instrument("BTCUSDT");
    let mut decisions = client.subscribe(subjects.events.clone()).await.unwrap();
    client
        .publish(
            subjects.quotes.clone(),
            serde_json::to_vec(&Quote {
                ts_ns: now_ns(),
                bid_ticks: 99,
                ask_ticks: 101,
                bid_qty: 100,
                ask_qty: 100,
                price_scale: 4,
            })
            .unwrap()
            .into(),
        )
        .await
        .unwrap();
    client.flush().await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    client
        .publish(
            subjects.orders.clone(),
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

    let event: RiskEvent = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), decisions.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    assert_eq!(event.sequence, 1);
    assert!(event.accepted);

    service.kill().unwrap();
    service.wait().unwrap();
    nats.kill().unwrap();
    nats.wait().unwrap();
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}
