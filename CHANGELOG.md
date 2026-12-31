# Changelog

Notable changes are documented here. The project is currently unreleased.

## Unreleased

### Added

- Four-crate stable Rust workspace with core identifiers, versioned event envelopes, and lifecycle projection.
- Transactional redb event persistence with schema versioning, global event-ID checks, run-head integrity checks, and restart-safe reads.
- Mock agent recording with model, in-memory tool, checkpoint marker, and terminal events.
- Exact-value recursive secret redaction before persistence.
- `demo`, `list`, `inspect`, `replay`, and `export` CLI commands with JSON and JSONL output.
- Deterministic offline recorded replay and validation of invalid or corrupted histories.
- Unit, integration, property, restart, corruption, and CLI process-restart tests.
- Architecture, threat-model, ADR, contributor, security, roadmap, and DevOps documentation.
- Cross-platform CI, dependency policy, and tag-triggered release verification without publishing steps.
- Mission 01 handover reports (`CONDITIONALLY VERIFIED`; see [docs/reports/MISSION-01-REPORT.md](docs/reports/MISSION-01-REPORT.md)).
