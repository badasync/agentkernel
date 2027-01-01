# Mission 02 — Durable Execution Engine

The implementation at `b9b50d5058a33207c8761678237ab6634cf6b730` covers
all 13 [engineering tasks](../engineering/TASK-GRAPH.md). A local mock
workflow can survive process death, spend a persisted retry credit, finish
under a new worker and replay its recorded history offline. The
[verification record](MISSION-02-VERIFICATION.md) gives the milestone
classification, reviewed commits and hosted results.

## What changed

| Tasks | Capability | Contract |
| --- | --- | --- |
| M2-01 through M2-03 | A pure Rust reducer handles versioned history. The bounded storage worker preserves the v1 flight recorder. | [Architecture](../architecture.md) |
| M2-04 through M2-07 | FIFO admission records action intent. Claims, renewable leases, checkpoint markers and workflow-scoped action keys survive restart. | [Ownership](../adr/0010-worker-fencing.md) and [identity](../adr/0011-action-identity.md) |
| M2-08 and M2-09 | Recovery distinguishes an abandoned claim from an interrupted attempt. Retry scheduling records typed failures, sampled delays, deadlines and remaining credit. | [Recovery](../adr/0013-recovery.md) and [retry budgets](../adr/0012-retry-scheduling.md) |
| M2-10 and M2-11 | The runtime executes deterministic mock actions. The CLI exposes submission, status, resume, cancellation, recovery, reconciliation and checkpoint listing. | [Cancellation](../adr/0014-cancellation.md) and [CLI guide](../../crates/ak-cli/README.md) |
| M2-12 and M2-13 | Subprocess tests and executable demonstrations exercise both interrupted and cancelled work. | [Crash tests](../../crates/ak-store/tests/crashes.rs) and [demo guide](../../scripts/README.md) |

The store rebuilds its indexes from the ordered journal and checks each
snapshot against the corresponding event prefix. Resume keeps the run and
logical action IDs. A retry receives a fresh attempt ID and a new lease.
An explicit continuation creates a child of a completed run and inherits
the workflow's remaining retry balance and deadline.

## Reproduce the observed behavior

Run these commands from a checkout with Rust, Bash and jq. The scripts use
private temporary databases and remove them on exit.

```bash
./scripts/recovery-demo.sh
./scripts/cancellation-demo.sh
cargo test --locked -p ak-store --test crashes --test retry_races
```

On Linux the recovery demo killed the writer after the first start committed.
The child had checkpointed the prefix ending at event 5. A historical child
clock made the lease expire before the live CLI reopened the database.
Recovery scheduled one retry. The run completed with 14 events, two distinct
attempts, one committed completion and zero retry credits. Resubmitting the
same action left the history unchanged. Offline replay matched the final
projection. The cancellation demo stopped a queued task before any attempt
started. Its six-event history still reported cancellation after recovery
and replay.

Three subprocess tests killed ten child processes in total. They checked
both sides of durable transitions, including checkpoint and retry commits,
and covered exhaustion and explicit reconciliation. A separate race test
gave two actions one shared retry credit. Exactly one received a schedule.
The other stopped with `BudgetExhausted`. Reopening retained zero credits.

The starting revision `5f025b5` passed 69 tests on stable Rust. The integrated
revision above passed 98 tests on each of stable and Rust 1.90.0 locally.
These are per-toolchain totals.

## Operating limits

- One process owns the writable database. The CLI drains ready work and
  exits. Run `recover` after a crash, then `resume RUN_ID` when work is due.
  An unexpired lease can delay recovery by up to 30 seconds under a stable
  clock. Use `list --durable` to find a run ID lost during submission.
- Recovery scans the database. Targeted resume executes only the selected
  run, although scheduling can advance elsewhere in the same database.
- A lost non-idempotent outcome requires an explicit operator decision.
  Cancellation cannot reverse committed effects. The mock-only runtime
  makes no exactly-once guarantee for external operations. See the
  [security review](MISSION-02-SECURITY-REVIEW.md).
- In five local trials the median time to reopen and schedule recovery of
  one interrupted action was 12.02 ms, excluding lease expiry. The slowest
  trial took 67.42 ms. The [performance report](MISSION-02-PERFORMANCE.md)
  gives the workload, measurements and limits of this comparison.
