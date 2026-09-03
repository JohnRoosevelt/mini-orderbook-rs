use std::time::Duration;

use matching_engine::{run_load, LatencyMetrics, LoadConfig, LoadResult, RunnerMetrics};

#[tokio::test]
async fn load_run_processes_every_configured_command() {
    let result = run_load(LoadConfig {
        command_count: 3,
        capacity: 1,
    })
    .await
    .unwrap();

    assert_eq!(result.received, 3);
    assert_eq!(result.latency.sample_count, 3);
    assert!(result.latency.p50 <= result.latency.p99);
    assert!(result.latency.p99 <= result.latency.max);
    assert_eq!(
        result.metrics,
        RunnerMetrics {
            submitted: 3,
            backpressure: result.metrics.backpressure,
            processed: 3,
            engine_errors: 0,
            events: 3,
        }
    );
    assert!(result.elapsed.as_nanos() > 0);
}

#[test]
fn result_reports_received_commands_per_second() {
    let result = LoadResult {
        elapsed: Duration::from_millis(500),
        received: 1_000,
        metrics: RunnerMetrics::default(),
        latency: LatencyMetrics::default(),
    };

    assert_eq!(result.commands_per_second(), 2_000.0);

    let zero_elapsed = LoadResult {
        elapsed: Duration::ZERO,
        received: 1_000,
        metrics: RunnerMetrics::default(),
        latency: LatencyMetrics::default(),
    };
    assert_eq!(zero_elapsed.commands_per_second(), 0.0);
}
