# ADR 0002: Versioned events and pure recorded replay

Status: Accepted

## Context

Execution history must survive restart, reject invalid transitions, and support offline replay. Replay and future live resume have different side-effect semantics.

## Decision

Use typed UUID newtypes and a version-1 envelope with per-run sequences starting at 1, UTC timestamps, correlation/causation IDs, typed payloads, and required SHA-256 payload digests. Digest input is deterministic `serde_json::to_vec` of the redacted payload (not RFC 8785 JCS). Use one pure `RunProjection` reducer for append validation and inspection. Replay requires a terminal event and has no execution adapters.

Run correlation equals the run UUID in v1. The first event has no cause; later events must reference a known event. Operation responses and outcomes have stricter causation rules. Payload hashes are integrity checks, not authentication.

## Consequences

The same rules govern recording and replay. Unknown versions, invalid digests, gaps, tail truncation, and illegal transitions fail closed. Metadata authentication, streaming replay, old-schema migrations, and live continuation remain future work.
