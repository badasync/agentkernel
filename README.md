# Agent Kernel

**The Rust-native execution kernel for autonomous AI agents.**

Agent Kernel is a local-first, model-agnostic infrastructure project for inspectable, recoverable, and policy-controlled agent execution. This repository currently contains the Mission 01 flight-recorder vertical slice: mock execution, a transactional event log, inspection, JSONL export, and deterministic recorded replay.

## Implemented in this milestone

- Stable Rust workspace with four focused crates and `unsafe_code = "forbid"` in every first-party crate.
- UUID run, event, and correlation identifiers; versioned typed event envelopes; UTC RFC 3339 timestamps.
- Per-run sequence, correlation, causation, digest, and lifecycle validation.
- Embedded redb storage with immediate-durability transactions, integrity-on-open, read-only query commands, database schema versioning, global event-ID uniqueness, and cross-table/run-head checks.
- A local mock agent trace containing model, in-memory mock tool, checkpoint marker, and terminal events.
- Literal secret redaction before persistence and payload hashing.
- `demo`, `list`, `inspect`, `replay`, and `export` commands with JSON output options.
- Offline replay that folds recorded events without model providers, tool executors, network clients, clocks, or random generators.

Live model providers, external tools, durable resume, cancellation control, approvals, an SDK, MCP, and multi-agent orchestration are roadmap items. `CheckpointSaved` is a recorded marker; this milestone does not provide crash recovery or resume.

## Quickstart

Prerequisites: stable Rust 1.90 or newer. No API key, external service, Python, JavaScript, or Node.js runtime is needed.

```bash
cargo build --workspace --locked

./target/debug/agent-kernel --db ./demo.redb demo
./target/debug/agent-kernel --db ./demo.redb list
./target/debug/agent-kernel --db ./demo.redb inspect RUN_ID
./target/debug/agent-kernel --db ./demo.redb replay RUN_ID
./target/debug/agent-kernel --db ./demo.redb export RUN_ID --output ./run.jsonl
```

Replace `RUN_ID` with the full UUID printed by `demo`. Use `--json` with `demo`, `list`, `inspect`, or `replay` for machine-readable output. `export` writes JSON Lines to stdout when `--output` is omitted. Export files use no-overwrite semantics.

Without `--db`, the store is `events.redb` under the platform data directory:

- Linux: `$XDG_DATA_HOME/agent-kernel`, or `$HOME/.local/share/agent-kernel`.
- macOS: `$HOME/Library/Application Support/Agent Kernel`.
- Windows: `%LOCALAPPDATA%\Agent Kernel`.

Set `AGENT_KERNEL_DATA_DIR` to override that directory. `$XDG_DATA_HOME` must be an absolute path; if no platform directory variable is set, the store falls back to `.agent-kernel/events.redb`. Keep the same database selection for follow-up commands. On Unix, newly created store directories and database files use user-only permissions. The demo writes to the selected store so its history remains available after the process exits.

## Replay is not resume

Replay validates and folds the persisted event log. Model responses and tool results come from recorded payloads. Replay requires a terminal run and never fills missing data by calling a live service. Redacted values remain redacted, which can limit fidelity.

Inspection also accepts a valid nonterminal prefix. A future resume command will create a reconciled execution continuation; it will be a separate operation with different safety rules.

## Architecture

```mermaid
flowchart TD
    A[Mock demo or read command] --> B[agent-kernel CLI]
    B --> C[ak-runtime]
    B --> D[ak-store]
    C --> E[ak-core contracts and reducer]
    D --> E
    C --> F[Mock script and redactor]
    C --> G[(redb event log)]
    D --> G
    G --> H[list / inspect / JSONL export]
    G --> I[Pure recorded replay]
```

- `ak-core` owns IDs, persisted contracts, errors, the lifecycle reducer, and the storage trait. It depends on no workspace crate.
- `ak-store` implements the storage trait with redb. Events and run heads commit atomically; projections are derived from events.
- `ak-runtime` records mock scripts and exposes inspection, export, and pure replay. It depends only on `ak-core`.
- `ak-cli` composes the concrete store and runtime and handles presentation.

Every append checks the expected next sequence, validates the complete existing run and incoming batch, and commits once. Runs are ordered by sequence, never timestamp. See [docs/architecture.md](docs/architecture.md) and the [ADRs](docs/adr/).

## Event schema v1

Each JSON envelope contains `schema_version`, `event_id`, `run_id`, `sequence`, `timestamp_utc`, `event_type`, `correlation_id`, `causation_id`, `payload`, and `payload_digest`. The payload is a typed Serde enum tagged by `kind`. JSONL export contains one complete envelope per line, in sequence order, with a trailing newline.

The successful demo emits eight events:

```text
RunStarted → ModelRequested → ModelResponded → ToolProposed
→ ToolStarted → ToolCompleted → CheckpointSaved → RunCompleted
```

The digest is SHA-256 over the deterministic `serde_json::to_vec` representation (not RFC 8785 JCS) of the redacted payload, prefixed with `sha256:`. It detects payload corruption; it is not a keyed authenticity mechanism and does not cover envelope metadata.

## Security and data handling

The demo generates a unique fake canary, includes it in mock model and tool payloads, and replaces it with `[REDACTED]` before persistence. Redaction is exact, case-sensitive, recursive, and leftmost-longest for registered values. It does not detect unregistered, encoded, transformed, or derived secrets.

There is no external tool executor or unrestricted shell command. Model and tool strings are treated as untrusted; human payload output uses JSON escaping. The store is unencrypted and payload hashes do not prevent deliberate tampering by a local writer. Exported traces can still contain sensitive unregistered data. Review [the threat model](docs/threat-model.md) before using real data.

## Verify

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo audit --deny warnings
cargo deny --locked check
```

CI defines stable and MSRV tests on Linux, macOS, and Windows, plus `cargo-audit` and `cargo-deny` policy gates. Tag-triggered release verification builds binaries, SBOMs, checksums, and provenance attestations without publishing packages or releases. See [docs/devops.md](docs/devops.md).

## Project status and naming

The project is unreleased. Official repository: `https://github.com/badasync/agentkernel`. Mission 01 is **`CONDITIONALLY VERIFIED`** (see [report](docs/reports/MISSION-01-REPORT.md), [verification](docs/reports/MISSION-01-VERIFICATION.md), [security review](docs/reports/MISSION-01-SECURITY-REVIEW.md), and [Mission 02 proposal](docs/reports/MISSION-02-PROPOSAL.md)). The `agent-kernel` crate name is occupied on crates.io (`creeper-scr/agent-kernel`, HTTP `200` confirmed on 2026-12-31). The `ak-core`, `ak-store`, `ak-runtime`, and `ak-cli` endpoints and the formerly proposed `github.com/agent-kernel/agent-kernel` URL returned `404` during the check; these checks do not reserve names. **Agent Kernel** remains the project brand; confirm crate names again before any publication.

Licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. Contributions are accepted under the same dual license. See [CONTRIBUTING.md](CONTRIBUTING.md), [SECURITY.md](SECURITY.md), [ROADMAP.md](ROADMAP.md), and [CHANGELOG.md](CHANGELOG.md).
