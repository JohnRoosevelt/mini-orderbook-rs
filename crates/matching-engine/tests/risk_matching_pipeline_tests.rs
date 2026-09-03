use std::{path::PathBuf, process::Command, time::Duration};

use futures_util::StreamExt;
use matching_engine::{
    CommandEnvelope, EventEnvelope, Quote, RiskEvent, RiskSubjects, WireCommand, WireEvent,
    WireOrder, WireOrderType, WireSide, WireTif,
};

#[tokio::test]
async fn risk_rejection_does_not_block_later_order_from_matching() {
    let risk_binary = env!("CARGO_BIN_EXE_risk-service");
    let matching_binary = env!("CARGO_BIN_EXE_matching-service");
    let mut nats = Command::new(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".tools/nats/nats-server-v2.14.5-darwin-amd64/nats-server"),
    )
    .args(["-p", "4229"])
    .spawn()
    .unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let mut risk = Command::new(risk_binary)
        .env("NATS_URL", "nats://127.0.0.1:4229")
        .env("RISK_MAX_NOTIONAL_TICKS", "1000")
        .spawn()
        .unwrap();
    let mut matching = Command::new(matching_binary)
        .env("NATS_URL", "nats://127.0.0.1:4229")
        .spawn()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;

    let client = async_nats::connect("nats://127.0.0.1:4229").await.unwrap();
    let risk_subjects = RiskSubjects::for_instrument("BTCUSDT");
    let mut decisions = client
        .subscribe(risk_subjects.events.clone())
        .await
        .unwrap();
    let mut execution = client.subscribe("exec.events.BTCUSDT").await.unwrap();
    client
        .publish(
            risk_subjects.quotes.clone(),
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

    for (sequence, side, price) in [(1, "buy", 100), (2, "buy", 101), (3, "sell", 100)] {
        client
            .publish(
                risk_subjects.orders.clone(),
                serde_json::to_vec(&CommandEnvelope {
                    sequence,
                    command: WireCommand::Submit {
                        order: if side == "buy" {
                            WireOrder::limit_buy(sequence, price, 10)
                        } else {
                            WireOrder {
                                client_order_id: sequence,
                                side: WireSide::Sell,
                                order_type: WireOrderType::Limit,
                                price: Some(price),
                                qty: 10,
                                tif: WireTif::Gtc,
                                post_only: false,
                                ts: 0,
                            }
                        },
                    },
                })
                .unwrap()
                .into(),
            )
            .await
            .unwrap();
    }
    client.flush().await.unwrap();

    let decisions: Vec<RiskEvent> = read_messages(&mut decisions, 3).await;
    assert_eq!(
        decisions
            .iter()
            .map(|event| event.accepted)
            .collect::<Vec<_>>(),
        vec![true, false, true]
    );
    let events: Vec<EventEnvelope> = read_messages(&mut execution, 3).await;
    assert_eq!(events[0].sequence, 1);
    assert!(matches!(
        events[0].event,
        WireEvent::Accepted { order_id: 1 }
    ));
    assert_eq!(events[1].sequence, 2);
    assert!(matches!(events[1].event, WireEvent::Trade { .. }));
    assert_eq!(events[2].sequence, 2);
    assert!(matches!(
        events[2].event,
        WireEvent::Accepted { order_id: 3 }
    ));

    risk.kill().unwrap();
    risk.wait().unwrap();
    matching.kill().unwrap();
    matching.wait().unwrap();
    nats.kill().unwrap();
    nats.wait().unwrap();
}

async fn read_messages<T: serde::de::DeserializeOwned>(
    subscription: &mut async_nats::Subscriber,
    count: usize,
) -> Vec<T> {
    let mut messages = Vec::with_capacity(count);
    for _ in 0..count {
        let message = tokio::time::timeout(Duration::from_secs(2), subscription.next())
            .await
            .unwrap()
            .unwrap();
        messages.push(serde_json::from_slice(&message.payload).unwrap());
    }
    messages
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}
