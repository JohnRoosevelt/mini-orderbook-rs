use std::{env, time::Duration};

use matching_engine::{Engine, EngineRunner, NatsAdapter, NatsAdapterMetrics, NatsSubjects};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let instrument = env_or("ENGINE_INSTRUMENT", "BTCUSDT");
    let nats_url = env_or("NATS_URL", "nats://127.0.0.1:4222");
    let capacity = parse_env("ENGINE_QUEUE_CAPACITY", 1_024_usize)?;
    let reconnect_delay = Duration::from_millis(parse_env("ENGINE_RECONNECT_DELAY_MS", 1_000_u64)?);
    let (handle, _worker) = EngineRunner::spawn(Engine::new(&instrument), capacity)
        .map_err(|error| format!("invalid engine runner configuration: {error:?}"))?;
    let subjects = NatsSubjects::for_instrument(&instrument);
    let metrics = NatsAdapterMetrics::default();

    loop {
        match async_nats::connect(nats_url.clone()).await {
            Ok(client) => {
                eprintln!("matching service connected to {nats_url}");
                if let Err(error) =
                    NatsAdapter::run(client, handle.clone(), subjects.clone(), metrics.clone())
                        .await
                {
                    eprintln!("matching service disconnected: {error}");
                }
            }
            Err(error) => eprintln!("matching service connect failed: {error}"),
        }
        tokio::time::sleep(reconnect_delay).await;
    }
}

fn env_or(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn parse_env<T>(name: &str, default: T) -> Result<T, String>
where
    T: std::str::FromStr + ToString,
{
    env::var(name)
        .unwrap_or_else(|_| default.to_string())
        .parse()
        .map_err(|_| format!("invalid {name}"))
}
