# Rust Project Consolidation Design

## Goal

Keep exactly two projects at the workspace root: `mini-orderbook-rs` as the
single Rust project and `mktdata-pipeline` as the Python project.

## Layout

`mini-orderbook-rs` becomes a Cargo workspace and retains its existing GitHub
remote. Its root package remains `mini-orderbook`. The matching engine moves,
unchanged in public API, to `crates/matching-engine`, whose dependency is
`mini-orderbook = { path = "../.." }`.

Risk control is a module in the internal matching-engine package at
`crates/matching-engine/src/risk/`.
It is not a third crate or repository. It owns deterministic pre-trade rules
and will later feed approved commands to the existing engine/NATS boundary.

## Migration Safety

The matching engine's source, tests, docs, NATS test binary, and local tools
are migrated before the old directory is removed. The combined workspace must
pass the order-book tests/bench compilation and all matching-engine tests
before deletion of the old root directory.

The temporary `risk-control` repository contains only design documents. Its
content is represented by this document and it is removed during migration.
