# ADR 0017 — Tool contracts, policy decisions and durable approval

**Proposed for [#50](https://github.com/badasync/agentkernel/issues/50).** This is a design decision for review. It enables
no provider, network access, credential use, shell or external action.

## Context

A model may suggest a tool call. Neither the suggestion nor an operator's
earlier approval proves the next attempt is authorized. Arguments can change,
a policy can be revoked, and a crash after sending a request can leave no
local result. The [Mission 03 proposal](../reports/MISSION-03-PROPOSAL.md)
and [security policy](../../SECURITY.md) require a default-deny boundary,
recorded decisions and explicit handling of uncertainty.

Use the existing event reducer and single writer. Preserve the contracts for
[fencing](0010-worker-fencing.md), [action identity](0011-action-identity.md),
[recovery](0013-recovery.md) and [cancellation](0014-cancellation.md). ADRs
0015 and 0016 govern provider streams, journal encoding and budgets. Names
below describe proposed records. No existing mock history confers authority.

## Decision

### Validate a complete proposal

The first tool, `fixture.lookup` v1, reads a named in-memory fixture.
It accepts one bounded string key and returns a bounded typed value. It has
no file, process, network, environment or credential access. An unknown
key returns a typed failure. The test harness can exercise denial, approval,
cancellation and uncertain outcomes without executing a real effect.

A local registry pins each tool ID and version to an implementation, input
and output schemas, effect class, allowed resource kinds, destination and
credential scope, cost bounds, and finite size, depth, duration, concurrency
and call limits. Missing declarations disable the entry. A registry change
creates a new revision. Never load code, select a credential, downgrade an
effect class or grant a capability from model-supplied metadata.

1. Accept tool suggestions only from a successfully settled provider attempt.
   Assemble and validate all parts before evaluating a call. Reject duplicate
   call IDs, incomplete JSON, duplicate or unknown fields, invalid encodings,
   excessive nesting, out-of-range numbers and ambiguous resource names.
   A provider call ID is a correlation value. The kernel owns action identity.
2. Decode into a versioned typed request. Apply explicit defaults, resolve a
   registry resource to its exact permitted target and freeze the result.
   Normalize only equivalences defined by that schema. Use a versioned,
   deterministic encoding with unambiguous field boundaries, ordered keys,
   explicit types and checked integer units. Reject unsupported values.
   Reordering equivalent fields must preserve identity. Changing an effective
   argument must change the request binding.
3. Compute a domain-separated SHA-256 digest over the canonical non-secret
   arguments. Bind the tool, schema and target separately in the action
   fingerprint. Retain the bounded, validated request needed to reconstruct
   the effect. Do not persist secrets or digests of secret values. Reject
   requests whose exact effect cannot be safely retained and displayed.
   Dispatch the frozen request without reparsing the model's text.
4. Commit `AgentTaskProposed` with the source attempt, action identity, typed
   request and effect binding. A duplicate with equal input returns its
   recorded state. Reuse with a different binding fails closed. A duplicate
   provider frame or replay cannot authorize or enqueue a second effect.

### Decide under a versioned policy

Only trusted local configuration supplies the effective principal, allowed
tools and destinations, policy revision and limits. Evaluate each tool call
individually. A narrow tool allowlist does not authorize sending the result
to a provider. Check that transfer separately against the data and destination
policy. The enforcement decision is a pure function of validated inputs and
the selected immutable policy, with no callbacks to models or tools.

| Decision | Durable consequence |
| --- | --- |
| Deny | Record a bounded reason code and stop this proposal. A grant cannot override a denial. |
| Require approval | Record an immutable request. Do not claim a lease, reserve spend or start an attempt while waiting. |
| Allow | Make this proposal eligible only within the recorded policy and budget. Recheck on dispatch. |

Missing context, unsupported capabilities, conflicting rules, evaluation errors
and missing policy all deny. Deny takes precedence over approval, and approval
over allow. No wildcard approval, batch approval or implicit approval on
timeout. Apply restrictive local limits even when a caller asks for more.
The first external effects, if separately approved for implementation, must
require human confirmation. There is no unrestricted shell mode.

### Bind one approval to one dispatch

Present the requesting principal, workflow, run, logical action, exact tool
and version, effect class, canonical arguments, target resource, destination,
maximum charge with currency and units, credential scope, expiry and policy
revision in trusted UI. Escape control and direction-changing characters.
Separate quoted untrusted content from those fields. Reject a display that
would truncate or conceal a material difference.

Use an authenticated local operator authorized for this action and scope.
Take identity from a trusted session. A typed name, a database row, a model
message or an environment flag alone cannot authenticate a person. A fixture
operator may approve fixture calls only. Live dispatch stays disabled until
operator authentication, revocation, clock trust and protection against
rollback of the authority store have independent review.

| Proposed record | Required binding and transition |
| --- | --- |
| `PolicyDecided` | Link the proposal to its principal, effective effect binding, registry and policy revisions, decision and reason code. |
| `ApprovalRequested` | Link one fresh request ID to that decision and the full displayed scope, including the normalized argument digest and exclusive expiry. |
| `ApprovalResolved` | Accept one authenticated grant or denial for this pending request. Record the operator, exact request binding and decision time. A grant is single-use. |
| `ApprovalRevoked` | Invalidate the pending request or unused grant. Record the authorized actor and reason. Never erase an earlier consumption. |
| `DispatchCommitted` | Reference the valid decision and, if required, consume its matching unused grant together with a new attempt, budget reservation and dispatch intent. |

Store the canonical request once under the request limit in ADR 0016.
Keep each control record within 4 KiB using immutable proposal references
and the corresponding digest. Reject oversized records before commit.
Record these links in the journal under the existing run, task and action.
An identical repeated decision returns the recorded result. Conflicting
resolutions fail. Policy or registry changes, cancellation, expiry, changed
scope or a new run invalidate unused authority. Decisions and grants do not
transfer to a child run. A retry needs a new decision and, when required, a
fresh approval. A denied request cannot be revived by retrying the same ID.

### Order authorization, I/O and settlement

The writer serializes effective policy and registry revisions, approval
changes, cancellation, budget reservations and dispatch. If the current
revision cannot be established, stop. Perform no network calls, operator
interaction or arbitrary callbacks in a transaction.

1. Rebuild the proposal from the validated prefix. Check the active run,
   current lease, fence and attempt eligibility, no cancellation or unresolved
   outcome, trusted UTC strictly before all deadlines, matching policy and
   registry, current operator authority, digest, destination and all caps.
   Fail closed on clock uncertainty. A stale or invalid grant cannot be spent.
2. In one immediate transaction apply `DispatchCommitted`. Reserve the
   worst-case bounded cost, consume any grant and record the attempt before
   the effect. If storage or budget admission fails, none of these changes
   commit. A lost commit response requires reading the journal. Only the
   worker receiving fresh commit confirmation may start this invocation.
3. Release the writer. Call the pinned adapter once with the frozen input and
   least authority. Recheck the destination at the actual access boundary.
   Abort before sending if a changed permission, cancellation or expiry is
   observed. A later revocation cannot retract an already dispatched request.
   Disable hidden transport retries and automatic redirects.
4. Validate and bound the result, redact before recording and revalidate the
   lease and exact attempt at settlement. Record a typed success, known
   failure or unresolved outcome. Return only permitted result fields to the
   model as untrusted data. Do not promote output to instructions.

The reducer rejects impossible transitions, reused grants, mismatched scope
and double settlement. Checkpoints derive from the verified journal prefix.
Reopen and offline replay verify recorded decisions and links without
consulting today's credentials, tools, policy files, clock, RNG or network.
Live resume separately checks current authority. Journal data alone cannot
recreate a dispatch permission.

### Crash and cancellation outcomes

| Last durable evidence | Permitted response |
| --- | --- |
| Pending request or unused grant | Resume review or revalidate eligibility. Cancellation invalidates pending authority. |
| Committed start with proven no effect | Settle the exact attempt with evidence. Any permitted retry consumes new authority and retry credit. |
| External start with missing, late, conflicting or unverifiable result | Record `OutcomeHeld`, preserve uncertain reservations and block further dispatch. Never automatically repeat an ambiguous external effect. |
| Known result | Settle once locally, retain the result through cancellation and suppress duplicate dispatch. |
| Held outcome | Require an authorized operator's `AgentReconciled` decision for the exact attempt with a bounded evidence reference. A decision permitting retry cannot bypass a new policy check, approval, budget or cancellation. |

A remote idempotency key can aid reconciliation. It cannot by itself establish
the outcome. Fencing protects local commits. It cannot guarantee exactly-once
external execution or prove that a cancelled request stopped remotely.

## Consequences and verification

The extra durable decisions consume storage and can pause work indefinitely.
This is preferable to treating a lost response as permission. Enforce bounded
queues, explicit admission limits and sufficient journal capacity for the
worst-case attempt before external dispatch. Disk or process failure after
dispatch still requires conservative recovery.

Reject direct model-to-tool execution, reusable bearer grants and mutable
approval flags stored outside the journal. They would permit context changes
or restart to bypass the original decision.

Before accepting an implementation, run the negative cases in the
[threat model](../threat-model.md), including competing consumers, policy
replacement, child runs and process termination around commit and settlement.
Prove denied calls make zero adapter invocations, exactly one racing writer
can consume a grant, and replay of v1, v2 and new fixtures remains offline.
Live capability, authentication and isolation decisions require separate
review. Physical actuation is outside this design.
