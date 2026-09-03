use std::{env, process};

use matching_engine::{run_load, LoadConfig};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = env::args().skip(1);
    let command_count = parse_arg(args.next(), "command_count");
    let capacity = parse_arg(args.next(), "capacity");
    if args.next().is_some() {
        usage();
    }

    match run_load(LoadConfig {
        command_count,
        capacity,
    })
    .await
    {
        Ok(result) => {
            println!("commands_received={}", result.received);
            println!("elapsed_ms={:.3}", result.elapsed.as_secs_f64() * 1_000.0);
            println!("commands_per_second={:.0}", result.commands_per_second());
            println!("submitted={}", result.metrics.submitted);
            println!("backpressure={}", result.metrics.backpressure);
            println!("processed={}", result.metrics.processed);
            println!("engine_errors={}", result.metrics.engine_errors);
            println!("events={}", result.metrics.events);
            println!(
                "latency_p50_us={:.3}",
                result.latency.p50.as_secs_f64() * 1_000_000.0
            );
            println!(
                "latency_p99_us={:.3}",
                result.latency.p99.as_secs_f64() * 1_000_000.0
            );
            println!(
                "latency_max_us={:.3}",
                result.latency.max.as_secs_f64() * 1_000_000.0
            );
        }
        Err(error) => {
            eprintln!("load failed: {error:?}");
            process::exit(1);
        }
    }
}

fn parse_arg<T: std::str::FromStr>(value: Option<String>, name: &str) -> T {
    value
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| {
            eprintln!("invalid or missing {name}");
            usage();
        })
}

fn usage() -> ! {
    eprintln!("usage: cargo run --release --bin runner-load -- <command_count> <capacity>");
    process::exit(2);
}
