# Mission 01 Report — Flight Recorder and Deterministic Recorded Replay

**Status:** `CONDITIONALLY VERIFIED`  
**Date:** 2026-12-31  
**Workspace Version:** `0.1.0` (unreleased)  
**Edition / MSRV:** Rust `2024` / `1.90`  
**License:** `MIT OR Apache-2.0`

## Executive Summary

Mission 01 delivers the local-first, single-user flight-recorder vertical slice for **Agent Kernel**: a four-crate Rust workspace (`ak-core`, `ak-store`, `ak-runtime`, `ak-cli` producing the `agent-kernel` binary) that records a deterministic mock agent trace into an embedded transactional `redb` database, redacts registered secrets prior to hashing and persistence, validates event integrity and lifecycle invariants on every write and read, exports validated JSONL without overwriting existing files, and replays completed histories offline without providers, tools, network access, clocks, or randomness.

Every local functional and technical check passes (31/31 tests on both stable Rust `1.92.0` and declared MSRV `1.90.0`, formatting, Clippy `-D warnings`, release build, `cargo-deny`, and multi-process CLI demo). Mission 01 is classified as **`CONDITIONALLY VERIFIED`** rather than `VERIFIED` because:

1. **Final comprehensive independent-review gate** remains **blocked by provider rate limits** (prior targeted review passes completed, including canonical-UUID index validation; a same-session internal review was performed during Phase A closeout and does not replace independent review).
2. **`cargo audit`:** Not installed locally; subsequently passed live on GitHub Actions (`cargo-audit 0.23.0 --deny warnings`, run `52864534123` on `main` commit `24cd91f`).
3. **Cross-platform CI:** Linux (`ubuntu-24.04`) and Windows (`windows-2022`) passed on both stable and MSRV `1.90.0` on GitHub Actions (`52864534123`). `macos-14` jobs were cancelled because GitHub Actions no longer supports `'macos-14-arm64-us-default'` (tracked in issue `#3` for migration to `macos-15`). `release-verify.yml` has not yet executed.

## Delivered Scope

| Crate | Source Files | Test Files | Summary |
|---|---|---|---|
| `ak-core` | `lib.rs`, `error.rs`, `id.rs`, `event.rs`, `state.rs`, `store.rs` | `tests/lifecycle.rs` (11 tests) | Typed UUID newtypes, schema-v1 `EventEnvelope`, 11 `EventType`/`EventPayload` variants, SHA-256 payload digest, pure `RunProjection` lifecycle reducer, synchronous `EventStore` trait. |
| `ak-store` | `lib.rs` | `tests/store.rs` (10 tests) | `RedbEventStore` using `redb = 5.0.1`, `Durability::Immediate`, page integrity-on-open, read-only handle, schema v1 check, canonical lowercase hyphenated UUID enforcement, global `EVENT_IDS` uniqueness, run-head parity, bidirectional index verification, Unix `0700`/`0600` creation permissions. |
| `ak-runtime` | `lib.rs`, `redaction.rs` | `tests/recording.rs` (6 tests) | `FlightRecorder<S>`, `MockRun::demo()`, `SecretRedactor` (exact-value recursive leftmost-longest key/value redaction with collision rejection), `Inspection`, `RunSummary`, JSONL export, and pure `replay_events`. |
| `ak-cli` | `main.rs`, `output_tests.rs` (1 test) | `tests/cli.rs` (3 tests) | `agent-kernel` binary with `demo`, `list`, `inspect`, `replay`, `export`; `--db`, `--json`, atomic `persist_noclobber` file export, platform data dir defaults, fallible stdout/stderr writes, plain `tracing-subscriber` logging to stderr. |

All four first-party crates enforce `#![forbid(unsafe_code)]`. No Python, JavaScript, Node.js, native database server, OpenSSL, or cloud credential is required.

## Out of Scope (Explicitly Deferred)

Live LLM providers (including Kimi), external tool execution, unrestricted shell commands, task scheduling, real serialized checkpoints, crash recovery/resume, retry budgets, cancellation controllers, policy/approval engines, OS sandboxing, Rust SDK, MCP, TUI, and distributed execution are **not** implemented in Mission 01. `CheckpointSaved` is a recorded marker only.

## Key Engineering Decisions

Architecture Decision Records are maintained in:

- [ADR 0001: Four-crate M1 workspace](../adr/0001-workspace-and-runtime.md)
- [ADR 0002: Versioned events and pure recorded replay](../adr/0002-event-schema-and-replay.md)
- [ADR 0003: redb transactional event store](../adr/0003-redb-storage.md)
- [ADR 0004: Redaction and export boundary](../adr/0004-redaction-and-export.md)

Detailed architecture diagrams reflecting the implemented code live in [docs/architecture.md](../architecture.md).

## crates.io and Repository Naming Verification (Phase A, 2026-12-31)

Read-only HTTP checks against crates.io and GitHub confirmed:

| Endpoint | HTTP Status | Finding |
|---|---|---|
| `https://crates.io/api/v1/crates/agent-kernel` | `200` | **Occupied** by `agent-kernel v0.1.0` ("Minimal Agent orchestration kernel for multi-agent discussion", repository `https://github.com/creeper-scr/agent-kernel`, updated `2026-02-25`, 34 downloads). |
| `https://crates.io/api/v1/crates/ak-core` | `404` | Unallocated at check time (not reserved). |
| `https://crates.io/api/v1/crates/ak-store` | `404` | Unallocated at check time (not reserved). |
| `https://crates.io/api/v1/crates/ak-runtime` | `404` | Unallocated at check time (not reserved). |
| `https://crates.io/api/v1/crates/ak-cli` | `404` | Unallocated at check time (not reserved). |
| `https://github.com/agent-kernel/agent-kernel` | `404` | Unallocated at check time (not reserved). |

**Brand decision:** Preserve **Agent Kernel** as the project brand and `agent-kernel` as the workspace binary name (installed by `ak-cli` or a future chosen crates.io umbrella name). Confirm crate and GitHub org availability again immediately before any public publication; nothing has been published or pushed.

## Handover Artifacts

- Verification evidence & test catalog: [MISSION-01-VERIFICATION.md](MISSION-01-VERIFICATION.md)
- Security & architecture review: [MISSION-01-SECURITY-REVIEW.md](MISSION-01-SECURITY-REVIEW.md)
- Mission 02 proposal: [MISSION-02-PROPOSAL.md](MISSION-02-PROPOSAL.md)
- Recovery/progress tracker: [MISSION-01-PROGRESS.md](MISSION-01-PROGRESS.md)
- Saved evidence artifacts: `docs/reports/evidence/`
