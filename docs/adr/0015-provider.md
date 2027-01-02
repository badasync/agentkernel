# ADR 0015 — Provider interfaces, context and bounded streaming

Accepted on merge for Mission 03 [issue #50](https://github.com/badasync/agentkernel/issues/50).
Extends ADRs 0001, 0002, 0004, 0005 and 0010–0014.
Companion decisions 0016 and 0017 govern durable accounting and controlled tools.
This decision grants no permission to contact providers or spend money.

## Decision and ownership

Retain the local mock as the default. A scripted provider exercises the entire
contract offline. Model selection is explicit and scoped to an approved local
profile. A profile binds provider ID, exact model, adapter and protocol
revision, endpoint identity, credential scope, capability snapshot, price
revision and resource limits. No automatic routing, fallback or live discovery.

| Owner | Responsibility |
| --- | --- |
| `ak-core` | Versioned provider-neutral values, message validation, context selection, typed deltas, usage and pure reduction |
| `ak-runtime` | Provider port, scripted implementation, preflight, orchestration, backpressure, lease renewal, cancellation and deadlines |
| Optional `ak-provider` | Implement the runtime port with reviewed Rust HTTP adapters and private wire types |
| `ak-store` | Enforce the same reducer and atomically persist fenced attempts, ordered frames and accounting under ADR 0016 |
| `ak-cli` | Compose the runtime, storage worker and explicitly enabled profiles, render committed redacted output |

Keep runtime independent of HTTP and redb. Introduce the optional crate only
with working adapters. Its live transport must be absent from default builds
and disabled at runtime unless separately enabled. Preserve Rust 2024, MSRV
1.90, locked dependencies and `#![forbid(unsafe_code)]`. Replay depends only
on recorded data. It never constructs an adapter, resolves credentials,
fetches prices, tokenizes with a live service or accesses a clock or RNG.

The runtime port has two operations. `capabilities` reads a local profile.
`start` accepts one validated request and a single-use dispatch context after
commit. It returns a cancellable, pull-based stream of typed updates and one
terminal result or typed failure. A buffered response follows the same
contract. A stream cannot schedule a retry, write events or run a tool.
HTTP libraries and vendor SDK types stay behind the port.

## Messages and context

Use one stable workflow-scoped message ID per committed message and one
kernel call ID per proposal. Preserve the provider's bounded call ID as data
for protocol correlation only. References bind workflow, source run,
committed event ID and block index. Resolve only against the verified prefix
of this run or its ancestors. Reject duplicate IDs, cycles, cross-workflow
references, missing content and conflicting reuse. A retry reuses its
immutable request and logical action ID with a fresh attempt ID.

- System instructions form a trusted, pinned prefix. Only trusted local
  configuration can author them. User content, model text and tool output
  retain distinct origins even when an adapter shares a wire role.
- A user message opens a group. An assistant turn contains visible text and
  at most one typed tool proposal. A matching tool result follows its
  proposal before another assistant turn. A final assistant response without
  a proposal closes the group. A denial can return a typed refusal to the
  model only when policy allows it. No fabricated results or orphan calls.
- Validate the whole history before selecting context. Reject invalid
  ordering, duplicate or mismatched results, unresolved proposals at model
  dispatch, unsupported blocks and attempts to smuggle system instructions
  through a role field. Preserve content as untrusted data.

A request selects one model, one response, a nonzero maximum output token
count, explicit streaming mode, bounded messages and allowed tool schemas.
Intersect requested capabilities with local policy and the pinned model
profile. Require support for every requested role, response mode, tool
shape, usage category, token bound and stopping condition. Reject unknown
requirements, unsupported settings and changed profile revisions before
dispatch. Never silently downgrade a request or substitute a model.

Apply the smaller of profile and kernel limits. Admit at most 128 selected
messages and 64 KiB of canonical request data, including tool definitions.
Use a versioned local counter or proven upper bound for the complete encoded
context, including role overhead and schemas. Check input plus reserved
output against the context window and each separate limit with checked
integer arithmetic. Reject unbounded estimates under a hard limit.

Default to `Reject` on overflow. Explicit `TruncateOldestCompleteGroup`
removes the oldest closed group and recounts until all limits fit. Protect
every system instruction and the active group, including the latest user
request and its entire tool chain. Never split a message, proposal/result
pair or UTF-8 character. Fail if the protected context alone exceeds a
limit. Selection changes only the outbound view. Record the source prefix,
ordered retained references, omitted group range, selection policy, counter
revision, bounds, computed counts and canonical request digest. Replay uses
those facts. Regenerating with changed content is a new logical action.

## Dispatch and stream

1. Validate the context, profile, policy and worst-case reservation. The
   single writer rechecks current lineage, lease, deadline, cancellation,
   cooldown and capacity. Commit `DispatchCommitted` with the sanitized
   request or verified references, attempt and reservation before any I/O
   to the provider. Timestamp events in UTC. Enforce the ADR 0016 limit of
   96 KiB for the entire encoded agent event, including its envelope. Other
   v2 payloads retain their existing limits. Never hold a transaction across
   an await. Async storage calls cross the bounded storage worker.
2. Resolve only the selected credential at dispatch. Pull the next update
   only when downstream capacity exists. Allow one outstanding frame write
   per attempt, bounded transport buffers and no unbounded producer queue.
   Renew ownership independently of reads. Enforce finite connect, idle and
   total timeouts within the workflow deadline. Heartbeats cannot extend
   the total limit. Cancel transport on lost ownership, cancellation or
   timeout. No SDK retries, reconnects or speculative parallel requests.
3. Incrementally decode UTF-8 and SSE, including split code points, CRLF,
   multiline data and partial JSON. Bound raw response bytes to 1 MiB,
   individual wire events to 64 KiB, event count to 4096 and JSON depth
   to 32. Count comments, ignored fields, keepalives and error bodies
   against byte limits. Disable compression or bound both encodings.
   Reject invalid identifiers, duplicate JSON keys, invalid indices,
   conflicting finish reasons, malformed data and unsupported semantics.
4. Normalize visible text, complete structured proposals and cumulative
   usage. Coalesce small deltas and split only text at UTF-8 boundaries.
   Cap encoded `FrameRecorded` bodies at 4 KiB, 256 frames and 256 KiB
   aggregate per attempt. Cap control and terminal metadata at 4 KiB.
   Reject oversized structured proposals atomically. Bound all intermediate
   buffers before allocation. Store limits may reject admission earlier.
5. Redact before hashing, persistence, logs or display. Carry a bounded
   unresolved suffix across text fragments so split registered secrets
   cannot escape. Buffer structured data until complete and recursively
   validate it. Reject secret-bearing arguments, identifier changes or
   redacted-key collisions. Discard hidden reasoning, raw headers, raw
   error bodies and unrecognized diagnostic fields. Exact-value redaction
   cannot protect arbitrary transformed secrets. Reject requests requiring
   unrecordable content for a future retry or continuation.
6. Sequence sanitized frames contiguously within the exact attempt.
   Acknowledge a write only after commit. Resolve a lost reply by reading
   the committed sequence and digest. Never append a conflicting duplicate.
   Expose only committed output, marking incomplete text as partial.
   No fragment grants authority. Only a complete, validated proposal from
   a successful settled turn may enter ADR 0017 policy evaluation.

A valid terminal response requires the protocol end marker, closed blocks
and a recognized finish reason. Distinguish ordinary completion, tool
proposal, length limit, refusal, content filtering, cancellation and failure.
A length limit or filter cannot authorize a tool. Missing terminal data,
unexpected EOF, malformed arguments or stream errors never imply success.
Reject duplicate terminal records and frames after settlement. Commit
`AttemptSettled` only for a known outcome with sufficient billing evidence.
Use `OutcomeHeld` for uncertain effects or charges and retain the reservation.
Recovery handles a crash before a terminal write through the same rule.
Cancellation closes local work without implying a refund or remote stop.

## Adapter profiles and primary references

| Profile | Required mapping |
| --- | --- |
| [OpenAI Chat Completions](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create/) | Use the model-supported instruction role, `max_completion_tokens` and a single choice. Collect indexed tool deltas, require a recognized finish and `[DONE]` for SSE. Request usage where supported. Accept the final empty choices array carrying totals. An interrupted stream can omit these totals. |
| [Anthropic Messages](https://platform.claude.com/docs/en/api/messages/create) | Use the pinned API version, top-level system field, user and assistant blocks, `max_tokens`, `tool_use` and correlated `tool_result`. Validate [stream ordering](https://platform.claude.com/docs/en/build-with-claude/streaming) from `message_start` through indexed block starts, deltas and stops to `message_stop`. Merge cumulative usage by category. An [error inside HTTP 200](https://platform.claude.com/docs/en/api/errors) is a failure. |
| Configured OpenAI-compatible endpoint | Pin a separate profile per endpoint and model. Require fixture evidence for supported fields, SSE termination, usage and tool behavior. [Ollama](https://docs.ollama.com/api/openai-chat-completions) illustrates a compatible route. [Kimi](https://platform.kimi.ai/docs/api/chat) documents model-specific reasoning fields. Disable turn types requiring hidden reasoning round trips. Compatibility never grants credentials, network permission or provider idempotency. |

Maintain typed usage counters for input, output and supported cache or
reasoning categories. Distinguish subsets from separately billable units.
Normalize incremental updates once. Cumulative updates replace prior
counts and cannot decrease. Missing usage differs from zero. Never bill
twice for repeated totals. Reject incompatible accounting profiles before
admission. ADR 0016 defines pricing, reservations and settlement.

## Failures and rate limits

A typed failure carries category, dispatch certainty, billing certainty,
safe status, optional sanitized provider request ID, receipt time and
validated retry hint. Separate invalid input, unsupported capability,
authentication, authorization, quota exhaustion, throttling, overload,
transport, timeout, protocol violation, cancellation and local capacity.
A status alone cannot prove a request was rejected without charge.
[OpenAI errors](https://developers.openai.com/api/docs/guides/error-codes)
and [Anthropic rate limits](https://platform.claude.com/docs/en/api/rate-limits)
distinguish throttling from billing or spend limits even under HTTP 429.

Only a proven unsent transient failure or known retryable rejection may
enter the durable scheduler. Invalid requests, denied access and exhausted
quota stop. Unknown execution or billing after dispatch requires explicit
reconciliation under SECURITY.md, including timeouts, interrupted streams
and lost responses. A provider request ID is correlation data only.

Parse [Retry-After](https://www.rfc-editor.org/rfc/rfc9110.html#section-10.2.3)
as integer delay seconds or an HTTP date against recorded UTC receipt time.
Use checked arithmetic and round waits up. Invalid or conflicting hints
block automatic retry. Persist the applicable cooldown and take the latest
of that floor, provider hint and budgeted jitter. Recheck at dispatch.
If the floor exceeds policy maximum delay or reaches the exclusive deadline,
stop automatic retry. Never shorten a provider floor to the Mission 02 cap.
Leave historical mock decisions unchanged.

## Isolation and acceptance

Only trusted local configuration may select an endpoint. Require an exact
allowlisted HTTPS origin, port and API path, verified TLS and destination
address checks at connection time. Reject userinfo, redirects, ambient
proxies, arbitrary headers, local and private destinations, link-local and
metadata addresses. The only HTTP exception is an explicitly enabled
local profile pinned to a literal loopback address, exact port and path.
Never resolve a hostname, forward production credentials or cross an
origin through that exception. A local service can still forward data
elsewhere. Apply the same outbound data policy and require an isolated
fixture with synthetic credentials for tests. Bind live credentials to one
origin and profile. Never forward them to another compatible endpoint.
Keep credential values outside serializable types, debug output and history.
No provider-hosted tools, arbitrary URLs, shell, live discovery or live
smoke tests in default CI.

Before enabling a profile, require versioned offline fixtures for each
mapping and failure class, byte-split streams, lost usage, duplicate totals,
partial calls, invalid order, exact limits, split secrets, backpressure,
lease loss, cancellation, stale profiles, context truncation, credential
isolation and deadline conflicts. Replay the same histories with adapters
absent. Verify v1 and v2 compatibility, platform CI, dependency and security
review. Use offline fixtures throughout verification. No paid testing.
Any future live exercise requires separate explicit authorization, a fixed
destination and a hard spending ceiling.
