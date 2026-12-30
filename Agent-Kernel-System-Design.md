# Agent Kernel

Rust-native durable execution infrastructure for AI agents.

System design & DevOps architecture | v0.1 proposal | 31 December 2026


### Mission

Make agent execution inspectable, recoverable and policy-controlled without requiring a Python or

Node.js runtime. Start with a flight recorder and deterministic recorded replay; grow into a durable

local-first runtime.

Applications / Simplex AI / external agents


Rust SDK | CLI | Future HTTP / MCP

Agent Kernel: execution + policy + events


Embedded event store | Provider / tool adapters


### Design boundaries

All first-party executable code is Rust. TOML, JSON, Markdown and CI YAML are configuration or

documentation. Prefer Rust dependencies and rustls; audit transitive native dependencies before

claiming a fully pure-Rust build. External model services and tools are outside this boundary. No model

training, production machine control or distributed scheduler in v0.1.


### Success

A developer can record a run, inspect its timeline, replay without network or side effects, and recover a

safely resumable run after a crash. GitHub name and crate availability remain unverified.

## Architecture & workspace


ak-cli | ak-sdk (facade)

ak-runtime (orchestration)


ak-policy | ak-provider | ak-tools

ak-core (types + contracts)

ak-store (redb adapter)


### Dependency rules

ak-core defines IDs, events, errors, tool contracts and run states; depends on no other workspace

crate. ak-store implements core storage contracts. Provider, policy and tool crates implement core

contracts independently. Runtime composes them; CLI and SDK call runtime. Diagram shows

conceptual layers, not mandatory direct dependencies.


### Proposed stack

Rust stable, Cargo workspace, Tokio, Serde, clap, tracing, thiserror, redb, reqwest with rustls, UUID,

and a Rust hashing implementation. Pin tested versions and audit features. Start with mock provider;

add Kimi via a configurable OpenAI-compatible endpoint only after verifying its API contract.


### Repository

crates/{ak-core,ak-store,ak-runtime,ak-policy,ak-provider,ak-tools,ak-cli,ak-sdk}; examples/; docs/adr/;

tests/fixtures/; .github/workflows/. Keep core small; split crates only where boundaries are useful.

## Execution & state machine

Create run / validate configuration

Persist RunStarted + schedule step

Provider proposes action

Policy check / approval if required

Persist intent / execute allowed tool

Persist outcome / checkpoint

Next step or terminal outcome


### State transitions

Created -> Running -> WaitingApproval -> Running -> Completed. Running may transition to Failed,

Cancelled or Interrupted. Interrupted may resume only after reconciliation. Denied actions are

recorded; the runtime may fail or request a different action within its budget.


### Execution semantics

Bound concurrency, step count, token budget, wall-clock deadline and retry count. Use a single writer

per run and cancellation tokens. Persist intent before external side effects. Retry only explicitly safe

operations; ambiguous outcomes require reconciliation or human intervention. Exactly-once external

execution is not promised.

## Event store & replay


### Event envelope

schema_version, event_id, run_id, sequence, timestamp_utc, event_type, correlation_id, causation_id,

payload, optional payload_digest. Sequence is monotonic per run; timestamp is not ordering authority.


### Events

RunStarted, ModelRequested, ModelResponded, ToolProposed, ApprovalRequested,

ApprovalResolved, ToolStarted, ToolCompleted, ToolFailed, CheckpointSaved, RunInterrupted,

RunCompleted, RunFailed, RunCancelled.

Runtime command

Validate transition

Atomic append + checkpoint

Event log (source of truth)

Projection / inspect / recorded replay


### Persistence

Use redb transactions for append and projection/checkpoint updates. Index by run ID and sequence.

Use schema migrations and versioned exports (JSONL). One local database writer process in v0.1;

explicit locking and error handling. Define retention and export controls.


### Replay vs resume

Replay folds recorded events and returns recorded tool/model results; never calls live services.

Resume is a new execution continuation linked to the prior run and reconciles in-flight actions. Missing

or corrupted events fail closed. Redact sensitive data before persistence; redacted values may limit

replay fidelity.

## Interfaces & security


### CLI contract (proposed)

agent-kernel run agent.toml; agent-kernel list; agent-kernel inspect RUN_ID; agent-kernel replay

RUN_ID; agent-kernel resume RUN_ID; agent-kernel approve RUN_ID ACTION_ID; agent-kernel

export RUN_ID. Initial milestone implements record, inspect and replay before live execution.


### Rust contracts

EventStore: append(expected_sequence, events), read(run_id), checkpoint(run_id). ModelProvider:

complete(request) -> response. Tool: descriptor(), execute(context, input). Policy: evaluate(principal,

action, context) -> Allow | Deny | RequireApproval. Use typed errors and versioned serializable data.


### Threat model

Untrusted model outputs, prompt injection, malicious tools, secret leakage, path traversal, SSRF,

resource exhaustion and duplicate side effects. Default deny; explicit tool allowlist; canonicalize paths;

enforce network restrictions at the execution boundary; never trust model-generated permissions.


### Isolation and approvals

v0.1 permits only built-in bounded tools and mocks; no arbitrary shell execution. Later OS-specific

isolation needs independent review. Approval binds run, action, normalized argument digest, principal

and expiry; single-use and invalidated on changes. Credentials from environment or secret manager,

never event payloads.


### Industrial use

Simplex AI integration starts with simulation and read-only traces. Physical machine actuation remains

outside scope until independent safety and authorization gates exist.

## DevOps & release design

Pull request / protected main

fmt + clippy + unit tests

Integration / replay / crash tests

Dependency audit + license checks

Tag + build matrix + checksums

GitHub Release / crates.io


### CI quality gates

cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo test --workspace

--locked. Add cargo audit and cargo deny with reviewed policy. Test Linux, macOS and Windows; test

declared MSRV and stable. Mock all provider calls in default CI.


### Supply chain

Commit Cargo.lock for reproducible CLI builds; pin CI actions by commit SHA; minimal workflow

permissions; no secrets on untrusted PRs. Release signed tags or provenance attestations,

checksums, SBOM and platform binaries. Publish only after explicit maintainer approval and

successful dry run.


### Operations

Local binary first; optional OCI image later with non-root user, read-only root filesystem and persistent

data volume. Structured tracing to stderr, opt-in telemetry only, redacted diagnostics. Backups use

consistent database snapshots; test restore and migrations before release.

## Delivery plan & acceptance


### M0 / Foundation

Workspace, ADRs, license proposal (MIT OR Apache-2.0), README, CI, threat model and event

schema. Verify naming, toolchain and dependency constraints.


### M1 / Flight recorder

Mock run, transactional event store, inspect, JSONL export and offline replay. Acceptance: ordered

events, same replay projection, no network/tool execution during replay, corrupted log rejected, restart

preserves committed events.


### M2 / Durable execution

Runtime state machine, bounded scheduling, cancellation, checkpoints and recovery. Inject crashes

before and after intent/outcome persistence; ambiguous side effects must not be automatically

repeated.


### M3 / Provider and policy

Kimi adapter, mock HTTP fixtures, timeouts, redaction, allowlist and approval workflow. Live API

smoke test opt-in only.


### M4 / Ecosystem

Rust SDK, MCP integration, TUI, Simplex simulation example and benchmark suite. Distributed

scheduling and strong sandboxing are future RFCs.


### Performance & community

Measure append throughput, p50/p95 latency, replay speed, peak RSS and crash recovery time on

documented hardware. No invented benchmark results. Publish a reproducible demo,

CONTRIBUTING, SECURITY, issue templates and roadmap.

Open decisions: exact crate names, MSRV, license confirmation, Kimi endpoint/model, supported OS

isolation, and performance targets. This is a proposed design, not an implemented or security-certified

system.

## Architecture diagrams (Mermaid)

### System overview
```mermaid
flowchart TD
 A[Applications / Simplex AI / External agents] --> B[CLI / Rust SDK / Future HTTP and MCP]
 B --> C[Execution kernel]
 C --> D[Policy engine]
 C --> E[Embedded event store]
 C --> F[Provider and tool adapters]
```

### Workspace dependencies
```mermaid
flowchart TD
 CLI[ak-cli] --> R[ak-runtime]
 SDK[ak-sdk] --> R
 R --> P[ak-policy]
 R --> M[ak-provider]
 R --> T[ak-tools]
 R --> S[ak-store]
 R --> C[ak-core]
 P --> C
 M --> C
 T --> C
 S --> C
```

### Execution lifecycle
```mermaid
flowchart TD
 A[Validate configuration] --> B[Persist RunStarted]
 B --> C[Provider proposes action]
 C --> D{Policy decision}
 D -->|Deny| E[Record denial]
 D -->|Approval required| F[Wait for approval]
 F -->|Approved| G[Persist intent]
 F -->|Denied| E
 D -->|Allow| G
 G --> H[Execute bounded tool]
 H --> I[Persist outcome and checkpoint]
 I --> J{More steps?}
 J -->|Yes| C
 J -->|No| K[Persist terminal outcome]
 E --> J
```

### Event persistence and replay
```mermaid
flowchart TD
 A[Runtime command] --> B[Validate transition]
 B --> C[Atomic append and checkpoint]
 C --> D[(Event log)]
 D --> E[Inspect and projection]
 D --> F[Offline recorded replay]
```

### DevOps pipeline
```mermaid
flowchart TD
 A[Pull request] --> B[Format and lint]
 B --> C[Unit and integration tests]
 C --> D[Replay and crash tests]
 D --> E[Dependency and license checks]
 E --> F[Protected main]
 F --> G[Approved release tag]
 G --> H[Platform builds and checksums]
 H --> I[GitHub Release / crates.io]
```
