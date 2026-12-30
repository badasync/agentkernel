# ADR 0003: redb transactional event store

Status: Accepted

## Context

M1 needs an embedded, local-first store with transactions and no native database server. redb 5.0.1 is Rust, licensed MIT OR Apache-2.0, supports stable Rust 1.90, and provides immediate-durability commits and file locking.

## Decision

Use redb tables for metadata, ordered event envelopes, global event IDs, and derived run heads. The key is canonical run UUID plus zero-padded sequence. Validate the full prefix and incoming batch inside one immediate-durability write transaction. Update the run head in that transaction to detect tail truncation. Rebuild state from events on reads. Enable integrity-on-open and verify all table mappings in both directions. Use `ReadOnlyDatabase` for query commands.

## Consequences

No server or C/C++ database dependency is required. Full verification favors correctness over scale: open reads the whole file and verification uses memory proportional to the database. redb enforces writer exclusivity and supports separate read-only handles. Future scale work may add range reads, snapshots, and verified projections after benchmarks; migrations require new explicit format versions.
