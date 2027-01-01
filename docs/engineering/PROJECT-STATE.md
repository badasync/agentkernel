# Project State

**Last updated:** 2027-01-01\
**Official repository:** `https://github.com/badasync/agentkernel`  
**Original baseline on `main`:** `24cd91f06e264972c5d14c0b9f4b3d1a6c192f58` (sanitized from local `11f559e` before initial push; 12 `/home/<user>/Desktop/agentkernel` path lines replaced with `<WORKSPACE>` in 5 saved verification logs)\
**Active milestone:** Mission 02 — Durable Execution Engine

## Milestones

| Milestone | Status | Notes |
|---|---|---|
| Mission 01 — Flight Recorder Foundation | `VERIFIED` | [Seven gates closed](../reports/MISSION-01-REPORT.md#final-verification) at the Mission 01 closeout |
| Mission 02 — Durable Execution Engine | `IN PROGRESS` | 5 of 13 tasks merged through `470e600`, including FIFO tasks (#38) and checkpoints (#39). Worker fencing (#16) comes next. See [TASK-GRAPH.md](TASK-GRAPH.md) |

At `470e600`, `cargo test --workspace --locked` passed 63 tests locally on each of stable Rust and Rust 1.90.0. This baseline covers the five merged tasks. Mission 02 acceptance still requires the remaining implementation, independent review and cross-platform CI.

## Crates (v0.1.0, unreleased)

- `ak-core` — typed IDs, v1 `RunProjection` reducer, v2 execution projection and snapshot validation, `EventStore` trait
- `ak-store` — `RedbEventStore` (`redb = 5.0.1`), integrity-on-open, paginated reads, bounded blocking worker, durable FIFO queue, atomic first claims and checkpoint storage
- `ak-runtime` — `FlightRecorder`, `MockRun`, `SecretRedactor`, pure `replay_events`
- `ak-cli` — `agent-kernel` binary (`demo`, `list`, `inspect`, `replay`, `export`)

## Open Governance / Security Constraints

- Do **not** publish crates.io packages or GitHub Releases without separate owner authorization.
- [Owner naming decision](https://github.com/badasync/agentkernel/issues/6#issuecomment-8239623612) preserves Agent Kernel, the `agent-kernel` binary and internal crate names. Intended packages are `agentkernel-core`, `agentkernel-store`, `agentkernel-runtime` and `agentkernel-cli`. Verify availability before adopting `agentkernel-client`.
- Follow the [manual merge gate](MERGE-POLICY.md) for shared-account AI reviews. The Mission 02 exception covers only administrative and release readiness delays. Security, correctness, CI and review remain mandatory.
