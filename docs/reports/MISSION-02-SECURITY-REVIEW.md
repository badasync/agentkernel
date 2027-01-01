# Mission 02 security review

## Scope and trust boundary

This engineering assessment covers the local mock executor, CLI, v2 journal,
scheduler and recovery behavior at `b9b50d5058a33207c8761678237ab6634cf6b730`.
It draws on source inspection, regression results and the recorded technical
reviews. The [verification record](MISSION-02-VERIFICATION.md) identifies
independently reviewed commits, hosted checks and milestone classification.

The operating system controls access to the database and CLI. Anyone with
write access can act as an operator. Treat scripts, history, status output
and exports as sensitive local data. Keep credentials out of scripts. The
typed mock input has no provision for executing a shell command, calling a
provider or dispatching arbitrary tools.

## Risk matrix

Impact describes what a failed control could cause. The last column records
the boundary that still matters when the control works.

| Risk and impact | Control and regression evidence | Residual risk |
| --- | --- | --- |
| Unknown outcome repeated — high | An expired non-idempotent attempt becomes ambiguous. Dispatch in that run pauses until an operator identifies the exact task and attempt. [Recovery tests](../../crates/ak-store/tests/recovery.rs) and [process tests](../../crates/ak-store/tests/crashes.rs) cover expiry, restart and stale reconciliation. | An operator who authorizes a retry can duplicate a real effect. Establish the external result independently before resolving ambiguity. |
| Superseded worker writes a result — high | The writer checks lease ownership, expiry and fencing token inside the transaction. Outcomes also identify the attempt. [Lease tests](../../crates/ak-store/tests/leases.rs) race reclaim and exercise stale workers. | A lease fences local commits. It cannot revoke a request already dispatched outside the process. UTC jumps affect expiration. |
| Duplicate submission or retry overspend — high | Workflow-scoped keys bind action inputs. The reducer checks inherited credit and recorded decisions. [Identity](../../crates/ak-store/tests/actions.rs), [retry](../../crates/ak-store/tests/retries.rs) and [race](../../crates/ak-store/tests/retry_races.rs) tests exercise concurrent writes and reopen. | A new workflow or action ID expresses new intent. Callers must retain IDs when retrying submission. |
| Cancellation hides an outcome — high | Pending and delayed work stops. A known result survives a racing request. An unknown non-idempotent effect still requires reconciliation. [Cancellation tests](../../crates/ak-store/tests/cancellation.rs) cover all three cases. | A successful request can return a prior terminal result. Read the resulting run state. Cancellation cannot undo an effect. |
| Invalid history drives execution — high | Open replays the journal and checks each checkpoint body against its committed prefix. [Snapshot tests](../../crates/ak-store/tests/checkpoints.rs) reject missing, swapped and extra rows and preserve later claims. | Detection of inconsistent rows provides no authentication against someone able to replace the whole database. Protect the file and its backups. |
| Resource exhaustion blocks progress — medium | The CLI bounds scripts at 64 KiB. The store limits outstanding tasks to 256, active leases to 16 and snapshots to 256 per database. [Queue](../../crates/ak-store/tests/queue.rs) and [snapshot](../../crates/ak-store/tests/checkpoints.rs) tests cover capacity and settlement. | Optional checkpoints can be skipped at capacity. The v2 journal has a separate 65,536-row ceiling. A retry credit reserves no storage. Full scans add startup cost. |

## Findings tracked during development

- Earlier recovery logic rejected historical sibling claims recorded before
  the reconciliation barrier existed. The queue now accepts that historical
  FIFO sequence during replay and blocks new unsafe dispatch.
  `replay_preserves_pre_barrier_sibling_claim` exercises both paths.
- A typed failure arriving after cancellation could be lost. The reducer
  now preserves a known failure without spending retry credit.
  `late_known_failure_stops_without_consuming_retry_credit` covers both
  retryable and permanent reports.
- The last-credit race and optional checkpoint fallback now have regression
  coverage. At the snapshot limit the store can still commit a mock success
  and reopen it with the prior 256 snapshots intact.

## Evidence and limits

The local `cargo audit --deny warnings` run scanned 116 locked dependencies
against 1,728 loaded advisories and passed. `cargo deny check` passed its
advisory, ban, license and source checks. It warned about duplicate versions
of `windows-link` and `windows-sys`. These results apply to that lockfile
and advisory database snapshot.

The process tests stop real database owners. The injected clock can pause
inside an open write transaction before its mutation. Other stops occur
after a durable call returns. This checks committed prefixes across process
death. Torn writes, power loss, hostile filesystem replacement, distributed
leases and live external operations remain outside the tested model.
