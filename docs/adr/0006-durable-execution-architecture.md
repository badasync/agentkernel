# ADR 0006: Durable Execution Architecture (Mission 02)

Status: Accepted on merge
Date: 2026-12-31  
Issue: #10 (M2-01)  
Predecessors: ADR 0001, ADR 0002, ADR 0003, ADR 0004

## Context

Mission 01 delivered a local-first flight recorder (`ak-core`, `ak-store`, `ak-runtime`, `ak-cli`) with version-1 event envelopes, SHA-256 payload digests, pure `RunProjection` reduction, and transactional `redb` persistence. However, Mission 01 executes runs synchronously in a single pass without persistent task queues, checkpoints, worker leases, cross-run idempotency, retry schedules, or crash recovery.

Mission 02 evolves **Agent Kernel** into a single-node durable execution engine using deterministic local mock actions while preserving the four-crate workspace, `#![forbid(unsafe_code)]`, Rust 1.90 MSRV, Mission 01 schema-v1 log readability, and pure recorded replay.

## Decision

Adopt a single-node, event-sourced, checkpoint-accelerated durable execution architecture across `ak-core`, `ak-store`, `ak-runtime`, and `ak-cli` governed by the following eight contracts.

---

### 1. Identities & Continuation-Run Survival

All identifiers are strongly typed newtypes in `ak-core` (`Uuid` v4 unless specified otherwise).

| Identity | Scope | Generation & Uniqueness | Continuation-Run Survival |
| --- | --- | --- | --- |
| `WorkflowId` | Logical workflow instance across all continuation runs | Generated once (`Uuid::new_v4()`) at initial workflow creation | **Survives** all continuation runs; invariant across restarts and resumes |
| `RunId` | Single execution attempt/segment of a workflow | Generated (`Uuid::new_v4()`) per run; linked via `root_run_id` and `parent_run_id: Option<RunId>` | **New per continuation run**; immutable parent lineage forms a linear/DAG chain |
| `TaskId` | Schedulable unit of work within a workflow/run | Generated (`Uuid::new_v4()`) when a task is enqueued | **Survives** crash recovery within the same run; continuation runs may carry forward unresolved tasks or reference prior `TaskId`s |
| `ActionId` | Logical step/action within a workflow (e.g. a specific mock tool call) | Deterministic or caller-assigned unique ID within `(WorkflowId, step_key)` | **Survives** retries and continuation runs; decouples logical intent from execution attempts |
| `AttemptId` | Single execution attempt of an `ActionId` | Generated (`Uuid::new_v4()`) + monotonic `attempt_number: u32` per `(ActionId, attempt_number)` | **New per retry/attempt**; never reused across attempts |
| `CheckpointId` | Versioned durable state snapshot | Generated (`Uuid::new_v4()`) per committed checkpoint | **Survives** in store; continuation runs reference the latest valid `CheckpointId` as their resume basis |
| `IdempotencyKey` | Deduplication key for side-effecting actions | Workflow-scoped canonical key: `(WorkflowId, key_material)` with SHA-256 digest of canonical action parameters | **Survives** across process restarts, retries, and continuation runs within the same `WorkflowId` |

**Idempotency Parameter Validation:** Reusing an `IdempotencyKey` with different canonical action parameters (digest mismatch) MUST fail closed with an idempotency conflict error rather than returning a cached result or executing a second time.

---

### 2. Durable Execution State & Task Lifecycle

State machines are pure, deterministic, and enforced inside `ak-core` before any `redb` commit. Illegal transitions fail closed.

#### Workflow / Run Lifecycle (`RunState`)
- **Non-terminal states:** `Created` -> `Running` -> `Cancelling`
- **Terminal states:** `Completed`, `Failed`, `Cancelled`
- **Paused:** `Suspended` requires operator action.
- **Valid transitions:**
  - `Created` -> `Running` | `Cancelled`
  - `Running` -> `Cancelling` | `Completed` | `Failed` | `Suspended`
  - `Cancelling` -> `Cancelled` | `Completed` (if completion commits first) | `Failed` | `Suspended` (if an in-flight action becomes `Ambiguous`)
  - `Suspended` -> `Running` (explicit reconciliation only) | `Cancelled`

Continuation always creates a new `RunId` in `Created` and leaves the parent history intact. Only one run may dispatch work for the workflow. A superseded parent cannot resume. Resolve ambiguous actions before continuation.

#### Task Lifecycle (`TaskState`)
- **Non-terminal states:** `Queued` -> `Leased` -> `Running` -> `WaitingRetry` | `Cancelling`
- **Terminal states:** `Completed`, `Failed`, `Cancelled`
- **Paused:** `Ambiguous` requires explicit reconciliation.
- **Valid transitions:**
  - `Queued` -> `Leased` | `Cancelled`
  - `Leased` -> `Running` | `Queued` (lease expired before execution started) | `Cancelling`
  - `Running` -> `Completed` | `WaitingRetry` | `Failed` | `Cancelling` | `Ambiguous`
  - `WaitingRetry` -> `Queued` (when `now >= next_attempt_at` and budget remains) | `Cancelled` | `Failed` (deadline exceeded)
  - `Cancelling` -> `Cancelled` | `Completed` | `Failed` | `Ambiguous`
  - `Ambiguous` -> `Completed` | `Failed` | `Queued` (**only** via explicit operator/reconciliation command, never automatically)

---

### 3. Checkpoint Lifecycle

Checkpoints accelerate recovery without replacing the event log as the source of truth.

1. **Versioned Snapshot (`CheckpointSnapshot`):**
   - `checkpoint_schema_version: u16` (initially `1`)
   - `checkpoint_id: CheckpointId`
   - `workflow_id: WorkflowId`
   - `run_id: RunId`
   - `last_committed_sequence: u64`
   - `cursor: ExecutionCursor` (deterministic step/program counter)
   - `completed_actions: BTreeMap<ActionId, ActionOutcomeRef>`
   - `pending_actions: BTreeMap<ActionId, PendingActionState>`
   - `remaining_budget: ExecutionBudget`
   - `retry_states: BTreeMap<ActionId, RetryState>`
   - `snapshot_digest: String` (`sha256:<hex>` over deterministic `serde_json::to_vec` of the snapshot body)
2. **Atomic Persistence:** A checkpoint MUST be written to `redb` in the **exact same write transaction** that appends the corresponding `CheckpointSaved { checkpoint_id, last_sequence }` event. Either both commit or neither commits.
3. **Digest Validation:** On load, `snapshot_digest` is recomputed and verified before use. Any mismatch fails closed (`CheckpointCorrupt`).
4. **Event-History Precedence:**
   - The event log is authoritative.
   - If `checkpoint.last_committed_sequence < head_sequence`, recovery loads the checkpoint and replays events `(last_committed_sequence + 1)..=head_sequence` to reconstruct current state.
   - If `checkpoint.last_committed_sequence > head_sequence` (impossible in valid storage; indicates truncation or corruption), recovery MUST fail closed.

---

### 4. Retry Budgets & Backoff

1. **`RetryPolicy`:**
   - `max_attempts: u32` (per-action cap, including initial attempt)
   - `initial_delay: Duration`
   - `backoff_multiplier: f64` (clamped, finite, `>= 1.0`)
   - `max_delay: Duration`
   - `jitter: JitterMode::Full` (`delay = rng.gen_range(0..=computed_cap)`)
2. **`ExecutionBudget` (Per-Workflow & Per-Run):**
   - `max_steps: u64`
   - `max_total_retries: u32` (workflow-wide retry budget across all actions)
   - `max_concurrent_tasks: u32`
   - `deadline_utc: Option<OffsetDateTime>`
   - Both per-action (`attempt < retry_policy.max_attempts`) AND per-workflow (`remaining_total_retries > 0`) budgets MUST have remaining capacity to schedule a retry.
3. **Error Classification:** Errors are typed as `Retryable { retry_after: Option<Duration>, reason }` or `Permanent { reason }`. Permanent errors never retry.
4. **Persisted Schedule & `Retry-After`:**
   - Delay is `max(backoff_with_jitter, retry_after.unwrap_or_default())`, clamped to `max_delay`.
   - `next_attempt_at = now + delay` is persisted in `redb` and emitted in the event log.
   - **Deadline Check:** If `deadline_utc` is set and `next_attempt_at >= deadline_utc`, the task transitions directly to `Failed` (`DeadlineExceeded`) instead of `WaitingRetry`.
5. **Deterministic Time & RNG:** `ak-runtime` defines injectable `Clock` (`now_utc() -> OffsetDateTime`) and `RngSource` (`next_u64() -> u64`) traits. Production uses system UTC clock and OS-seeded RNG; tests inject virtual clocks and seeded PRNGs for deterministic retry/backoff verification.

---

### 5. Cancellation Semantics

1. **Cooperative Cancellation:** Persist `CancellationState` per run and task. It starts at `None`. Atomically record `CancellationRequested`, set `Requested` and stop new dispatch and retries. Repeated requests are idempotent.
   - Cancel a `Created` run and `Queued` or `WaitingRetry` tasks directly. Move a `Running` run and `Leased` or `Running` tasks to `Cancelling`. Workers check intent before starting work and between steps.
   - Keep `Suspended` runs and `Ambiguous` tasks paused until explicit reconciliation. Pending cancellation prohibits requeue or resume. Reconcile outstanding outcomes before finalizing the run.
   - On a terminal transition, resolve `Requested` to `Acknowledged` for cancellation or `Superseded` for completion or failure. Never overwrite a terminal outcome.
2. **Cancel-vs-Completion Races:**
   - Resolved atomically by `redb` single-writer serializability: whichever terminal transition (`Completed` vs `Cancelled`) commits first in the write transaction wins.
   - If `Completed` commits first, a concurrent `Cancel` request returns `AlreadyTerminal(Completed)` and does not rewrite history.
3. **External Side-Effect Safety:** If a task is `InFlight` across an external/non-idempotent boundary when cancellation arrives, the runtime MUST NOT immediately mark it `Cancelled`. It transitions to `Cancelling` and waits for the in-flight attempt to settle or time out; if the outcome cannot be determined, the task transitions to `Ambiguous` and refuses to report a clean `Cancelled` state.

---

### 6. Worker Ownership & Fencing

1. **Single-Node Bounded Concurrency:** A single process owns the `redb` database lock. Async runtime workers never call `redb` directly; all storage operations cross a bounded channel to a dedicated synchronous blocking storage worker (preserving ADR 0001's rule against holding `redb` transactions across `.await`).
2. **Worker Leases:**
   - Claiming a `Queued` task atomically assigns `(worker_id: WorkerId, lease_token: LeaseToken, lease_expires_at: OffsetDateTime)` and increments `fencing_token: u64` (strictly monotonic per `TaskId`).
   - Workers renew leases periodically via heartbeats before `lease_expires_at`.
3. **Fencing Enforcement:** Validate every worker mutation (including renewal, progress, checkpoint, completion, retry and failure) inside its write transaction. Require an active lease in a compatible task state, matching worker ID, lease token and fencing token, and a trusted clock sample taken after acquiring the writer with `now_utc() < lease_expires_at`. Otherwise return `StaleFencingToken` without mutation, even before reclaim. Scheduler claims, expiry recovery and operator reconciliation use separate transitions that validate their own preconditions atomically and invalidate displaced leases.
4. **Stale-Worker Recovery:** When `now_utc() >= lease_expires_at`, the scheduler may reclaim the task, issue a new `LeaseToken` and incremented `fencing_token`, and route the task through recovery classification (Section 7) before re-execution.

---

### 7. Recovery States & External Side-Effect Boundaries

On process restart or lease expiration, every task/action is classified into an explicit `RecoveryState`:

| RecoveryState | Meaning | Automatic Recovery Action |
| --- | --- | --- |
| `Unstarted` | Intent not yet persisted or task `Queued` with 0 attempts | Safe to schedule/execute normally |
| `PersistedIntent` | `ActionProposed` / `ToolProposed` recorded, but no `Started` event | Safe to dispatch attempt 1 (or next scheduled retry) |
| `InFlight` | `Started` event recorded, no terminal outcome (`Completed`/`Failed`) | **Check `SideEffectClass`**: see rule below |
| `Completed` | Terminal `Completed` outcome recorded | Skip execution; return recorded output |
| `Failed` | Terminal `Failed` outcome recorded (budget exhausted or permanent) | Skip execution; propagate recorded failure |
| `Ambiguous` | `InFlight` at crash/timeout for a non-idempotent or unknown-outcome action | **Halt auto-execution**; require explicit reconciliation |

**Non-Idempotent Boundary Rule:**
- Actions declare `SideEffectClass::PureOrIdempotent` or `SideEffectClass::NonIdempotent`.
- If an `InFlight` action is `PureOrIdempotent` (and has a valid `IdempotencyKey` and remaining retry budget), recovery may schedule a retry.
- If an `InFlight` action is `NonIdempotent`, recovery MUST transition it to `Ambiguous` and MUST NOT auto-repeat it.
- `Ambiguous` tasks transition out of `Ambiguous` **only** via an explicit reconciliation command (`agent-kernel recover --reconcile ...`) that records an audited reconciliation event (`Completed`, `Failed`, or explicitly authorized `Retry`).
- **Explicit Non-Claim:** Agent Kernel does **not** claim exactly-once execution for arbitrary external side effects. It provides at-most-once auto-dispatch for non-idempotent actions (halting in `Ambiguous` on crash) and at-least-once execution with durable idempotency keys for idempotent actions.

---

### 8. Explicit Architectural Invariants

1. **Historical Event Immutability:** Committed events in `redb` are append-only and MUST NEVER be rewritten, updated, or deleted.
2. **Schema-v1 Readability:** `EVENT_SCHEMA_VERSION = 1` logs produced by Mission 01 MUST remain 100% readable, validatable, and replayable. New Mission 02 event variants use explicit versioned decoding (`EVENT_SCHEMA_VERSION = 2`) alongside v1 decoding without breaking v1 logs.
3. **Pure `replay_events`:** `replay_events` MUST remain a pure, synchronous function of recorded events with zero access to clocks, RNG, network, providers, or tool executors.
4. **Bounded Resources & Storage Safety:** All queues, event counts per run, nesting depths, and checkpoint sizes are bounded by explicit limits. Sync `redb` transactions never cross `.await` points and never execute on async worker threads.
5. **No Unsafe Code:** `#![forbid(unsafe_code)]` remains enforced on all four workspace crates.

## Consequences

- **Positive:** Crash recovery, retries, cancellation, and worker fencing are deterministic, testable under virtual clocks/RNGs and subprocess crash injection, and grounded in `redb` ACID transactions.
- **Positive:** Mission 01 CLI commands (`demo`, `list`, `inspect`, `replay`, `export`) and historical v1 databases continue to work without migration breakage.
- **Trade-off:** Halting `Ambiguous` non-idempotent actions requires operator or explicit caller reconciliation rather than silent retries, prioritizing safety over blind availability.
- **Trade-off:** Single-node `redb` writer exclusivity limits execution to one active engine process per database file; distributed multi-node scheduling remains out of scope for Mission 02.
