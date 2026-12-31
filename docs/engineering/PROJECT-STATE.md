# Project State

**Last updated:** 2026-12-31  
**Official repository:** `https://github.com/badasync/agentkernel`  
**Baseline commit on `main`:** `24cd91f06e264972c5d14c0b9f4b3d1a6c192f58` (sanitized from local `11f559e` before initial push; 12 `/home/<user>/Desktop/agentkernel` path lines replaced with `<WORKSPACE>` in 5 saved verification logs)  
**Active milestone:** Mission 01 — Flight Recorder Foundation (`CONDITIONALLY VERIFIED`)  
**Next milestone:** Mission 02 — Durable Execution Engine (backlog created; implementation blocked pending Mission 01 gate closure or explicit owner exception)

## Milestones

| Milestone | Status | Notes |
|---|---|---|
| Mission 01 — Flight Recorder Foundation | `CONDITIONALLY VERIFIED` | Issues `#1`–`#6`, `#8` open; local 31/31 tests pass on stable `1.92.0` & MSRV `1.90.0`; CI running on GitHub Actions |
| Mission 02 — Durable Execution Engine | `NOT STARTED` | Issues `#10`, `#11`, `#13`, `#15`–`#19`, `#21`–`#25` created with dependency graph in [TASK-GRAPH.md](TASK-GRAPH.md) |

## Crates (v0.1.0, unreleased)

- `ak-core` — typed IDs, schema-v1 events, `RunProjection` reducer, `EventStore` trait
- `ak-store` — `RedbEventStore` (`redb = 5.0.1`), integrity-on-open, canonical UUIDs, bidirectional index checks
- `ak-runtime` — `FlightRecorder`, `MockRun`, `SecretRedactor`, pure `replay_events`
- `ak-cli` — `agent-kernel` binary (`demo`, `list`, `inspect`, `replay`, `export`)

## Open Governance / Security Constraints

- Do **not** publish crates.io packages or GitHub Releases without separate owner authorization.
- `agent-kernel` is occupied on crates.io (`creeper-scr/agent-kernel v0.1.0`); brand **Agent Kernel** is preserved (tracked in issue `#6`).
- Single GitHub account (`badasync`) cannot self-provide an independent second human GitHub approval; request owner approval where required.
