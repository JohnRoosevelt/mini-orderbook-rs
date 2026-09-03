# Tokio Runner Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Provide an async, bounded command submission boundary around the synchronous matching engine.

**Architecture:** `EngineRunner::spawn` creates a bounded Tokio `mpsc` queue and one worker task that exclusively owns `Engine`. Each queued request carries a one-shot response sender, preserving a result per accepted command without changing `Engine`.

**Tech Stack:** Rust 2021, Tokio (`sync`, `rt`, `macros`), existing `matching-engine` and `mini-orderbook` APIs.

**Spec:** `docs/superpowers/specs/2026-09-02-tokio-runner-design.md`

## Global Constraints

- `Engine` remains synchronous and is never protected by a mutex.
- The worker is the only mutable owner of `Engine`.
- Queue-full and queue-closed requests must not be accepted or reordered.
- Use a bounded channel; tests use capacity `1` for the backpressure case and `1024` for the normal case.

---

### Task 1: Add the single-worker Tokio runner

**Files:**
- Modify: `Cargo.toml`
- Create: `src/runtime.rs`
- Modify: `src/lib.rs`
- Create: `tests/runtime_tests.rs`

**Interfaces:**
- Produces: `EngineRunner::spawn(engine: Engine, capacity: usize) -> Result<(EngineHandle, JoinHandle<Engine>), RunnerConfigError>`; zero capacity is rejected as a configuration error.
- Produces: `EngineHandle::try_submit(command: SequencedCommand) -> Result<oneshot::Receiver<Result<Vec<SequencedEvent>, EngineError>>, SubmitError>`.
- Produces: `SubmitError::{Backpressure, Closed}`.

- [ ] **Step 1: Write the failing async order-preservation test**

```rust
#[tokio::test]
async fn worker_returns_engine_results_in_submission_order() {
    let (handle, worker) = EngineRunner::spawn(Engine::new("BTCUSDT"), 1024);
    let first = handle.try_submit(submit(1, Side::Sell, 100, 10)).unwrap();
    let second = handle.try_submit(submit(2, Side::Buy, 100, 10)).unwrap();
    assert!(matches!(first.await.unwrap().unwrap()[0].event, Event::Accepted { .. }));
    assert!(matches!(second.await.unwrap().unwrap()[0].event, Event::Trade(_)));
    drop(handle);
    assert_eq!(worker.await.unwrap().next_sequence(), 3);
}
```

- [ ] **Step 2: Verify red**

Run: `cargo test --test runtime_tests worker_returns_engine_results_in_submission_order`

Expected: fails because Tokio and runner types do not exist.

- [ ] **Step 3: Implement the minimal runner**

Add Tokio with `sync`, `rt`, and `macros` features. Define a private request struct containing `SequencedCommand` and a one-shot reply sender. The worker loops over `receiver.recv().await`, calls `engine.process`, sends its result, then returns `engine` when the receiver closes.

- [ ] **Step 4: Add backpressure and close tests; verify and commit**

Run: `cargo fmt --check && cargo test --all-targets && cargo clippy --all-targets -- -D warnings`

Commit: `feat: add bounded tokio engine runner`
