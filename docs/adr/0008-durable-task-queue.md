# ADR 0008 — Durable task admission and first claim

Status: Accepted on merge

Issue: #15

## Decision

Keep v1 event tables and their APIs unchanged. The first successful task submission adds an append-only `execution_events` table, writes `metadata.execution_head` and advances `store_schema_version` to 2 in one immediate-durability commit. Older binaries reject the new store version. Version 1 databases remain readable without conversion. Legacy list, read and replay operations address only legacy runs.

The journal uses contiguous global ordinals starting at one. Each row holds a v2 execution event with a per-run sequence, causal predecessor and payload digest. Submission creates and starts a root run if necessary. One root owns each workflow. Repeating an identical task identity returns its current state. Rebinding a task, sharing an action between tasks in one run, or crossing schema identities fails. These checks do not substitute for parameter-aware idempotency in #18.

Rebuild task ownership, per-run projections and FIFO order from committed events at open. Reject gaps, head disagreement, duplicate event IDs, invalid transitions and claims out of order. There is no independent queue file or channel to reconcile. Keep the verified indexes under a mutex. Writers acquire the redb writer before the mutex, move the indexes into the operation, and restore them only after commit. On failure, reload from committed history on next access.

Claiming samples UTC under the writer lock. The oldest ready task receives a fresh lease token, worker identity, initial fencing token 1 and a 30-second expiry. Record the claim before returning. If the response is lost, inspect task state. Expiry alone cannot trigger another claim. #16 owns renewal, stale-worker recovery and fenced worker writes. No task execution occurs in this slice.

## Bounds and trade-offs

At most 256 outstanding tasks, including leases, are admitted per database. Until settlement is implemented, claims retain capacity. A journal has at most 65,536 records of 1 KiB each. These are admission limits, independent of the bounded storage worker channel. Larger snapshot bodies belong in separate tables in the same write transaction. Reopen time and index memory grow with history within these limits. The local database and checksums do not authenticate malicious rewrites.
