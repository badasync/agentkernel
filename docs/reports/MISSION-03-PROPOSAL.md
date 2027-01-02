# Mission 03 proposal — Providers and controlled tools

**Historical proposal.** See [the architecture decision](../adr/0018-agent-composition.md) for current scope and adapter priorities. This document grants no permission to implement adapters,
call a service, spend money or execute an external tool. The local mock path
remains the default. Mission 02 replay must keep working offline.

## Boundaries

| Component | Proposed responsibility |
| --- | --- |
| `ak-core` | Provider-neutral requests, stream records, tool proposals, decisions, approvals, usage and pure event reduction |
| `ak-runtime` | Live orchestration, policy evaluation, budget reservations, deadlines and cooperative cancellation |
| Optional Rust adapters | Translate one provider or typed tool protocol, enforce byte limits and return typed results |
| `ak-store` | Commit intent, reservations, authority, results and reconciliation with existing lease and attempt checks |
| `ak-cli` | Inspect costs and pending decisions, grant or deny a specific request, and explicitly opt into live operation |

The dependency direction stays inward. The reducer receives recorded data only.
Provider credentials belong to a local secret resolver outside the journal.
Adapters receive scoped credentials only at dispatch. Disable implicit SDK
retries so the durable scheduler owns retry accounting.

## One request through the system

1. **Validate capabilities.** A provider advertises supported models, streaming,
   tool proposals and usage reporting. A typed request carries a model reference,
   bounded messages, output limit and allowed response modes. Reject unsupported
   options before admission. A scripted adapter supplies fixtures. A first live
   adapter, provisionally Kimi, requires a separately verified protocol and ADR.
2. **Reserve before dispatch.** Check policy, active run, lease, deadline and
   per-provider concurrency. Atomically reserve input and maximum output tokens
   and worst-case cost against the workflow. Store the price revision, currency
   and integer minor units or finer fixed units. Reject unknown prices under a
   hard cap, arithmetic overflow and insufficient balances. Carry reservations
   across retries and continuation runs. Limit each attempt and the whole workflow.
3. **Record intent and stream.** Commit the sanitized request and attempt before
   opening a connection. Use a bounded stream of ordered deltas, usage updates,
   structured tool proposals and one terminal result or typed error. Apply
   backpressure, idle and total deadlines, and per-frame and aggregate byte
   limits. Buffer secrets across chunk boundaries before redaction. Persist only
   validated, redacted frames with sequence numbers. Never dispatch partial tool
   arguments. Treat a truncated stream as incomplete.
4. **Settle once locally.** Revalidate the fence and attempt when committing
   provider request ID, finish reason, usage and remaining reservations.
   Duplicate usage reports cannot charge twice. If billing is uncertain after
   a disconnect, hold the reservation until reconciliation. A client-side
   cancellation cannot guarantee the provider stopped or refunded a request.
5. **Schedule safely.** Classify known validation and authorization failures as
   permanent. A known rate-limit rejection updates a persisted provider cooldown.
   Interpret relative or absolute Retry-After using the recorded receipt time.
   Never dispatch before that floor. If it exceeds a deadline or allowable
   delay, stop or defer for explicit intervention. Apply Mission 02 jitter and
   workflow credits to eligible retries. Unknown outcomes require a verified
   provider idempotency contract or explicit reconciliation before redispatch.

## A model may propose an action

Treat model output as untrusted. Resolve a versioned tool from a local registry,
validate typed parameters, then evaluate default-deny policy over the principal,
workflow, resource, effect class, budget and policy revision. Disallow arbitrary
shell commands. Start with a bounded read-only fixture. Require a separate
security review of filesystem containment, redirects, endpoint allowlists,
credential scope and isolation before admitting any live capability.

Record allow, deny or approval-required with the policy version and reason.
An approval must bind the requesting principal, authenticated operator,
workflow ID, run ID, logical action ID, tool version, normalized argument
digest, destination, spending ceiling, expiry and policy revision.
Show the precise effect to the operator. A change invalidates the grant.
Recheck policy and cancellation under the writer and consume the
grant with durable dispatch intent. A stale worker cannot consume another grant.
A lost result leaves an unresolved attempt. Do not infer that the external
effect failed. Record the operator's decision and supporting reference before
continuing. Redact and bound tool output before adding it to history or context.

## Acceptance before enabling live use

- Specify event versioning, capability negotiation, budget units and trust
  boundaries in reviewed ADRs. Preserve v1 and v2 fixtures and fail closed on
  unsupported records. Replay recorded deltas, decisions, usage and outcomes
  without adapters, secrets, clocks, network access or randomness.
- Test scripted streams split at every byte boundary, malformed tool arguments,
  missing terminal frames, concurrent reservations, duplicate billing updates,
  clock shifts, cooldowns, cancellations, stale grants and policy changes.
  Verify that a child run rejects an unused parent approval for the same
  action and that changing one argument invalidates an otherwise valid grant.
- Kill subprocesses before and after reservation, dispatch, approval consumption
  and settlement. Verify that restart cannot reset a cap or reuse authority.
- Require independent security review and the existing platform matrix.
  Keep any live smoke test separately authorized, opt-in, bounded and outside
  default CI. Decide operator authentication, pricing provenance and supported
  provider idempotency guarantees before selecting the first live adapter.
