use matching_engine::{
    Engine, EngineRunner, Event, RunnerConfigError, RunnerMetrics, SequencedCommand, SubmitError,
};
use mini_orderbook::{Order, OrderType, Price, Quantity, Side, TimeInForce, TimestampNs};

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

fn submit(sequence: u64, order: Order) -> SequencedCommand {
    SequencedCommand::submit(sequence, order)
}

#[test]
fn zero_capacity_returns_a_configuration_error() {
    assert!(matches!(
        EngineRunner::spawn(Engine::new("BTCUSDT"), 0),
        Err(RunnerConfigError::ZeroCapacity)
    ));
}

#[tokio::test]
async fn metrics_count_a_successfully_processed_command() {
    let (handle, worker) = EngineRunner::spawn(Engine::new("BTCUSDT"), 1).unwrap();
    handle
        .try_submit(submit(1, limit(1, Side::Buy, 100, 10)))
        .unwrap()
        .await
        .unwrap()
        .unwrap();

    assert_eq!(
        handle.metrics(),
        RunnerMetrics {
            submitted: 1,
            backpressure: 0,
            processed: 1,
            engine_errors: 0,
            events: 1,
        }
    );
    drop(handle);
    worker.await.unwrap();
}

#[tokio::test]
async fn worker_returns_engine_results_in_submission_order() {
    let (handle, worker) = EngineRunner::spawn(Engine::new("BTCUSDT"), 1024).unwrap();
    let first = handle
        .try_submit(submit(1, limit(1, Side::Sell, 100, 10)))
        .unwrap();
    let second = handle
        .try_submit(submit(2, limit(2, Side::Buy, 100, 10)))
        .unwrap();

    assert!(matches!(
        first.await.unwrap().unwrap()[0].event,
        Event::Accepted { order_id: 1 }
    ));
    assert!(matches!(
        second.await.unwrap().unwrap()[0].event,
        Event::Trade(_)
    ));
    drop(handle);
    assert_eq!(worker.await.unwrap().next_sequence(), 3);
}

#[tokio::test]
async fn full_queue_returns_backpressure_without_accepting_second_command() {
    let (handle, worker) = EngineRunner::spawn(Engine::new("BTCUSDT"), 1).unwrap();
    let first = handle
        .try_submit(submit(1, limit(1, Side::Buy, 100, 10)))
        .unwrap();

    assert!(matches!(
        handle.try_submit(submit(2, limit(2, Side::Buy, 99, 10))),
        Err(SubmitError::Backpressure)
    ));

    first.await.unwrap().unwrap();
    assert_eq!(
        handle.metrics(),
        RunnerMetrics {
            submitted: 1,
            backpressure: 1,
            processed: 1,
            engine_errors: 0,
            events: 1,
        }
    );
    drop(handle);
    assert_eq!(worker.await.unwrap().next_sequence(), 2);
}

#[tokio::test]
async fn metrics_count_a_worker_engine_error() {
    let (handle, worker) = EngineRunner::spawn(Engine::new("BTCUSDT"), 1).unwrap();
    assert!(handle
        .try_submit(submit(2, limit(1, Side::Buy, 100, 10)))
        .unwrap()
        .await
        .unwrap()
        .is_err());

    assert_eq!(
        handle.metrics(),
        RunnerMetrics {
            submitted: 1,
            backpressure: 0,
            processed: 1,
            engine_errors: 1,
            events: 0,
        }
    );
    drop(handle);
    worker.await.unwrap();
}

#[tokio::test]
async fn closed_worker_rejects_new_commands() {
    let (handle, worker) = EngineRunner::spawn(Engine::new("BTCUSDT"), 1024).unwrap();
    worker.abort();
    assert!(worker.await.is_err());

    assert!(matches!(
        handle.try_submit(submit(1, limit(1, Side::Buy, 100, 10))),
        Err(SubmitError::Closed)
    ));
}
