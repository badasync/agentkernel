# Architecture

## Implemented scope

Mission 01 is a local, single-user flight recorder with mock execution and deterministic recorded replay. It has no live provider, external tool executor, scheduler, durable resume, approval workflow, SDK, MCP server, or network service. The event log is the execution source of truth; run heads are derived integrity metadata and projections are rebuilt by reduction.

## Cargo workspace dependency graph

```mermaid
flowchart LR
    CLI[ak-cli\nagent-kernel binary] --> RT[ak-runtime]
    CLI --> ST[ak-store]
    RT --> CO[ak-core]
    ST --> CO
    CO --> EXT1[Serde / UUID / time / SHA-2 / thiserror]
    ST --> EXT2[redb]
    RT --> EXT3[Tracing / mock script]
    CLI --> EXT4[Clap / Tokio current-thread]
```

- `ak-core` owns typed IDs, versioned persisted contracts, errors, `RunProjection`, lifecycle rules, and the synchronous `EventStore` trait. It depends on no workspace crate.
- `ak-store` implements `EventStore` using read-write `Database` or `ReadOnlyDatabase` handles. redb types do not enter core contracts.
- `ak-runtime` records `MockRun` scripts and provides list, inspect, export, and replay operations. It depends only on `ak-core`.
- `ak-cli` selects read-write access for `demo` and read-only access for queries, invokes the runtime, and renders human or machine output.

The storage contract is synchronous and redb transactions never cross `.await`. Tokio is limited to the CLI's current-thread entry point; larger future workloads need a reviewed blocking-worker boundary.

## Event recording sequence

```mermaid
sequenceDiagram
    autonumber
    participant CLI as agent-kernel demo
    participant RT as FlightRecorder
    participant R as SecretRedactor
    participant S as RedbEventStore
    participant DB as redb transaction

    CLI->>RT: record_demo()
    RT->>RT: Generate run UUID, correlation UUID, and fake canary
    loop Eight scripted events
        RT->>R: Typed payload
        R->>R: Redact values and object keys; reject collisions
        R-->>RT: Redacted payload
        RT->>RT: Create event UUID, UTC time, sequence, causation, SHA-256 digest
        RT->>S: append(expected_next_sequence, event)
        S->>DB: Begin immediate-durability write
        DB->>DB: Validate prefix, head, expected sequence, global IDs, lifecycle
        DB->>DB: Insert event + event-ID mapping + run head
        S-->>RT: Commit or abort atomically
        RT->>RT: Apply committed event to in-memory projection
    end
    RT-->>CLI: Completed projection
    Note over RT: mock.echo is in-memory; no external model, tool, shell, or network call occurs
```

The canonical successful trace is:

```text
RunStarted → ModelRequested → ModelResponded → ToolProposed
→ ToolStarted → ToolCompleted → CheckpointSaved → RunCompleted
```

Each runtime append contains one event, while the storage trait also supports atomic batches. An uncertain commit result must be reconciled by reading the run before any retry.

## Run lifecycle state machine

```mermaid
stateDiagram-v2
    [*] --> Created
    Created --> Running: RunStarted at sequence 1
    Running --> Running: ModelRequested / ModelResponded
    Running --> Running: ToolProposed / ToolStarted / ToolCompleted / ToolFailed
    Running --> Running: CheckpointSaved at quiescence
    Running --> Completed: RunCompleted at quiescence
    Running --> Failed: RunFailed
    Running --> Cancelled: RunCancelled
    Completed --> [*]
    Failed --> [*]
    Cancelled --> [*]
    note right of Running
        Operation-specific causation and pending guards apply.
        Tool start input and all tool names must match the proposal.
        Valid nonterminal prefixes may be inspected.
    end note
    note right of Completed
        All terminal states reject every later event.
        Replay requires any terminal state.
    end note
```

`RunFailed` and `RunCancelled` may terminate a run with a recorded pending operation; replay returns the recorded terminal state and never invents an outcome. Successful completion requires no pending model or tool operation. `WaitingApproval`, `Interrupted`, and resume transitions are deferred.

## Storage architecture

```mermaid
flowchart TB
    RW[Read-write demo open] --> V[Integrity-on-open + full verification]
    RO[Read-only list / inspect / replay / export open] --> V
    V --> M[(metadata\nstore_schema_version = 1)]
    V --> R[(runs\ncanonical run UUID -> last sequence)]
    V --> E[(events\ncanonical run UUID + zero-padded sequence -> JSON envelope)]
    V --> I[(event_ids\ncanonical event UUID -> canonical run UUID)]
    E --> F[RunProjection::from_events]
    R --> F
    F --> P[Validated run projection]
    E --> X[Canonical duplicate-ID append check]
    I --> X
    E --> SRC[Authoritative execution history]
    R -. derived integrity head .-> SRC
```

The event key is `run-uuid:sequence`, with the sequence formatted to 20 decimal digits. This gives numeric lexical ordering through `u64::MAX`. All UUID index keys and run-ID values must exactly equal canonical lowercase hyphenated UUID text; alternate accepted parser encodings are rejected. Duplicate parsed run IDs are rejected.

Every open enables redb page-integrity checking and verifies:

- The database format version.
- Canonical run and event identifiers and unique parsed run IDs.
- Event key/envelope agreement and global event-ID uniqueness.
- A valid lifecycle and contiguous sequence for every run.
- Equality of each derived run head and event count.
- No missing or orphaned run, event, or event-ID mappings.
- Equal event-ID index and event-log cardinalities.

Appends validate the existing prefix and complete incoming batch before inserting event, event-ID, and run-head records in one immediate-durability transaction. Any error aborts all updates. Read-write opening has writer exclusivity. Query commands use read-only opens and never create a missing database.

## Recorded replay flow

```mermaid
flowchart TD
    A[replay RUN_ID] --> B[Open existing store read-only]
    B --> C[Verify redb integrity and all table mappings]
    C --> D[Read run in sequence order]
    D --> E[RunProjection::from_events]
    E --> F{Projection run ID matches request?}
    F -->|No| Z[Typed validation error]
    F -->|Yes| G{Terminal state?}
    G -->|No| Z
    G -->|Yes| H[Return recorded projection]
    C -. invalid .-> Z
    D -. invalid .-> Z
    E -. invalid .-> Z
    H --> I[Human JSON-escaped text or --json]
    D --> J[export: one envelope per JSONL line]
    J --> K[stdout or synced no-overwrite temporary file]
    N[No provider / tool / clock / randomness / network / append] -.-> E
```

`replay_events` itself accepts only a run ID and immutable event slice. It performs no I/O and has no provider or tool interface. Inspection uses the same reducer but accepts a valid nonterminal prefix. Redacted values remain redacted. Replay is not live re-execution or resume.

## CI/CD pipeline

```mermaid
flowchart TD
    PR["Pull request, main push, dispatch, or call"] --> L[fmt + Clippy with warnings denied]
    PR --> T[Locked tests: stable and Rust 1.90\nLinux + macOS + Windows]
    PR --> S[cargo-audit + cargo-deny\nadvisories / licenses / bans / sources]
    L --> GATE[Required CI gate]
    T --> GATE
    S --> GATE
    TAG[Maintainer-created vMAJOR.MINOR.PATCH tag] --> RC[Release verification]
    RC --> GATE
    RC --> V[Validate tag / package version / main ancestry]
    V --> B[Build x86_64 Linux / macOS / Windows]
    B --> SBOM[CycloneDX SBOM + SHA-256 per target]
    SBOM --> C[Assemble and verify checksums]
    C --> A[GitHub build-provenance attestation]
    A --> O[Verification artifact; no publish step]
```

Actions are pinned to commit SHAs and default to `contents: read`. Only the attestation job receives OIDC and attestation permissions. Workflows do not publish crates, GitHub releases, containers, or services. GitHub-hosted jobs and the tag workflow have not been executed in this local environment.

## Architectural decisions and invariants

- Event and database schemas start at version 1. Unknown versions and event kinds fail closed; historical data requires explicit versioned decoding or migration.
- Envelope fields are `schema_version`, `event_id`, `run_id`, `sequence`, `timestamp_utc`, `event_type`, `correlation_id`, `causation_id`, `payload`, and `payload_digest`.
- Sequence starts at 1 and increments exactly once with checked arithmetic. Timestamp is metadata, never ordering authority, and must be UTC.
- The first event is `RunStarted` without causation. Later events reference a known prior event; operation responses and tool transitions have stricter pending/causation rules.
- Correlation IDs derive from the run UUID in v1. Event IDs are globally unique.
- `ModelResponded` references its request. `ToolStarted` references its proposal and preserves tool name and input. Outcomes reference the start and preserve tool name.
- New model requests, tool proposals, checkpoints, and successful completion require quiescence. Checkpoints reference an earlier sequence and are markers only.
- Payload digests are SHA-256 over `serde_json::to_vec` of the typed, redacted payload. They detect payload corruption but do not authenticate metadata or resist a writer who recomputes hashes.
- Registered secrets are replaced case-sensitively and leftmost-longest in values and JSON object keys before hashing or persistence. Empty secrets and redacted-key collisions are rejected.
- Human output and fatal diagnostics use fallible writes. JSON/JSONL stdout is separated from diagnostics on stderr.
- Correctness is prioritized over scale: open is O(database size), append is O(events in the run), and list is O(all events).

ADRs [0001](adr/0001-workspace-and-runtime.md), [0002](adr/0002-event-schema-and-replay.md), [0003](adr/0003-redb-storage.md), and [0004](adr/0004-redaction-and-export.md) record the workspace, event/replay, storage, and redaction/export decisions.

## Limitations and deferred functionality

- Full materialization and verification have no event-size, nesting-depth, run-count, or export-size limits; hostile large databases can exhaust memory or CPU.
- Storage is unencrypted. Unix permissions protect newly created paths only within the host account model; symlink and path-replacement races remain. Windows ACL behavior depends on the containing profile.
- Exact-value redaction misses unregistered, encoded, transformed, split, and derived secrets. Low-level storage callers must supply already-redacted envelopes.
- Payload hashes and redb checksums are not keyed tamper-evidence. Backups, retention, compaction, streaming reads, migrations, and restored-backup tests are not implemented.
- No subprocess crash-injection matrix, real checkpoint payload, cancellation controller, recovery, resume, reconciliation, or external side-effect semantics exists.
- No live provider, policy engine, external tool, sandbox, SDK, MCP integration, terminal UI, multi-agent orchestration, benchmark result, or production readiness claim exists.
- Durable scheduling, checkpoints, recovery, and cancellation are proposed in [MISSION-02-PROPOSAL.md](reports/MISSION-02-PROPOSAL.md) and [ADR 0006](adr/0006-durable-execution-architecture.md); live providers, policy/tools, SDK, MCP, TUI, multi-agent orchestration, and sandboxing are deferred to M3–M5 in [ROADMAP.md](../ROADMAP.md).

## Proposed Mission 02 target architecture (not yet implemented)

[ADR 0006](adr/0006-durable-execution-architecture.md) defines the Mission 02 durable execution architecture (Issue `#10`):

- **Identities:** `WorkflowId` and `ActionId` survive continuation runs; `RunId` and `AttemptId` are per-run/per-attempt; `IdempotencyKey` is workflow-scoped with canonical parameter digest validation.
- **Storage boundary:** Async runtime workers communicate over a bounded channel with a dedicated synchronous blocking `redb` worker so transactions never cross `.await`.
- **Checkpoints & recovery:** `CheckpointSnapshot` commits atomically with `CheckpointSaved`; `snapshot_digest` is verified on load, and the event log remains authoritative. Crashed `InFlight` non-idempotent actions transition to `Ambiguous` and require explicit reconciliation rather than automatic repetition.
