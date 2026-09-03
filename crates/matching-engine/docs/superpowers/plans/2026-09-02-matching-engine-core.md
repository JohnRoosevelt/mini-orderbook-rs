# matching-engine-rs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a single-instrument, single-threaded Rust matching engine whose ordered command journal can be replayed deterministically.

**Architecture:** A standalone `matching-engine-rs` crate depends on `../mini-orderbook-rs`. Its protocol layer models sequenced commands and events; its engine owns an `OrderBook`, accepts only the next sequence number, and appends emitted events to a journal. Replay uses a fresh engine and the original commands.

**Tech Stack:** Rust 2021, local `mini-orderbook` path dependency, Rust standard library test framework.

**Spec:** `docs/superpowers/specs/2026-09-02-matching-engine-design.md`

## Global Constraints

- One instrument and one synchronous thread only; no Tokio, NATS, networking, or persistence service.
- A rejected sequence must not mutate the book, next expected sequence, or event journal.
- All tests must be deterministic and use public APIs.
- Every task ends with `cargo fmt --check`, `cargo test --all-targets`, and `cargo clippy --all-targets -- -D warnings`.

---

### Task 1: Create the crate and protocol contract

**Files:**
- Create: `matching-engine-rs/Cargo.toml`
- Create: `matching-engine-rs/src/lib.rs`
- Create: `matching-engine-rs/src/protocol.rs`
- Create: `matching-engine-rs/tests/protocol_tests.rs`

**Interfaces:**
- Produces: `Command::{Submit(Order), Cancel { client_order_id: u64 }}`.
- Produces: `SequencedCommand { sequence: u64, command: Command }`.
- Produces: `Event::{Accepted, Rejected, Trade, Canceled, CancelRejected}` and `SequencedEvent`.

- [ ] **Step 1: Write the failing protocol test**

```rust
use matching_engine::{Command, Event, SequencedCommand};
use mini_orderbook::{Order, Side};

#[test]
fn command_and_event_keep_the_trigger_sequence() {
    let command = SequencedCommand::submit(7, sample_limit_order(41, Side::Buy));
    assert_eq!(command.sequence, 7);
    assert!(matches!(command.command, Command::Submit(_)));
    assert_eq!(Event::accepted(41).order_id(), 41);
}
```

- [ ] **Step 2: Verify red**

Run: `cargo test --test protocol_tests`

Expected: compilation fails because `matching_engine` and the protocol types do not exist.

- [ ] **Step 3: Implement the minimal public protocol**

```rust
pub enum Command { Submit(Order), Cancel { client_order_id: u64 } }
pub struct SequencedCommand { pub sequence: u64, pub command: Command }
pub enum Event { Accepted { order_id: u64 }, Rejected { order_id: u64, reason: String }, Trade(Fill), Canceled { order_id: u64 }, CancelRejected { order_id: u64 } }
pub struct SequencedEvent { pub sequence: u64, pub event: Event }
```

- [ ] **Step 4: Verify green and commit**

Run: `cargo fmt --check && cargo test --all-targets && cargo clippy --all-targets -- -D warnings`

Commit: `feat: add matching engine protocol`

### Task 2: Implement ordered engine processing

**Files:**
- Create: `matching-engine-rs/src/engine.rs`
- Modify: `matching-engine-rs/src/lib.rs`
- Create: `matching-engine-rs/tests/engine_tests.rs`

**Interfaces:**
- Consumes: `Engine::new(instrument_id: String)`, `Engine::process(SequencedCommand) -> Result<Vec<SequencedEvent>, EngineError>`.
- Produces: `EngineError::SequenceMismatch { expected: u64, received: u64 }`, `Engine::next_sequence()`, `Engine::best_bid()`, and `Engine::best_ask()`.

- [ ] **Step 1: Write failing sequence test**

```rust
#[test]
fn sequence_gap_is_rejected_without_changing_engine_state() {
    let mut engine = Engine::new("BTCUSDT");
    engine.process(submit(1, 100, 10)).unwrap();
    let before = engine.best_bid();
    assert!(matches!(engine.process(submit(3, 99, 5)), Err(EngineError::SequenceMismatch { expected: 2, received: 3 })));
    assert_eq!(engine.best_bid(), before);
    assert_eq!(engine.next_sequence(), 2);
}
```

- [ ] **Step 2: Verify red**

Run: `cargo test --test engine_tests sequence_gap_is_rejected_without_changing_engine_state`

Expected: fail because `Engine` and `EngineError` do not exist.

- [ ] **Step 3: Implement minimal engine**

`Engine` begins at expected sequence `1`. For a valid `Submit`, call `OrderBook::submit`, map fills to `Event::Trade`, then emit `Rejected` or `Accepted`; for a valid `Cancel`, emit `Canceled` or `CancelRejected`. Append only valid-command events to the journal and increment expected sequence afterward.

- [ ] **Step 4: Add happy-path submit/cancel test, verify and commit**

Run: `cargo fmt --check && cargo test --all-targets && cargo clippy --all-targets -- -D warnings`

Commit: `feat: process sequenced matching commands`

### Task 3: Implement deterministic replay

**Files:**
- Modify: `matching-engine-rs/src/engine.rs`
- Create: `matching-engine-rs/tests/replay_tests.rs`

**Interfaces:**
- Produces: `Engine::replay(instrument_id: String, commands: impl IntoIterator<Item = SequencedCommand>) -> Result<Engine, EngineError>`.
- Produces: `Engine::journal() -> &[SequencedEvent]` and `Engine::commands() -> &[SequencedCommand]`.

- [ ] **Step 1: Write failing replay test**

```rust
#[test]
fn replay_produces_identical_events_and_final_top_of_book() {
    let mut original = Engine::new("BTCUSDT");
    for command in scenario() { original.process(command).unwrap(); }
    let replayed = Engine::replay("BTCUSDT", original.commands().iter().cloned()).unwrap();
    assert_eq!(replayed.journal(), original.journal());
    assert_eq!(replayed.best_bid(), original.best_bid());
    assert_eq!(replayed.best_ask(), original.best_ask());
}
```

- [ ] **Step 2: Verify red**

Run: `cargo test --test replay_tests replay_produces_identical_events_and_final_top_of_book`

Expected: fail because journal access and replay do not exist.

- [ ] **Step 3: Implement journal capture and replay**

Store each successfully sequence-validated command before emitting events. `replay` creates a new engine and calls `process` for every command; the first invalid sequence returns the original `EngineError`.

- [ ] **Step 4: Verify and commit**

Run: `cargo fmt --check && cargo test --all-targets && cargo clippy --all-targets -- -D warnings`

Commit: `feat: add deterministic command replay`
