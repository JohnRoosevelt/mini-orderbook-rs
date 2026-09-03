# Matching Service Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a resilient single-instrument process that consumes risk-approved NATS commands and publishes matching events.

**Architecture:** A `matching-service` binary creates exactly one `EngineRunner` and retries `NatsAdapter::run` against NATS with that same runner. Existing instrument-scoped subjects and JSON codecs remain unchanged, so risk output is directly consumable by matching.

**Tech Stack:** Rust 2021, Tokio, async-nats, existing `matching-engine` runner and NATS adapter.

**Spec:** `docs/superpowers/specs/2026-09-03-matching-service-design.md`

## Global Constraints

- Use `exec.commands.<instrument>` and `exec.events.<instrument>` via `NatsSubjects::for_instrument`.
- Default `ENGINE_INSTRUMENT=BTCUSDT`, `ENGINE_QUEUE_CAPACITY=1024`, and `ENGINE_RECONNECT_DELAY_MS=1000`.
- Preserve one `EngineRunner` across NATS reconnects.
- Use Core NATS only; do not add JetStream, persistence, or HTTP dependencies.
- Keep the current JSON wire envelope types unchanged.

---

### Task 1: Add a process-level matching service regression test

**Files:**
- Create: `crates/matching-engine/tests/matching_service_tests.rs`

**Interfaces:**
- Consumes: binary path `env!("CARGO_BIN_EXE_matching-service")`, `NatsSubjects`, `CommandEnvelope`, `WireCommand`, and `WireOrder`.
- Produces: a regression test proving the service reconnects and publishes an `EventEnvelope`.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn matching_service_reconnects_and_publishes_events() {
    let mut service = Command::new(env!("CARGO_BIN_EXE_matching-service"))
        .env("NATS_URL", "nats://127.0.0.1:4228")
        .env("ENGINE_RECONNECT_DELAY_MS", "25")
        .spawn()
        .unwrap();
    // Start NATS after the service, publish WireOrder::limit_buy, and
    // assert exec.events.BTCUSDT receives EventEnvelope with sequence 1.
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p matching-engine --test matching_service_tests`

Expected: FAIL because `matching-service` binary does not exist.

### Task 2: Implement the resilient matching service binary

**Files:**
- Create: `crates/matching-engine/src/bin/matching-service.rs`
- Test: `crates/matching-engine/tests/matching_service_tests.rs`

**Interfaces:**
- Consumes: `NATS_URL`, `ENGINE_INSTRUMENT`, `ENGINE_QUEUE_CAPACITY`, and `ENGINE_RECONNECT_DELAY_MS` environment variables.
- Produces: a process that creates `EngineRunner::spawn(Engine::new(&instrument), capacity)` once and repeatedly awaits `NatsAdapter::run` with the same `EngineHandle` and `NatsAdapterMetrics`.

- [ ] **Step 1: Implement only the binary needed by the test**

```rust
let (handle, _worker) = EngineRunner::spawn(Engine::new(&instrument), capacity)?;
let metrics = NatsAdapterMetrics::default();
loop {
    match async_nats::connect(nats_url.clone()).await {
        Ok(client) => {
            let _ = NatsAdapter::run(client, handle.clone(), subjects.clone(), metrics.clone()).await;
        }
        Err(error) => eprintln!("matching service connect failed: {error}"),
    }
    tokio::time::sleep(reconnect_delay).await;
}
```

- [ ] **Step 2: Run the process-level test to verify it passes**

Run: `cargo test -p matching-engine --test matching_service_tests`

Expected: PASS; the service reconnects after NATS starts and publishes the sequence-1 matching event.

- [ ] **Step 3: Run complete verification and commit**

Run: `cargo fmt --all --check && cargo test --workspace --all-targets && cargo clippy --workspace --all-targets -- -D warnings`

Commit command: `git commit -m 'feat: add resilient matching service'`
