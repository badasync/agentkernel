# Roadmap

Status reflects this repository, not a release or adoption claim.

## M0 — Engineering foundation: implemented locally

- Modular Cargo workspace, typed errors, stable/MSRV policy, lockfile, tests, CI definitions, dual-license files, ADRs, and public documentation.
- Official GitHub repository: `https://github.com/badasync/agentkernel`. [Intended package names](docs/engineering/PROJECT-STATE.md) are approved. No publication is authorized.

## M1 — Flight Recorder and recorded replay: verified

- Mock recording, persistent event history, inspection, JSONL export, and terminal-only offline replay.
- Lifecycle, sequence, digest, causation, and corruption validation with restart tests.
- Exact-value redaction and no external execution surface.
- Handover records: [report](docs/reports/MISSION-01-REPORT.md), [verification](docs/reports/MISSION-01-VERIFICATION.md), [security review](docs/reports/MISSION-01-SECURITY-REVIEW.md). [Release dry run](https://github.com/badasync/agentkernel/actions/runs/53044900830) passed.

## M2 — Durable execution: in progress

- **Merged (5/13)** — architecture, versioned execution events, bounded storage, FIFO admission with first claims, and validated snapshots.
- **Next** — worker fencing, workflow-scoped action identity, persistent retries, recovery and cancellation.
- **Acceptance work** — runtime CLI, subprocess crash tests and an end-to-end demonstration. See the [task graph](docs/engineering/TASK-GRAPH.md) and [proposal](docs/reports/MISSION-02-PROPOSAL.md).
- No automatic repetition of ambiguous external outcomes and no exactly-once claim for arbitrary tools.

## M3 — Providers and policy-controlled tools: proposed

- Model provider abstraction and a Kimi adapter after verifying the API contract.
- Configurable endpoints, rustls, timeouts, bounded retries, and opt-in live smoke tests.
- Default-deny policies, explicit tool allowlists, approval binding, and broader secret handling.
- Path canonicalization, network restrictions, and independent tool-security review.

## M4 — Ecosystem: proposed

- Rust SDK, MCP integration, terminal UI, simulation examples, and multi-agent orchestration.
- Reproducible Criterion benchmarks with documented hardware and workloads.
- Additional platform targets, backup/restore tooling, and storage migrations.

## M5 — Advanced research: proposed

- OS-specific sandboxing, distributed execution research, and industrial simulation integrations.
- Physical machine actuation remains out of scope until independent safety and authorization gates exist.

Performance targets, supported isolation mechanisms, release names, and production readiness remain open decisions.
