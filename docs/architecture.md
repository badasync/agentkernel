# Architecture

## Flight recorder scope (v1)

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

The CLI runs on current-thread Tokio and uses the synchronous store. For asynchronous callers, `StorageWorker` owns the database on a dedicated thread and accepts 1–16 waiting commands. Saturation fails fast. Dropping a reply does not revoke an accepted write. No redb transaction crosses `.await`.

## Flight recorder sequence (v1)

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

## Flight recorder lifecycle (v1)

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
    V --> M[(metadata\nstore_schema_version = 1 or 2)]
    V --> J[(execution_events when v2)]
    J --> Q[ExecutionProjection and FIFO indexes]
    Q --> C[Verify checkpoint markers against journal prefixes]
    V --> S[(execution_checkpoints when present)]
    S --> C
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

Flight recorder appends reuse the last verified projection if the run and head match. Cache misses require a full prefix scan. The store validates the batch and writes events, event IDs and the run head in one immediate-durability transaction. It publishes the new projection after commit. Read-write opening has writer exclusivity. Query commands use read-only opens and never create a missing database.

## Execution journal (v2)

The first task submission atomically advances the store to version 2 and creates the ordered journal. Older binaries reject this format. The [CLI](../crates/ak-cli/README.md) reads both schemas. Plain list and export retain v1 semantics. Use `list --durable` to discover v2 runs.

The runtime drives local mock attempts through a synchronous adapter. Recovery can advance deadlines and promote work across the database. Global claims select the oldest eligible task. Targeted resume records a separate `RunTaskClaimed` event and selects the oldest eligible task in that run. Both paths revalidate FIFO order on open. The worker commits a start before evaluating input. A successful outcome, optional snapshot and settlement commit together. A retry decision commits before the optional scheduler snapshot. At snapshot capacity the journal remains authoritative and execution can continue while journal space remains.

- **Queue.** The journal admits 65,536 rows of up to 1 KiB each. Opening the store rebuilds FIFO order and per-run projections from committed events. The database admits 256 outstanding tasks including leased tasks. Repeating the same task identity returns its current state. Action admission binds typed mock inputs to workflow-scoped keys. Settlement frees outstanding capacity while retaining the identity. See [ADR 0011](adr/0011-action-identity.md).
- **Claim.** On its first claim the oldest ready task receives a worker ID, fresh lease token, fencing token 1 and 30-second expiry in one transaction. Expiry alone never requeues work. The scheduler can reclaim expired unstarted leases. Claims increment the fence and renewals that extend expiry invalidate the prior credential. Worker snapshots check ownership under the writer. New claims stop at 16 concurrent leases. See [ADR 0010](adr/0010-worker-fencing.md).
- **Checkpoint.** The store derives a scheduler snapshot from the committed projection. A single transaction writes its body and the event with the prefix sequence and digest. Opening the store reconstructs each referenced prefix and verifies every snapshot. Missing, extra or contradictory rows fail closed. Each database admits 256 snapshots of up to 1 MiB each.

**Retries.** The scheduler persists decisions, deadlines and workflow balances. A continuation inherits its parent’s remaining retries. [ADR 0012](adr/0012-retry-scheduling.md) defines the limits.

See [ADR 0007](adr/0007-bounded-storage.md), [ADR 0008](adr/0008-durable-task-queue.md) and [ADR 0009](adr/0009-checkpoint-integrity.md).

## Recorded replay flow (v1)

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

Actions are pinned to commit SHAs and default to `contents: read`. Only the attestation job receives OIDC and attestation permissions. Workflows do not publish crates, GitHub releases, containers, or services. The [Mission 01 dry run](reports/MISSION-01-REPORT.md#final-verification) skipped attestation and exercised no release tag.

## Flight recorder decisions and invariants (v1)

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
- Opening verifies the entire database. Alternating writes between runs can require repeated prefix scans.

ADRs [0001](adr/0001-workspace-and-runtime.md), [0002](adr/0002-event-schema-and-replay.md), [0003](adr/0003-redb-storage.md), and [0004](adr/0004-redaction-and-export.md) record the workspace, event/replay, storage, and redaction/export decisions.

## Limitations and deferred functionality

- New v1 writes are bounded by [admission limits](adr/0007-bounded-storage.md#limits). Full reads of older histories and buffered exports can still exhaust memory.
- Storage is unencrypted. Unix permissions protect newly created paths only within the host account model; symlink and path-replacement races remain. Windows ACL behavior depends on the containing profile.
- Exact-value redaction misses unregistered, encoded, transformed, split, and derived secrets. Low-level storage callers must supply already-redacted envelopes.
- Payload hashes and redb checksums are not keyed tamper-evidence. Backup tooling, retention, compaction, streaming export and restored-backup tests remain open.
- The store recovers expired local work and reconciles ambiguous outcomes by attempt ID. See [ADR 0013](adr/0013-recovery.md). See [ADR 0014](adr/0014-cancellation.md) for cancellation and late outcomes. The CLI runs no persistent background worker.
- No live provider, policy engine, external tool, sandbox, SDK, MCP integration, terminal UI, multi-agent orchestration or production readiness claim exists.
- [ADR 0006](adr/0006-durable-execution-architecture.md) defines the target architecture. See the [task graph](engineering/TASK-GRAPH.md) for execution dependencies and the [roadmap](../ROADMAP.md) for later milestones.

## Mission 03 design

The [composition decision](adr/0018-agent-composition.md) defines future
crate boundaries and integration order. See [provider contracts](adr/0015-provider.md),
[durability](adr/0016-agent-journal.md), [tool authority](adr/0017-tool-authority.md)
and the [threat model](threat-model.md). New operator commands and live
integrations remain pending. The [optional alpha plan](reports/MISSION-02-ALPHA-PLAN.md)
covers only the verified Mission 02 baseline.

### Provider contracts (#51)

The core provider module validates capabilities, usage, context groups and
ordered normalized frames. The runtime adds a pull-based provider port and
a scripted fixture. A stream failure can leave committed partial frames.
Only successful terminal validation exposes a tool proposal. These library
contracts supply no dispatch authority or live transport.
