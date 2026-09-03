# NATS Adapter Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Bridge NATS JSON pub/sub commands to the bounded Tokio engine runner and publish resulting events.

**Architecture:** Serde models the wire protocol while `NatsAdapter` owns only subscription, JSON conversion and publication. It delegates ordering and processing to `EngineHandle`.

**Tech Stack:** Rust 2021, `async-nats`, Tokio, `serde`, `serde_json`.

**Spec:** `docs/superpowers/specs/2026-09-03-nats-adapter-design.md`

## Global Constraints

- JSON values for price, quantity and sequence are integer tick counts.
- Input subject and output subject are distinct and instrument-scoped.
- Decode/backpressure/runner errors publish AdapterError; they never enter Engine.
- Core NATS only: no JetStream behavior in this phase.

---

### Task 1: Create JSON protocol and adapter

**Files:**
- Modify: `Cargo.toml`
- Create: `src/nats.rs`
- Modify: `src/lib.rs`
- Create: `tests/nats_codec_tests.rs`

**Interfaces:**
- Produces: `NatsSubjects::for_instrument(&str)`.
- Produces: `NatsAdapter::run(async_nats::Client, EngineHandle, NatsSubjects, NatsAdapterMetrics)`.
- Produces: public JSON envelopes `CommandEnvelope`, `EventEnvelope`, `AdapterError`.

- [ ] **Step 1: Write failing JSON round-trip tests**

Test a limit Submit envelope and a Trade event envelope with `serde_json::to_slice` then `from_slice`; assert exact equality. Test malformed JSON returns an error before any Engine call.

- [ ] **Step 2: Verify red**

Run: `cargo test --test nats_codec_tests`

Expected: protocol types and serde dependencies do not exist.

- [ ] **Step 3: Implement codec and adapter**

Use `async_nats::Client::subscribe`, `next().await`, `serde_json::from_slice`, `EngineHandle::try_submit`, and `client.publish`. Publish one output message per `SequencedEvent`; publish `AdapterError` on all adapter-side failures.

- [ ] **Step 4: Verify and commit**

Run: `cargo fmt --check && cargo test --all-targets && cargo clippy --all-targets -- -D warnings`

Commit: `feat: add nats pubsub adapter`
