# ADR 0009 — Snapshot integrity

Accepted on merge for #17.

A scheduler checkpoint captures a validated running prefix. Its cursor is the
last event ID. Its marker follows that sequence and commits to the canonical
schema-1 JSON body with SHA-256. The storage worker derives the body itself.
A caller cannot submit worker progress or substitute a projection.

Use a separate redb table in the same immediate transaction as the marker.
Limit snapshots to 1 MiB each and 256 per database. There is no eviction.
Reject failed admissions atomically. Rebuild the projection from the journal
on open, recompute each marker at its prefix, then verify every body and row
count. A missing, contradictory or extra snapshot prevents opening the store.
This favors full validation over faster startup. Later events remain authoritative.

The current run budget admits 256 distinct steps. Only queued and leased tasks
exist at this stage. Completion references and retry state are empty, with zero
retry allowance. Future settlement and retry events must derive those fields
from history and keep historical marker digests stable. The v1 flight recorder
continues to use its original marker-only format.
