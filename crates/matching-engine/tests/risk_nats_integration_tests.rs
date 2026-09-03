use std::{path::PathBuf, process::Command, time::Duration};

use futures_util::StreamExt;
use matching_engine::{
    CommandEnvelope, Quote, RiskAdapter, RiskAdapterMetrics, RiskConfig, RiskEngine, RiskEvent,
    RiskSubjects, WireCommand, WireOrder,
};

#[tokio::test]
async fn risk_adapter_forwards_only_accepted_commands() {
    let binary = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".tools/nats/nats-server-v2.14.5-darwin-amd64/nats-server");
    let mut server = Command::new(binary).args(["-p", "4224"]).spawn().unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let client = async_nats::connect("nats://127.0.0.1:4224").await.unwrap();
    let subjects = RiskSubjects::for_instrument("BTCUSDT");
    let mut decisions = client.subscribe(subjects.events.clone()).await.unwrap();
    let mut commands = client.subscribe(subjects.commands.clone()).await.unwrap();
    let engine = RiskEngine::new(RiskConfig {
        price_scale: 4,
        max_quote_age_ns: 1_000_000_000,
        max_notional_ticks: 1_000,
    });
    let adapter = tokio::spawn(RiskAdapter::run(client.clone(), engine, subjects.clone()));
    tokio::time::sleep(Duration::from_millis(50)).await;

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

    for (sequence, price) in [(1, 100), (2, 101), (3, 100)] {
        client
            .publish(
                subjects.orders.clone(),
                serde_json::to_vec(&CommandEnvelope {
                    sequence,
                    command: WireCommand::Submit {
                        order: WireOrder::limit_buy(sequence, price, 10),
                    },
                })
                .unwrap()
                .into(),
            )
            .await
            .unwrap();
    }
    client.flush().await.unwrap();

    let first: RiskEvent = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), decisions.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    let second: RiskEvent = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), decisions.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    let third: RiskEvent = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), decisions.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    assert_eq!(first.sequence, 1);
    assert!(first.accepted);
    assert_eq!(second.sequence, 2);
    assert!(!second.accepted);
    assert_eq!(third.sequence, 3);
    assert!(third.accepted);

    let forwarded: CommandEnvelope = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), commands.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    assert_eq!(forwarded.sequence, 1);
    let forwarded_after_rejection: CommandEnvelope = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), commands.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    assert_eq!(forwarded_after_rejection.sequence, 2);
    assert!(
        tokio::time::timeout(Duration::from_millis(200), commands.next())
            .await
            .is_err()
    );

    adapter.abort();
    drop(client);
    server.kill().unwrap();
    server.wait().unwrap();
}

#[tokio::test]
async fn risk_adapter_reports_message_and_decision_metrics() {
    let binary = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".tools/nats/nats-server-v2.14.5-darwin-amd64/nats-server");
    let mut server = Command::new(binary).args(["-p", "4226"]).spawn().unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let client = async_nats::connect("nats://127.0.0.1:4226").await.unwrap();
    let subjects = RiskSubjects::for_instrument("BTCUSDT");
    let metrics = RiskAdapterMetrics::default();
    let adapter = tokio::spawn(RiskAdapter::run_with_metrics(
        client.clone(),
        RiskEngine::new(RiskConfig {
            price_scale: 4,
            max_quote_age_ns: 1_000_000_000,
            max_notional_ticks: 1_000,
        }),
        subjects.clone(),
        metrics.clone(),
    ));
    tokio::time::sleep(Duration::from_millis(50)).await;

    client
        .publish(subjects.quotes.clone(), b"not-json".to_vec().into())
        .await
        .unwrap();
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
        .publish(subjects.orders.clone(), b"not-json".to_vec().into())
        .await
        .unwrap();
    for (sequence, price) in [(1, 100), (2, 101)] {
        client
            .publish(
                subjects.orders.clone(),
                serde_json::to_vec(&CommandEnvelope {
                    sequence,
                    command: WireCommand::Submit {
                        order: WireOrder::limit_buy(sequence, price, 10),
                    },
                })
                .unwrap()
                .into(),
            )
            .await
            .unwrap();
    }
    client.flush().await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;

    assert_eq!(
        metrics.snapshot(),
        matching_engine::RiskAdapterMetricsSnapshot {
            quotes_received: 2,
            orders_received: 3,
            accepted: 1,
            rejected: 1,
            invalid_messages: 2,
        }
    );

    adapter.abort();
    drop(client);
    server.kill().unwrap();
    server.wait().unwrap();
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}
