use std::env;

use matching_engine::{RiskAdapter, RiskConfig, RiskEngine, RiskSubjects};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let instrument = env_or("RISK_INSTRUMENT", "BTCUSDT");
    let nats_url = env_or("NATS_URL", "nats://127.0.0.1:4222");
    let config = RiskConfig {
        price_scale: parse_env("RISK_PRICE_SCALE", 4_u32)?,
        max_quote_age_ns: parse_env("RISK_MAX_QUOTE_AGE_NS", 1_000_000_000_u64)?,
        max_notional_ticks: parse_env("RISK_MAX_NOTIONAL_TICKS", 1_000_000_u64)?,
    };
    let client = async_nats::connect(nats_url).await?;
    RiskAdapter::run(
        client,
        RiskEngine::new(config),
        RiskSubjects::for_instrument(&instrument),
    )
    .await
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
