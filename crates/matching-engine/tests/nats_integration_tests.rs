use std::{path::PathBuf, process::Command, time::Duration};

use futures_util::StreamExt;
use matching_engine::{
    CommandEnvelope, Engine, EngineRunner, EventEnvelope, NatsAdapter, NatsAdapterMetrics,
    NatsSubjects, WireCommand, WireEvent, WireOrder,
};

#[tokio::test]
async fn nats_command_is_converted_to_event() {
    let binary = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".tools/nats/nats-server-v2.14.5-darwin-amd64/nats-server");
    let mut server = Command::new(binary).args(["-p", "4223"]).spawn().unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let client = async_nats::connect("nats://127.0.0.1:4223").await.unwrap();
    let subjects = NatsSubjects::for_instrument("BTCUSDT");
    let mut events = client.subscribe(subjects.events.clone()).await.unwrap();
    let (handle, worker) = EngineRunner::spawn(Engine::new("BTCUSDT"), 16).unwrap();
    let metrics = NatsAdapterMetrics::new();
    let adapter = tokio::spawn(NatsAdapter::run(
        client.clone(),
        handle,
        subjects.clone(),
        metrics.clone(),
    ));
    tokio::time::sleep(Duration::from_millis(50)).await;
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
    let message = tokio::time::timeout(Duration::from_secs(2), events.next())
        .await
        .unwrap()
        .unwrap();
    let event: EventEnvelope = serde_json::from_slice(&message.payload).unwrap();
    assert_eq!(event.sequence, 1);
    assert!(matches!(event.event, WireEvent::Accepted { order_id: 1 }));
    client
        .publish(
            subjects.commands.clone(),
            serde_json::to_vec(&CommandEnvelope {
                sequence: 2,
                command: WireCommand::Submit {
                    order: WireOrder {
                        client_order_id: 2,
                        side: matching_engine::WireSide::Sell,
                        order_type: matching_engine::WireOrderType::Limit,
                        price: Some(100),
                        qty: 10,
                        tif: matching_engine::WireTif::Gtc,
                        post_only: false,
                        ts: 0,
                    },
                },
            })
            .unwrap()
            .into(),
        )
        .await
        .unwrap();
    client.flush().await.unwrap();
    let trade: EventEnvelope = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), events.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    let accepted: EventEnvelope = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), events.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    assert!(matches!(trade.event, WireEvent::Trade { .. }));
    assert!(matches!(
        accepted.event,
        WireEvent::Accepted { order_id: 2 }
    ));
    client
        .publish(subjects.commands.clone(), b"not json".to_vec().into())
        .await
        .unwrap();
    client.flush().await.unwrap();
    let error: EventEnvelope = serde_json::from_slice(
        &tokio::time::timeout(Duration::from_secs(2), events.next())
            .await
            .unwrap()
            .unwrap()
            .payload,
    )
    .unwrap();
    assert!(matches!(error.event, WireEvent::AdapterError { .. }));
    assert_eq!(metrics.snapshot().received, 3);
    assert_eq!(metrics.snapshot().decode_errors, 1);
    assert_eq!(metrics.snapshot().events_published, 4);
    adapter.abort();
    drop(client);
    worker.abort();
    server.kill().unwrap();
    server.wait().unwrap();
}
