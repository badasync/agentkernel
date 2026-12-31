# ADR 0007 — Bounded storage operations

Status: Accepted on merge

Issue: #13

Extends [ADR 0003](0003-redb-storage.md) and [ADR 0006](0006-durable-execution-architecture.md).

## Context

A sequence of single-event appends previously replayed every preceding event on each write. Opening a database retained all decoded events and a second global ID index. A durable worker needs bounded requests without changing v1 tables or the synchronous `EventStore` trait.

## Decision

Keep integrity-on-open and inspect every run in a single read transaction. Reduce one ordered prefix at a time. Check the canonical key, envelope, digest, lifecycle, committed head and exact ID-to-run mapping. Per-run uniqueness and the unique indexed owner for each ID prove the visited IDs are distinct. Equal event, ID and summed head counts then exclude orphan rows. Memory for reduction scales with the largest run. This still scans the database and incurs indexed lookups per event.

Cache only the last successfully appended projection and encoded byte count in the exclusive writer. Move the cache entry into the write operation only when run ID and recorded head match. On a miss, validate the full prefix. Apply the encoded batch, enforce global ID uniqueness and update the head in one immediate-durability transaction. Publish the projection after commit. Drop speculative state on error. Consecutive writes to one run avoid prefix replay. Alternating runs can still require quadratic cumulative work. A retained projection relies on exclusive ownership, immutable history and redb integrity. It cannot detect out-of-band file edits while open. Full reads and reopening revalidate history.

Use the existing run index for exclusive-cursor pages of IDs and heads. Read event pages by sequence and recheck keys, ID mappings and digests. Each page has its own snapshot. Later appends may appear on later pages, and newly inserted IDs before the cursor are skipped. Stop on an empty page because a byte limit can shorten a page. Keep full reads and lists for compatibility. Rich summaries would add schema and consistency obligations. Streaming JSONL export needs a stable snapshot and validation before any output under ADR 0004. Leave the existing CLI export intact until that boundary can be maintained.

## Limits

| Operation | Limit |
| --- | --- |
| New encoded event | 1 MiB |
| Tool input or output | 32 edges from the JSON root |
| Checkpoint reference | 256 UTF-8 bytes |
| Append batch or event page | 256 events and 4 MiB encoded |
| Run after append | 100,000 events and 64 MiB encoded |
| Run index page | 256 entries |
| Waiting commands | 1–16, configured at open |

These are admission rules, not measured throughput or process memory guarantees. Legacy v1 histories above these limits remain readable via full reads. An oversized legacy row may not fit a page. Decoded values, projections, allocator overhead and outstanding responses require additional memory. No snapshot payload exists in v1. Issue #17 must bound snapshot bytes before persistence and decoding, separately from the event reference.

## Worker boundary

`StorageWorker` owns one thread from open through database drop. Only append and page commands cross a bounded Tokio channel. Callers encode bounded rows before submission. The worker performs all redb operations synchronously, returning one-shot replies. Queue saturation rejects new work immediately. Dropping a response cannot revoke an accepted write. Check the committed head before retrying uncertain outcomes. Shutdown drains accepted requests and waits for lock release. The synchronous CLI keeps its existing API. New async execution paths must use the worker.
