# ADR 0016 — Durable agent state, reservations and recovery

Accepted on merge for [#50](https://github.com/badasync/agentkernel/issues/50).
Extends ADRs 0008–0014. [ADR 0015](0015-provider.md) defines the provider
protocol and [ADR 0017](0017-tool-authority.md) defines tool authority. This decision specifies the storage contract.
It enables no service, spending or external execution.

## One ordered history

Keep the v2 `execution_events` journal, global ordinals, per-run sequence,
causation, digests and immediate redb commits. Add a typed
`ExecutionPayload::Agent { event: AgentEvent }` with an explicit agent
format version. Reject unknown versions, kinds and fields. Do not change
the serialized form or validation rules of historical mock events. An
older reader must reject an unrecognized event. Keep v1 tables unchanged.

`ak-core` extends `ExecutionProjection` with optional agent data. Its task
states, attempts, leases, fences, cancellation, retry balance and run
settlement remain authoritative. Agent data adds the immutable plan and
limits, ordered message and result references, current step, tool-call
binding, stream cursor, pending authority and accounting. Derive status
from this projection. No separate mutable conversation, job or billing
database participates in recovery.

`ak-store` applies the same reducer during admission and open. Its
`Queue` also checks cross-run identities, parent balances, global claim
order, provider capacity and cooldown in journal order. Publish updated
indexes only after commit. On aborted writes discard speculative indexes
and rebuild from the committed prefix. No lock or transaction crosses
adapter I/O, a human wait or an async suspension.

### Run and action identity

1. Create a root with `RunCreated`, `RunStarted`, `RetryConfigured` at
   sequence 3, `AgentConfigured` at 4 and the first `AgentTaskProposed`
   in one transaction. Record model and tool capabilities, revisions,
   workflow limits, initial balances and a bounded initial context.
   An existing mock run cannot become an agent run.
2. Bind each task exactly once to a typed model request or validated tool
   call. Retain `(WorkflowId, ActionId)` as the deduplication key. Compare
   the versioned canonical action kind, principal, destination, model or
   tool version and normalized semantic input before returning an existing
   task. Reject a conflicting binding. Exclude retry timing, run and
   attempt IDs from the semantic fingerprint. The same equivalence must
   hold before and after sanitization. Reject unrecordable inputs whose
   distinctions would be lost. Credentials are never action parameters.
3. Allow one active step per agent, with at most one complete tool call
   at a time. Persist a new logical action ID and a unique source position
   (predecessor event and call index) for each successor. A retry reuses
   the task and action with a fresh `AttemptId`. This ID identifies one
   invocation. A tool task references one kernel call ID in a complete
   model response. Provider request and call IDs are correlation metadata
   only. A lost submission reply
   requires lookup by the original IDs. Never generate a replacement
   step while an earlier position may already be committed.
4. Resume the same run. Only the current completed parent may acquire a
   child. Copy the root identity, context references, limits, deadline,
   step and retry balances, token and cost totals from the verified parent.
   Check equality on write and reopen. A child cannot spend a parent grant,
   change currency, erase a debit or inherit an unresolved attempt.
   An identical duplicate alone creates no child.

### Bounds and checkpoint compatibility

Keep the 65,536-row journal, 256 outstanding tasks, 16 active leases and
256 tasks per run. Legacy rows retain the 1 KiB encoded limit. Agent rows
have a 96 KiB encoded envelope limit. Enforce an additional 16 MiB per
database for the sum of `max(encoded_row_bytes - 1024, 0)` across agent
rows. Check the outer limit before decoding, then the exact kind-specific
limit before admission and on open. A canonical request is at most 64 KiB.
Normalized frames are at most 4 KiB each, 256 frames and 256 KiB per
attempt. Limit other control bodies to 4 KiB. Treat initial context and tool arguments
as request data. Use event references to
avoid repeating content. Measure encoded UTF-8 bytes including escaping.
Reject oversize data before persistence.

Before admitting work reserve journal capacity for its mandatory closure.
Compute outstanding worst-case rows and bytes from active steps. Include
cancellation, a bounded hold, an operator resolution and a terminal marker.
Check every writer, including mock writes and checkpoints, against that
reserve. A new dispatch must also fit its maximum stream and settlement.
Bound renewal records by the attempt time limit and renewal cadence.
Each append consumes or releases only its own allowance. On insufficient
space refuse new work, stop optional snapshots and retain the ability to
record a bounded failure or unresolved outcome. This covers logical limits.
Physical disk errors still require recovery from committed history.

Keep canonical schema-1 checkpoint bytes for existing runs. Agent runs use
schema 2 with the same prefix cursor, task maps and retry counts plus agent
step, ordered context references, in-progress frame sequence, authority
references, price revision, spent totals and open reservations. Store
references to committed events instead of prompts or grants. Enforce the
existing 1 MiB snapshot limit and 256 snapshots per database. Derive the
snapshot under the writer and commit body and marker together. Recompute
the expected digest at the recorded prefix and verify all bodies on open.
Later events win. Rebuild shared provider limits from global history,
never from a single run snapshot. A full snapshot table cannot block a
known outcome.

## Atomic transitions

| Input or event | Writer and reducer contract |
| --- | --- |
| `AgentTaskProposed` | Admit one complete intent and bind its typed task. Untrusted model output alone grants no execution authority. |
| `PolicyDecided`, `ApprovalRequested`, `ApprovalResolved`, `ApprovalRevoked` | Apply ADR 0017. Pending approval holds no lease. Denial stops dispatch. Recheck policy and the exact grant at use. |
| Claim and renew | Preserve the 30-second renewable lease. Choose the first eligible task in scope. Distinguish agent-aware claims from historical mock claims. Reject all mock start, finish, retry and reconciliation paths for an agent task. |
| `DispatchCommitted` | Under the current lease atomically validate ownership, cancellation, deadline, policy, cooldown, available capacity and budget. Allocate a fresh attempt, reserve credit, consume any required single-use grant, mark in flight and commit before invoking the adapter. |
| `FrameRecorded` | Require the current lease, attempt and next contiguous frame sequence. Accept only validated sanitized records. A duplicate with identical identity and content is a readback. A conflicting duplicate, gap or post-terminal frame fails. Partial arguments cannot enqueue work. |
| `AttemptSettled` | Validate the terminal result, usage, known effect and attempt. Commit accounting and either a retry decision, successor intent or final outcome. Append any admissible checkpoint and run settlement in the same transaction. |
| `OutcomeHeld` | Preserve unresolved effect or billing evidence and the reservation. Mark the task ambiguous and block dispatch. |
| `AgentReconciled` | Bind authenticated evidence and resolution to the exact held attempt. Settle its balance once. Another attempt requires explicit authorization, remaining budgets and a fresh dispatch check. |

A worker mutation requires matching task, worker, lease token, fence,
current expiration, unexpired writer-sampled UTC and, after dispatch, exact
attempt. Maintenance operations instead prove the specific expired lease
or unresolved attempt and their own authority. Recheck these conditions
inside the write transaction. A heartbeat replaces the prior expiration.
Clock rollback never revives a superseded fence. A worker losing a reply
reads the committed task before deciding what happened. Reading a committed
dispatch does not confer permission to send it again.

For a successful intermediate step, append its successor before evaluating
run settlement. This avoids completing an agent between model and tool
calls. Derive the next input from complete validated recorded content.
When a step limit, malformed proposal or admission error forbids a successor,
record the known usage and an explicit stop reason. Never discard a known
charge because the next step failed. Terminal replay requires a complete
run and no unsettled hold. Prefix inspection permits unfinished work.

## Monetary and token invariants

Use the attempt ID as the reservation key. Track input and output tokens
and integer nano-USD (one billionth of a US dollar) as separate unsigned
64-bit balances. A quote binds provider, model, price revision, billing
units, currency, rates, fixed fees and maximum request and response tokens.
For each priced component multiply in checked `u128`, divide by the quoted
unit size rounding upward, then sum with checked fees and narrow only after
validation. Reject zero divisors, overflow, unknown or stale prices,
unsupported currencies and unbounded work. Fixtures use explicit prices,
including an explicit zero for free work.

Persist separate input and output token ceilings per request, run and
workflow. Check `run_spent + run_held + requested_maximum <= run_cap`
for each token dimension in the same transaction as the workflow check.
A child starts with zero run usage under the inherited run ceilings and
retains the parent's workflow totals. A resumed run retains both sets of
counters. Reconstruct both from reservations and outcomes. Never reset
workflow limits at a continuation boundary.

Record the estimated input, estimator revision and conservative bound
at dispatch. Label local estimates, provider-reported usage and operator
adjustments distinctly and retain their attempt and evidence references.
Never infer a measured final charge from an estimate or partial frame.
Require explicit reconciliation for missing final usage.

For every workflow dimension require
`spent + outstanding reservations + requested maximum <= workflow cap`
and enforce the per-attempt ceiling. Reserve a conservative input bound
and the maximum permitted output before dispatch. Concurrent contenders
serialize at the writer. Count one logical step on proposal and
one invocation on dispatch. Model and tool attempts have separate
persistent maxima. Check and increment the applicable counter atomically.
Each retry consumes another invocation. Bound all three counters across
continuations. Apply the recorded price revision to
separately billable categories. Do not add cache or reasoning tokens to
totals that already include them. Record cumulative usage observations without
debiting per frame. Validate monotonicity and settlement against the
original quote. A final report moves the actual charge to spent and
releases only the proven unused balance. A verified no-charge rejection
releases the reservation. A duplicate terminal report cannot charge twice.

Missing, inconsistent or over-limit usage requires a hold. Preserve the
reported discrepancy, freeze further spending in that workflow and keep
the reservation until authoritative reconciliation. Record any confirmed
overrun as a breach and block new work. Never truncate a charge to fit a
cap. Retrying known failures does not erase prior spend. Each new attempt
needs a new reservation. Local admission limits cannot guarantee a remote
invoice amount.

## Provider scheduling

Key provider admission by a stable, non-secret provider and quota scope
within the database. Record the concurrency ceiling and accounting scope.
Reject conflicting configurations. Compute occupied slots from dispatches
without a confirmed terminal effect. Unknown remote execution keeps its
slot. A confirmed stop with uncertain billing may release the slot while
holding funds. A provider may be cooling down even when no task is waiting.

Record a known rate-limit rejection with receipt UTC, a typed relative
or absolute Retry-After, normalized floor and classification. Persist the
maximum of the previous cooldown and the new floor, even if this action
has no retries left. Round fractional waits up. Invalid or unrepresentable
floors stop automatic dispatch for the affected scope until explicit
resolution. A different workflow cannot evade the same quota.
Use a recorded positive profile backoff floor for throttling without a hint.
Record scope, reason, authority and time for an operator's resolution of a
blocked scope. Never clear a known unexpired floor through a new run.

Only a proven transient failure before sending or a confirmed retryable
rejection is eligible for an automatic provider retry. For these cases, apply ADR 0012 full jitter with the accepted
sample and capped exponential delay. The earliest agent retry is the later
of that time and the provider floor. If the floor exceeds the allowed
delay or the result reaches the exclusive deadline, stop automatic retry.
Never clamp the floor downward. Preserve the original mock calculation.
Debit one workflow retry in the same commit as a scheduled time. Promotion
uses the stored time. Recheck current cooldown, concurrency and deadline
at claim and dispatch, including after a restart. A later cooldown can
delay a claim without spending another retry. If a lease became ineligible
before dispatch, relinquish it without starting an attempt. No SDK or
transport retry may bypass this accounting.

## Recovery and cancellation

- Before dispatch, requeue an expired unstarted claim only if still eligible.
  Preserve approval waits and future schedules. Expire overdue pending work.
- After dispatch, treat a missing terminal record, disconnect, truncated
  stream or lost worker as uncertain unless the exact local fixture proves
  the attempt safe to repeat and unbilled. Never automatically retry an
  ambiguous external operation. Preserve the evidence even when a deadline
  passes. Reconciliation requires the affected identity and evidence under
  ADR 0017. A repeated resolution cannot mutate a newer attempt.
- Apply ADR 0014 to queued tasks, scheduled retries and active workers.
  Cancel pending approval waits and invalidate unused grants. Signal active
  adapters cooperatively. A request does not prove a remote stop, undo a
  committed effect or release a reservation. Preserve known outcomes,
  prohibit successors and retries, and keep unresolved work visible.
- Replay uses recorded event order, timestamps, samples, policy decisions,
  prices and results. Never consult a live clock, random source, provider,
  tool, policy engine, credential resolver or network. Standalone run
  replay checks its recorded inputs. Only full-journal verification can
  also validate cross-workflow quota and parent relationships.

## Acceptance evidence required

Preserve v1 and legacy v2 fixtures, including checkpoint digests. Exercise
independent run and workflow exhaustion, model and tool invocation caps,
restart, child balances, lost usage, estimate provenance, concurrent
last-credit dispatch, duplicate usage, price changes, rounding,
overflow, continuation resets, mismatched grants and stale leases. Verify
shared cooldown across workflows, clock shifts and Retry-After beyond the
maximum delay. Test exhausted journal and snapshot capacity. Kill real
writers immediately before and after dispatch, frame commits, settlement
and cancellation. Reopen, compare the authoritative projection with pure
replay, and prove each reservation and grant was consumed at most once.
