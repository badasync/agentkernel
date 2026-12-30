# Mission 02 Proposal — Durable Execution Engine

**Status:** Proposed (not started; awaiting Phase A approval)  
**Date:** 2026-12-31  
**Predecessor:** Mission 01 (`CONDITIONALLY VERIFIED` flight recorder and recorded replay)

## Objectives

Evolve **Agent Kernel** from a local mock flight recorder into a **single-node durable execution engine** using deterministic local mock actions only, reusing the existing four crates (`ak-core`, `ak-store`, `ak-runtime`, `ak-cli`) without rebuilding from scratch or adding unnecessary crates.

## Planned Scope

1. **Versioned execution model (`ak-core`):** Add `WorkflowId`, `TaskId`, `ActionId`, `AttemptId`, `CheckpointId`, `IdempotencyKey`, `ExecutionBudget`, `RetryPolicy`, `CancellationState`, and `RecoveryState`. Preserve full backward compatibility with schema-v1 event logs via explicit versioned decoding; never rewrite historical events. Keep `replay_events` pure (no clock, RNG, network, or tool executors).
2. **Durable scheduler (`ak-store` + `ak-runtime`):** Persistent task queue in `redb` (not merely an in-memory channel), bounded concurrency, atomic task claiming, worker ownership tokens/leases with stale-owner recovery, fencing, deadlines, max step counts, and persistent retry budgets.
3. **Checkpoint engine (`ak-core` + `ak-store` + `ak-runtime`):** Versioned checkpoint snapshots containing workflow/run IDs, last committed sequence, cursor, completed action refs, pending action state, remaining budgets, retry state, and snapshot digest. Committed atomically with `CheckpointSaved` and validated against the authoritative event log.
4. **Crash recovery (`ak-runtime`):** Restart recovery distinguishing unstarted, persisted intent, in-flight, completed, failed, and ambiguous external outcomes. Never auto-repeat ambiguous non-idempotent actions; require explicit reconciliation and link continuation runs via immutable parent lineage.
5. **Cross-run idempotency (`ak-store` + `ak-runtime`):** Workflow-scoped durable idempotency keys separating logical `ActionId` from per-attempt `AttemptId`. Persists across continuation runs and process restarts; rejects incompatible parameter reuse. Explicitly does **not** claim exactly-once execution for arbitrary external side effects.
6. **Retry and rate-limit engine (`ak-core` + `ak-runtime`):** Typed retryable vs. permanent errors, exponential backoff with full jitter and max delay, per-action and per-workflow retry budgets, persisted `next_attempt_at` schedules, abstract `Retry-After` support, deadline-aware scheduling, and injectable clock/RNG traits for deterministic tests.
7. **Cooperative cancellation (`ak-core` + `ak-runtime`):** Queued/running/cancelling/cancelled/ambiguous states, persisted cancellation requests, explicit handling for cancel-vs-completion races, and refusal to mark unresolved external side effects as safely cancelled.
8. **Storage performance & resource safety (`ak-store` + `ak-runtime`):** Dedicated blocking storage worker boundary (no sync `redb` calls on async worker threads under concurrency), bounded queues, max event/nesting/checkpoint limits, evaluation of incremental verification, indexed run summaries, paginated reads, transactional projection snapshots, and streaming JSONL export. Document trade-offs via ADRs; no invented benchmarks.
9. **CLI extensions (`ak-cli`):** Add `run --script <file>`, `status`, `resume`, `cancel`, `recover`, and `checkpoint list` while preserving `demo`, `list`, `inspect`, `replay`, and `export`. Deterministic local mock actions only.
10. **Verification & handover:** Unit, integration, property, resource-limit, corruption, Mission 01 regression, and real subprocess crash-injection tests at durable execution boundaries; full verification matrix and `MISSION-02-{PROGRESS,REPORT,VERIFICATION,SECURITY-REVIEW}.md`.

## Explicit Exclusions

No live LLM providers, real external tools, arbitrary shell execution, distributed scheduling, Kubernetes, multi-agent orchestration, MCP, web dashboards, or industrial machine control.
