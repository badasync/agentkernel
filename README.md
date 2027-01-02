# Agent Kernel

**The Rust-native execution kernel for autonomous AI agents.**

Agent Kernel is a local-first, model-agnostic infrastructure project for inspectable, recoverable, and policy-controlled agent execution. The CLI records mock executions, inspects and exports their history, and replays completed traces offline. The same binary runs durable local mock workflows.

## Implemented today

- Stable Rust workspace with four focused crates and `unsafe_code = "forbid"` in every first-party crate.
- UUID run, event, and correlation identifiers; versioned typed event envelopes; UTC RFC 3339 timestamps.
- Per-run sequence, correlation, causation, digest, and lifecycle validation.
- Embedded redb storage with immediate-durability transactions, integrity-on-open, read-only query commands, database schema versioning, global event-ID uniqueness, and cross-table/run-head checks.
- A local mock agent trace containing model, in-memory mock tool, checkpoint marker, and terminal events.
- Literal secret redaction before persistence and payload hashing.
- `demo`, `list`, `inspect`, `replay`, and `export` commands with JSON output options.
- Offline replay that folds recorded events without model providers, tool executors, network clients, clocks, or random generators.

The `ak-store` library also supports a bounded FIFO queue, renewable fenced leases, workflow-scoped mock action deduplication, validated snapshots, persistent retry budgets, cooperative cancellation and recovery of expired attempts. The v1 `CheckpointSaved` event is a marker. The store commits each v2 snapshot and its journal event together in one transaction.

Live model providers, external tools, approvals, an SDK, MCP, and multi-agent orchestration are roadmap items.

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

## Run a durable workflow

Run [the recovery and cancellation demos](scripts/README.md) with Bash and jq to exercise a real process kill, restart, retry and offline replay. See the [benchmark report](docs/reports/MISSION-02-PERFORMANCE.md) for the test environment and results.

Save `{"input":{"value":42}}` as `workflow.json`. Each submission without explicit IDs creates fresh work. Use stable IDs to deduplicate resubmissions.

```bash
./target/debug/agent-kernel --db ./local.redb run --script workflow.json --enqueue-only --json
./target/debug/agent-kernel --db ./local.redb list --durable
./target/debug/agent-kernel --db ./local.redb resume RUN_ID
./target/debug/agent-kernel --db ./local.redb status RUN_ID
./target/debug/agent-kernel --db ./local.redb checkpoint list RUN_ID
```

Use the printed run UUID for `RUN_ID`. After a process crash, run `recover` against the same database and resume eligible work. Active leases can take 30 seconds to expire. The CLI exits when no more work is immediately ready. Run `resume` again when a retry is due. `cancel RUN_ID` requests a cooperative stop. Unknown non-idempotent outcomes require [explicit reconciliation](crates/ak-cli/README.md). Cancellation cannot undo committed effects.

## Recorded replay and live resume

Replay validates and folds the persisted event log. Model responses and tool results come from recorded payloads. Replay requires a terminal run and never fills missing data by calling a live service. Redacted values remain redacted, which can limit fidelity.

Inspection also accepts a valid nonterminal prefix. Resume can write new events and dispatch eligible mock work in the selected v2 run. A continuation instead creates a child of a completed run.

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

Every append checks the expected next sequence, validates the incoming batch against a verified run projection, and commits once. Runs are ordered by sequence, never timestamp. See [docs/architecture.md](docs/architecture.md) and the [ADRs](docs/adr/).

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
cargo +1.90.0 test --workspace --locked
cargo build --workspace --release --locked
cargo deny check
cargo audit --deny warnings
```

CI defines stable and MSRV tests on Linux, macOS, and Windows, plus `cargo-audit` and `cargo-deny` policy gates. Tag-triggered release verification builds binaries, SBOMs, checksums, and provenance attestations without publishing packages or releases. See [docs/devops.md](docs/devops.md).

## Project status and naming

The project is unreleased. Official repository: `https://github.com/badasync/agentkernel`. Mission 01 and [Mission 02](docs/reports/MISSION-02-REPORT.md) are **VERIFIED** for their local mock scope. [Mission 03](docs/engineering/TASK-GRAPH.md) is in progress. Its [architecture](docs/adr/0018-agent-composition.md) describes planned features. Live integrations remain disabled. See [verification evidence](docs/reports/MISSION-01-REPORT.md#final-verification), [intended package names](docs/engineering/PROJECT-STATE.md) and the [Mission 02 task graph](docs/engineering/TASK-GRAPH.md).

Licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. Contributions are accepted under the same dual license. See [CONTRIBUTING.md](CONTRIBUTING.md), [SECURITY.md](SECURITY.md), [ROADMAP.md](ROADMAP.md), and [CHANGELOG.md](CHANGELOG.md).
