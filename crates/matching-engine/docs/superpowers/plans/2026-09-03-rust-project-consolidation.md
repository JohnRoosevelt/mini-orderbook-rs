# Rust Project Consolidation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Merge all Rust code into `mini-orderbook-rs` while preserving the order-book package, remote, and local changes.

**Architecture:** Cargo workspace root is `mini-orderbook-rs`; matching-engine
lives in `crates/matching-engine`; risk control is an internal matching-engine module.

**Tech Stack:** Rust 2021, Cargo workspace, Tokio, async-nats.

**Spec:** `docs/superpowers/specs/2026-09-03-rust-project-consolidation.md`

## Global Constraints

- Root directory contains only `matching-engine-rs` and `mktdata-pipeline` after verification.
- No uncommitted order-book change is discarded.
- `cargo test --workspace --all-targets` and `cargo clippy --workspace --all-targets -- -D warnings` must pass before old directories are removed.

---

### Task 1: Move the order-book crate

**Files:**
- Create: `crates/mini-orderbook/` from every tracked and untracked source/test/benchmark file in `../mini-orderbook-rs/`
- Modify: root `Cargo.toml`

- [ ] Copy the full order-book package including its current local changes into the workspace crate path.
- [ ] Change the matching-engine dependency to the internal crate path and declare workspace members.
- [ ] Run `cargo test --workspace --all-targets` and commit the integrated crate.

### Task 2: Remove duplicate roots

**Files:**
- Delete: `../mini-orderbook-rs/`, `../risk-control/`

- [ ] Confirm the workspace tests and formatter pass from the consolidated root.
- [ ] Remove only the validated duplicate directories.
- [ ] Confirm the parent directory has only the two requested project roots and commit the migration.

### Task 3: Add internal risk package

**Files:**
- Create: `src/risk/mod.rs`, `src/risk/engine.rs`, `tests/risk_tests.rs`
- Modify: `src/lib.rs`

- [ ] Write failing deterministic risk-rule tests.
- [ ] Implement the internal module using integer ticks and stale-quote/notional checks.
- [ ] Run the workspace test and Clippy commands, then commit.
