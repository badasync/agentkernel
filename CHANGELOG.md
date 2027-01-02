# Changelog

Notable changes are documented here. The project is currently unreleased.

## Unreleased

### Design

- [Mission 03 architecture](docs/adr/0018-agent-composition.md) and [threat model](docs/threat-model.md) for durable model calls and controlled tools (#50).

### Verification

- Completed the [Mission 02 verification](docs/reports/MISSION-02-VERIFICATION.md) for deterministic mock workflows. The release dry run produced verification artifacts only.

### Added

- Typed provider profiles, bounded conversation selection and validated scripted streams in the Rust library (#51).

- Reproducible subprocess recovery, cancellation demonstrations and a storage benchmark (#24, #25).
- Local mock execution, targeted resume, status, recovery, reconciliation, cancellation and checkpoint inspection in the CLI (#23).
- Durable cancellation of queued work and scheduled retries, fenced acknowledgement and safe handling of unresolved outcomes (#22).
- Restart recovery and attempt-bound reconciliation of unknown outcomes (#19).
- Deadline-aware retry scheduling with full jitter and persistent workflow budgets (#21).
- Durable logical mock actions, attempt identities and completed-parent continuations (#18).
- Lease renewal, guarded worker checkpoints and monotonic fencing on reclaim (#16).
- Versioned execution journal and reducer alongside readable v1 flight recorder histories.
- Bounded append operations, paginated reads, verified projection reuse and a dedicated storage worker.
- Persistent FIFO task submission and atomic first claims with a 30-second lease.
- Scheduler snapshots committed atomically with checkpoint events and validated against the journal on open.
- Four-crate stable Rust workspace with core identifiers, versioned event envelopes, and lifecycle projection.
- Transactional redb event persistence with schema versioning, global event-ID checks, run-head integrity checks, and restart-safe reads.
- Mock agent recording with model, in-memory tool, checkpoint marker, and terminal events.
- Exact-value recursive secret redaction before persistence.
- `demo`, `list`, `inspect`, `replay`, and `export` CLI commands with JSON and JSONL output.
- Deterministic offline recorded replay and validation of invalid or corrupted histories.
- Unit, integration, property, restart, corruption, and CLI process-restart tests.
- Architecture, threat-model, ADR, contributor, security, roadmap, and DevOps documentation.
- Cross-platform CI, dependency policy, and tag-triggered release verification without publishing steps.
- Mission 01 handover reports (`VERIFIED`; see [docs/reports/MISSION-01-REPORT.md](docs/reports/MISSION-01-REPORT.md)).
