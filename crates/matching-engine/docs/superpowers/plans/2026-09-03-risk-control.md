# Risk Control Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build an internal matching-engine Rust risk package that forwards only accepted matching commands.

**Architecture:** `src/risk/` contains a pure `RiskEngine` that owns latest quote state and deterministic decisions. A Tokio NATS adapter in the same matching-engine crate translates JSON messages into the pure engine and publishes risk decisions plus accepted matching commands.

**Tech Stack:** Rust 2021, Tokio, async-nats, serde, serde_json, mini-orderbook types.

**Spec:** `docs/superpowers/specs/2026-09-03-risk-control-design.md`

## Global Constraints

- Prices and quantities remain integer values; no `f32` or `f64` appears in the wire contract.
- A rejected request is never published to `exec.commands.<symbol>`.
- Cancels bypass quote and notional checks.
- Tests precede production behavior and native NATS integration cleans up its server process.

---

### Task 1: Deterministic internal risk engine

**Files:**
- Create: `src/risk/mod.rs`, `src/risk/engine.rs`, `tests/risk_tests.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Produces `RiskEngine::on_quote`, `RiskEngine::evaluate`, `RiskDecision`.

- [ ] Write failing tests for a valid limit order, an over-limit order, a stale quote market order, and a cancel.
- [ ] Run `cargo test -p matching-engine --test risk_tests` and observe missing risk symbols.
- [ ] Implement integer-only quote storage, notional checks, and cancel forwarding.
- [ ] Run `cargo test -p matching-engine --test risk_tests` and commit `feat: add deterministic risk engine`.

### Task 2: NATS wire adapter

**Files:**
- Create: `src/risk/nats.rs`, `tests/risk_nats_integration_tests.rs`
- Modify: `src/risk/mod.rs`, `src/lib.rs`

**Interfaces:**
- Consumes `RiskEngine` and JSON quote/request envelopes.
- Produces `RiskAdapter::run(client, engine, subjects)` and risk/execution subjects from the spec.

- [ ] Write an integration test that publishes one quote, an accepted order, and an over-limit order.
- [ ] Run `cargo test -p matching-engine --test risk_nats_integration_tests` and observe missing adapter symbols.
- [ ] Implement decode, decision publication, and accepted-command forwarding.
- [ ] Run the integration test and commit `feat: add nats risk adapter`.

### Task 3: End-to-end verification

**Files:**
- Modify: `README.md`, `tests/risk_nats_integration_tests.rs`

**Interfaces:**
- Verifies `market.quotes` → `risk.orders` → `risk.events` and `exec.commands`.

- [ ] Add assertions that rejection has no execution message and that metrics count decisions.
- [ ] Run `cargo fmt --all --check && cargo test --workspace --all-targets && cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] Document local run commands and commit `test: verify risk control end to end`.
