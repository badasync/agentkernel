# Project State

**Last updated:** 2027-01-02\
**Official repository:** `https://github.com/badasync/agentkernel`  
**Original baseline on `main`:** `24cd91f06e264972c5d14c0b9f4b3d1a6c192f58` (sanitized from local `11f559e` before initial push; 12 `/home/<user>/Desktop/agentkernel` path lines replaced with `<WORKSPACE>` in 5 saved verification logs)\
**Latest verified milestone:** Mission 02 — Durable Execution Engine

## Milestones

| Milestone | Status | Notes |
|---|---|---|
| Mission 01 — Flight Recorder Foundation | `VERIFIED` | [Seven gates closed](../reports/MISSION-01-REPORT.md#final-verification) at the Mission 01 closeout |
| Mission 02 — Durable Execution Engine | `VERIFIED` | [13 of 13 tasks](TASK-GRAPH.md) for deterministic local mock workflows |
| Mission 03 — Agent Intelligence Layer | `IN PROGRESS` | [1 of 14 tasks](TASK-GRAPH.md) on architecture merge. Provider and policy contracts are next. |

The original seven-task baseline at `5f025b5` passed 69 tests locally on stable Rust. The [integrated implementation](../reports/MISSION-02-VERIFICATION.md) passed 98 tests each on stable and Rust 1.90.0 locally, all eight required hosted checks and a non-publication release dry run.

## Crates (v0.1.0, unreleased)

- `ak-core` — typed IDs, v1 `RunProjection` reducer, v2 execution projection and snapshot validation, `EventStore` trait
- `ak-store` — `RedbEventStore` (`redb = 5.0.1`), integrity-on-open, paginated reads, bounded blocking worker, durable FIFO queue, atomic claims, fenced action attempts, checkpoints, retries, reconciliation and cancellation
- `ak-runtime` — `FlightRecorder`, `MockRun`, `SecretRedactor`, pure `replay_events` and the local mock worker
- `ak-cli` — `agent-kernel` binary with flight recorder and [durable commands](../../crates/ak-cli/README.md)

## Open Governance / Security Constraints

- Do **not** publish crates.io packages or GitHub Releases without separate owner authorization.
- [Owner naming decision](https://github.com/badasync/agentkernel/issues/6#issuecomment-8239623612) preserves Agent Kernel, the `agent-kernel` binary and internal crate names. Intended packages are `agentkernel-core`, `agentkernel-store`, `agentkernel-runtime` and `agentkernel-cli`. Verify availability before adopting `agentkernel-client`.
- Follow the [manual merge gate](MERGE-POLICY.md) for shared-account AI reviews. The Mission 02 exception covers only administrative and release readiness delays. Security, correctness, CI and review remain mandatory.
