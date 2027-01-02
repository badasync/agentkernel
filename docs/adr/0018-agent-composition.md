# ADR 0018 — Runtime composition and rollout

Accepted on merge for [#50](https://github.com/badasync/agentkernel/issues/50).
This decision specifies future behavior. It enables neither live requests nor tool execution.

## Responsibilities

The existing v2 journal already orders claims, attempts, cancellation, retries
and settlement. Extend that reducer. A second scheduler or writable conversation
database would need a distributed commit to keep those decisions consistent.

| Rust boundary | Ownership | Prohibited dependencies or authority |
| --- | --- | --- |
| `ak-core` | Serializable identities and records, checked budget arithmetic, bounded context, stream reducer, typed schemas and pure policy and approval checks | Network, redb and ambient inputs during reduction |
| `ak-store` | One redb writer, fenced admission, agent journal, reservation ledger, approval consumption, snapshots and verified reopen | Provider traffic and tool execution |
| `ak-runtime` | Provider and sink interfaces, mock, trusted registry, live policy evaluation, deterministic fixture executor and loop over a store trait | Database-specific state and arbitrary plugin loading |
| `ak-provider` | A single optional adapter crate for isolated HTTP dependencies, endpoint validation, secrets, TLS, wire protocols and error mapping | Direct database access and policy changes |
| `ak-cli` | Operator configuration, local identity, store adapter, explicit selection of mock or configured provider and safe output | Granting authority from prompts or stored responses |

The adapter crate depends on core and runtime. The CLI composes it through
an opt-in feature. Default verification exercises wire adapters with local
fixtures, including the enabled feature build once available. The kernel,
store, runtime and default mock CLI remain independent of provider libraries.
Separate agent, tool and policy crates add no independent trust boundary here.
Do not let a type representing a provider proposal implement tool authorization.

## Interface sequence

1. Parse a size-limited, versioned, deny-unknown-fields operator config.
   Require agent identity, provider profile, model, system instructions, goal,
   tool versions, exact permissions, policy revision, context policy, token and
   monetary caps, maximum steps, time limit and retry settings. Use JSON first
   to reuse the locked parser. Restrict live destinations and credential lookup
   to trusted local operator profiles. Record no secret values.
2. Persist the validated non-secret config, stable IDs and initial goal.
   Reject conflicting resubmissions. Recover context solely from committed
   records. Admit one step at a time. The scheduler selects eligible work,
   verifies its lease, reserves resources and records dispatch before I/O.
3. Invoke the provider outside the writer. Use the bounded, cancellable sink
   in [ADR 0015](0015-provider.md). A validated terminal answer can complete
   the run. A terminal tool proposal enters the policy boundary. No untrusted
   response can alter provider selection, approval state or registry scope.
4. Follow [ADR 0017](0017-tool-authority.md) for the fixture tool and
   [ADR 0016](0016-agent-journal.md) for atomic authority, spend, retries
   and recovery. While waiting for an operator release the worker lease.
   Only a committed result becomes a tool message. Carry its exact call
   reference into the next bounded model request. Stop on cancellation,
   exhausted limits, terminal answer or an unresolved outcome.
5. Reopen and replay use the same reducer. Replay may report retained
   partial content but never contacts a provider, authorizes work or consults
   clocks or randomness. Resume requires a fresh trusted operator context
   and the same effective profile and policy, or a recorded revision.

## Rollout and verification

The [dependency graph](../engineering/TASK-GRAPH.md) separates offline
contracts, durability, CLI, transport, three adapter reviews and integration.
Use independent worktrees. Serialize changes to the shared journal, manifests
and lockfile. No adapter may bypass admission or initiate automatic failover.
Treat the prior proposal's Kimi example as illustrative. OpenAI, Anthropic
and a restricted compatible profile are the initial targets.

Keep all existing commands intact. Add agent, approval, provider and tool
command groups only with working implementations. Use existing database
selection, machine-readable output, actionable errors and nonzero failure
codes. Do not create a daemon. The local account owning the database is the
operator trust boundary. Multi-user authorization requires a separate design.

The acceptance run must show a goal, fixture call, policy decision, durable
result, model continuation, completion and matching offline replay. Also test
approval after restart, denial, cooldown, cancellation and killed subprocesses.
Report live verification separately. It requires a configured credential,
specific authorization, a reviewed destination and a bounded spend.
