# Architecture Decisions

Canonical Architecture Decision Records (ADRs) for Agent Kernel are maintained in [../../adr/](../../adr/) to avoid duplicating decision logs:

- [ADR 0001: Four-crate M1 workspace](../../adr/0001-workspace-and-runtime.md)
- [ADR 0002: Versioned events and pure recorded replay](../../adr/0002-event-schema-and-replay.md)
- [ADR 0003: redb transactional event store](../../adr/0003-redb-storage.md)
- [ADR 0004: Redaction and export boundary](../../adr/0004-redaction-and-export.md)

New decisions affecting crate boundaries, event/storage schemas, scheduling, recovery, security boundaries, public APIs, or supply-chain policy must add a numbered ADR under `docs/adr/` as part of the corresponding pull request.
