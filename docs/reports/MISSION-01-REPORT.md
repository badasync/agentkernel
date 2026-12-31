# Mission 01 Report — Flight Recorder and Deterministic Recorded Replay

**Status:** `VERIFIED`
**Date:** 2026-12-31  
**Workspace Version:** `0.1.0` (unreleased)  
**Edition / MSRV:** Rust `2024` / `1.90`  
**License:** `MIT OR Apache-2.0`

## Executive Summary

Mission 01 delivers the local-first, single-user flight-recorder vertical slice for **Agent Kernel**: a four-crate Rust workspace (`ak-core`, `ak-store`, `ak-runtime`, `ak-cli` producing the `agent-kernel` binary) that records a deterministic mock agent trace into an embedded transactional `redb` database, redacts registered secrets prior to hashing and persistence, validates event integrity and lifecycle invariants on every write and read, exports validated JSONL without overwriting existing files, and replays completed histories offline without providers, tools, network access, clocks, or randomness.

## Final verification

The owner [accepted](https://github.com/badasync/agentkernel/issues/1#issuecomment-8239624516) the
[independent AI review](https://github.com/badasync/agentkernel/issues/1#issuecomment-8239408430)
of `28f87bf` under the [review policy](../engineering/REVIEW-POLICY.md). No separate
human GitHub approval was recorded. Three low-priority scaling observations covered
full-history validation, JSONL buffering and secret scanning.

[Release verification](https://github.com/badasync/agentkernel/actions/runs/53044900830)
at `ecf79eb` passed all eight checks, including the dependency audit and stable/MSRV
tests on Linux, macOS 15 and Windows. Local verification passed 37 tests on each
toolchain, formatting, Clippy, release build, deny and audit. The [dry-run evidence](https://github.com/badasync/agentkernel/issues/8#issuecomment-8266625147)
covers three x86_64 binaries, three CycloneDX 1.5 SBOMs and six verified SHA-256
digests. Tag checks received static review only. Attestation was skipped.
All seven [Mission 01 gates](https://github.com/badasync/agentkernel/milestone/1) are closed.
Publication remains unauthorized.

## Delivered Scope

| Crate | Source Files | Test Files | Summary |
|---|---|---|---|
| `ak-core` | `lib.rs`, `error.rs`, `id.rs`, `event.rs`, `state.rs`, `store.rs` | `tests/lifecycle.rs` (14 tests) | Typed UUID newtypes, schema-v1 `EventEnvelope`, 11 `EventType`/`EventPayload` variants, SHA-256 payload digest, pure `RunProjection` lifecycle reducer, synchronous `EventStore` trait. |
| `ak-store` | `lib.rs` | `tests/store.rs` (11 tests) | `RedbEventStore` using `redb = 5.0.1`, `Durability::Immediate`, page integrity-on-open, read-only handle, schema v1 check, canonical lowercase hyphenated UUID enforcement, global `EVENT_IDS` uniqueness, run-head parity, bidirectional index verification, Unix `0700`/`0600` creation permissions. |
| `ak-runtime` | `lib.rs`, `redaction.rs` | `tests/recording.rs` (8 tests) | `FlightRecorder<S>`, `MockRun::demo()`, `SecretRedactor` (exact-value recursive leftmost-longest key/value redaction with collision rejection), `Inspection`, `RunSummary`, JSONL export, and pure `replay_events`. |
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

The [owner decision](https://github.com/badasync/agentkernel/issues/6#issuecomment-8239623612) preserves internal names and the CLI binary. See [project state](../engineering/PROJECT-STATE.md) for intended public names. No packages were reserved or published.

## Handover Artifacts

- Verification evidence & test catalog: [MISSION-01-VERIFICATION.md](MISSION-01-VERIFICATION.md)
- Security & architecture review: [MISSION-01-SECURITY-REVIEW.md](MISSION-01-SECURITY-REVIEW.md)
- Mission 02 proposal: [MISSION-02-PROPOSAL.md](MISSION-02-PROPOSAL.md)
- Recovery/progress tracker: [MISSION-01-PROGRESS.md](MISSION-01-PROGRESS.md)
- Saved evidence artifacts: `docs/reports/evidence/`
