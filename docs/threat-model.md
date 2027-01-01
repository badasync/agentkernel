# Threat model

## Security boundary

Mission 01 is a single-user, local, mock-only recorder. Assets are registered secret values, event ordering and integrity, replay correctness, local filesystem contents, and CLI availability. Trust boundaries are CLI/environment input to the runtime, redacted payloads to redb, potentially corrupted storage back to validation, and stored strings to terminal or JSONL output.

There is no direct remote provider or external tool attack surface. Prompt-injection-driven side effects, SSRF, malicious tool execution, approval binding, and duplicate external outcomes become executable concerns only in later milestones. Physical industrial machine control is outside scope.

## Implemented controls

- No live provider, external tool, process-spawning, or shell implementation exists.
- The replay function has no provider/tool, clock, random, environment, or mutable-store input.
- The demo's registered canary is redacted recursively from strings and nested JSON before hashing or persistence.
- Redaction is case-sensitive and leftmost-longest across string values and JSON object keys; empty secrets are rejected and replacement markers are not reprocessed. A key collision after redaction aborts recording before persistence.
- Schema, digest, sequence, run, correlation, causation, lifecycle, and terminal checks fail closed.
- Immediate-durability transactions make event, event-ID, and run-head updates atomic.
- Run-head and bidirectional index verification detect tail truncation, orphaned events, and damaged ID mappings. Integrity-on-open verifies committed redb page checksums; its whole-file cost is accepted for M1.
- Query commands open existing databases read-only and do not create missing files.
- Human payload and objective output uses JSON string escaping.
- Export validates before output and refuses to overwrite an existing destination.
- Newly created Unix store directories use mode `0700`; newly created database files use `0600`.
- CI uses read-only permissions by default and commit-SHA-pinned actions.

## Limitations

- Exact-value redaction misses unregistered secrets, encoded or transformed values, split values, and derived credentials. It does not scrub memory, source configuration, old exports, backups, or preexisting logs.
- Low-level `EventStore` callers are responsible for supplying already-redacted envelopes. The runtime's recording path is the redacting boundary in this milestone.
- Payload digests are unkeyed and cover payloads only. They do not authenticate events, detect every metadata edit, or resist a malicious local writer who recomputes hashes.
- The database is unencrypted. Filesystem permissions do not protect against root, a compromised OS, or another process with the same user's authority. Windows ACL behavior relies on the containing user profile.
- Database and export paths are operator-controlled. Symlink and path-replacement races are not fully mitigated. Do not use untrusted directories for sensitive traces.
- There are no event-size, nesting-depth, run-count, or export-size limits. Large hostile databases can consume substantial memory and CPU because reads and exports are fully materialized.
- Replay determinism applies to the recorded, redacted projection, not to future live models or external systems.
- A valid nonterminal prefix is inspectable but cannot establish whether an external operation occurred. M1 has no external operations and no resume implementation.
- Checkpoint markers do not provide recovery, reconciliation, exactly-once execution, or side-effect guarantees.
- Audit and license tools do not prove dependencies are vulnerability-free or legally reviewed. First-party `unsafe` is forbidden, but transitive Rust and system-library internals require continuing review.

## Future security gates

M2 must test crash points around durable intent and outcomes and must never automatically repeat an ambiguous external effect. M3 must use default-deny policy, explicit allowlists, bounded tools, network restrictions at execution boundaries, and approvals bound to run, action, normalized argument digest, principal, and expiry. Strong sandboxing and industrial actuation require independent designs and reviews.

## Durable execution

The [Mission 02 security review](reports/MISSION-02-SECURITY-REVIEW.md)
covers leases, retries, operator authority, cancellation and unresolved
effects. The database owner is trusted to reconcile ambiguous attempts.
A lease protects local writes. It cannot undo effects or fence a remote
system. Keep scripts and outputs free of credentials.
