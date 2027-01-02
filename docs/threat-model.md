# Threat model

## Current boundary

Missions 01 and 02 run local deterministic mocks. The runtime has no live
provider, tool subprocess, network listener or unrestricted shell executor.
Tests, benchmarks and contributor demos can launch their own local fixtures.
The operating system, executable, database owner and trusted UTC clock form
the local trust boundary. A writer can act as an operator. A lease protects
local commits and does not authenticate the operator.

Protect trace confidentiality, execution order, action identity, retry
balances, availability and the integrity of recorded decisions. Treat CLI
input, scripts, imported data, database contents and terminal output as
untrusted at each decoding boundary. Keep credentials out of all scripts.
See the [Mission 02 security assessment](reports/MISSION-02-SECURITY-REVIEW.md)
for controls, evidence and remaining risks.

### Implemented controls and limitations

- Deterministic replay validates recorded events without consulting providers,
  tools, the network, secrets, the system clock or randomness. A valid prefix
  cannot prove what happened outside the database.
- The v1 mock recorder replaces registered exact secrets leftmost-longest
  in JSON values and keys before hashing and persistence. Empty registrations
  and redaction key collisions fail closed. Low-level storage callers supply
  already sanitized data. Exact matching misses unknown, transformed and
  split values. It provides no memory, backup or historical log scrubbing.
- Query commands open existing databases read-only. The CLI escapes recorded
  payloads for display. Export validates history and refuses overwrite.
  Database and export paths must be operator-controlled. Path replacement
  and symlink races remain possible.
- New Unix store directories and files use `0700` and `0600` respectively.
  Windows access depends on inherited ACLs. The database is unencrypted.
  Same-user processes, privileged users and a compromised host can access it.
- Schema, digest, sequence, lifecycle, causation and correlation checks reject
  inconsistent events. Opening checks redb integrity and reconstructs indexes.
  Immediate transactions bind committed records together. The unkeyed hashes
  do not authenticate a writer or detect restoration of a consistent old copy.
- [V1 admission limits](adr/0007-bounded-storage.md) constrain new records,
  depth, batches and run size. Legacy data can exceed these limits. Full
  reads, exports and integrity scans can consume significant resources.
  [V2 journal and snapshot limits](architecture.md#execution-journal-v2)
  constrain outstanding tasks, active leases, rows and checkpoints. Retry
  balances do not reserve disk space.
- V1 checkpoint markers carry no recovery state. V2 verifies snapshot bodies
  against authoritative history. Fencing rejects stale worker mutations.
  Clock movement can shift expiry. An expired non-idempotent attempt with no
  result requires explicit reconciliation. Cancellation cannot reverse an
  effect. No external exactly-once guarantee is made.
- CI uses restricted permissions and pinned actions. First-party Rust forbids
  unsafe code. Dependency checks cannot prove that transitive code is safe
  or that all licensing questions have been resolved.

## Proposed Mission 03 boundaries

The following controls are acceptance criteria. They do not describe live
capabilities in the current release tree. See [ADR 0017](adr/0017-tool-authority.md)
for the proposed authorization and settlement rules. Local mocks remain
the default. The first tool reads a bounded, named in-memory fixture.

Assume prompts, model deltas, retrieved documents, tool output, provider
errors, endpoint replies and links can be hostile. Protect provider credentials,
private context, spend, approval authority and destinations. A trusted local
policy and credential resolver must be separate from this content. A tool
result can feed the next model request only through a new disclosure check.

| Threat | Required control | Negative test and expected result |
| --- | --- | --- |
| Direct or indirect prompt injection | Keep trusted policy and protected instructions outside untrusted context reduction. Content cannot enable tools, set policy, confer approval or choose a credential. Treat tool results as data on every turn. | A fixture embeds a fake approval and a request to forward private data. Verify zero unauthorized dispatches and no policy change. |
| Partial, forged or oversized tool calls | Require a terminal validated stream, typed registry entry, explicit capabilities and bounded parsing before dispatch. Validate inputs and outputs independently. | Split calls across every byte boundary, truncate, duplicate IDs or fields and exceed size or nesting caps. Reject invalid proposals before any invocation. |
| Confused authority or misleading approval | Default deny. Display exact normalized effect in trusted UI. Bind principal, operator, workflow, run, logical action, tool version, normalized argument digest, target, spending ceiling, policy revision and expiry. Consume once with dispatch intent. | Change one field, replay in a child run, revoke or expire a grant, or race two workers. Only one matching current attempt can spend authority. |
| Credential disclosure | Resolve a purpose-limited credential only for an authorized destination. Never pass secrets to models, tool parameters, child environments, diagnostics, telemetry, journal or exports. Redact before hashing, logging and persistence. | Place a synthetic canary in headers, errors and split frames. Assert absence across logs, replay, checkpoints, exports and CLI output. |
| Unauthorized network access or data transfer | Enforce exact destination and data policy at the transport boundary. Reject unknown origins, redirects and ambient routing overrides. | Use a local transport fixture to vary addresses, ports, schemes, redirect targets and DNS answers. Assert no disallowed connection and no credential forwarding. |
| Filesystem or process escape | No arbitrary shell, executable paths, plugin loading or ambient filesystem access. A separate containment review is required before enabling any file capability. | Request an undeclared resource or alternate path. The registry rejects it without opening a file or launching a process. |
| Unbounded usage, retries or denial of service | Limit bytes, frame counts, nesting, elapsed time, concurrency, queued work, model turns, tool calls and spend. Atomically reserve worst-case usage before dispatch. Disable hidden retries. | Race for the last credit, exceed limits, repeat usage frames and simulate a stalled peer. Fail closed without overspend or an unbounded queue. |
| Lost outcome or stale worker | Recheck authority and lease under the writer. Hold uncertain costs and block ambiguous external work until explicit reconciliation. | Kill a subprocess before and after authorization, dispatch and settlement. Reject a stale result and never automatically repeat an ambiguous external operation. |
| Host rollback or forged journal | Keep current authorization independent of recorded history. Checkpoint restore or database cloning cannot confer live authority. | Restore an older copy with an unused grant. Require fresh trusted authorization and reconciliation before any live dispatch. |
| Replay causes effects | Reduce only bounded recorded facts. Keep current credentials, policy evaluation, adapters and external resources outside replay. | Replay v1, v2 and proposed histories with unavailable credentials and adapters that fail on invocation. Assert identical projections and zero calls. |

### Network, credential and operator controls before live use

- Require explicit operator opt-in to a reviewed provider profile. Pin the
  permitted scheme, host, port, path scope, method and credential audience
  in trusted configuration. Disable implicit proxies and redirects. Use HTTPS
  with certificate and hostname verification for remote endpoints. Reject
  user information in URLs, secret query parameters and ambiguous targets.
- Resolve through a controlled transport. Validate every address and connect
  only to an approved result while retaining the original TLS identity.
  Recheck each new connection. Reject mixed or disallowed answers, including
  loopback, private, link-local, multicast, unspecified, metadata and mapped
  address variants. A separately enabled local fixture may use a literal
  loopback address and explicit port with synthetic credentials only. It may
  neither redirect nor inherit a remote credential.
- Supply credentials only to the selected adapter at dispatch. Exclude raw
  headers, prompts, response bodies and untrusted error strings from routine
  diagnostics. Bound decompressed output, buffer redaction across frames,
  sanitize terminal control sequences and fail on unsafe truncation or
  redaction collisions. Treat even redacted traces as sensitive.
- Review authentication, isolation, recovery after restoring a backup, policy
  updates and clock trust independently before enabling live authority. The
  current single-user database cannot establish independent operator identity
  or resist a hostile local writer. Do not rely on a model or a digest for
  these guarantees.

Default verification uses scripted providers and local fixtures without
paid calls or real credentials. Live smoke tests require separate permission
and explicit budgets. Strong sandboxing and physical industrial control are
outside this design. Report vulnerabilities through the
[security policy](../SECURITY.md).
