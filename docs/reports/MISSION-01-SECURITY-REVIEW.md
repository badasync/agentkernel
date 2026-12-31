# Mission 01 Security and Architecture Review

**Status:** `CONDITIONALLY VERIFIED` (internal Phase A closeout review complete; **final comprehensive independent-review gate remains BLOCKED by provider rate limits**)  
**Date:** 2026-12-31  
**Scope:** `ak-core`, `ak-store`, `ak-runtime`, `ak-cli`, `deny.toml`, `Cargo.lock`, `.github/workflows/`, `docs/threat-model.md`.

> **Review Independence Disclosure:** Earlier independent review passes completed during Mission 01 (including a targeted canonical-UUID index review with no remaining high/medium defects in that change). The **final comprehensive independent-review gate** was blocked by provider rate limits and has **not** completed. The findings below reflect a focused **internal same-session** source audit performed during Phase A closeout; it does **not** substitute for the blocked independent review.

## Architecture & Trust-Boundary Verification

1. **Crate dependency direction:** Verified clean. `ak-core` has zero workspace dependencies. `ak-store` and `ak-runtime` depend only on `ak-core`. `ak-runtime` has no `redb`, HTTP, process-spawning, or external tool dependencies. `ak-cli` is the sole composition root.
2. **Unsafe code posture:** Verified `#![forbid(unsafe_code)]` at crate root in all four first-party crates. No `unsafe`, `unwrap()`, `panic!()`, `todo!()`, `unimplemented!()`, `println!()`, or `eprintln!()` exist in `crates/*/src/`. Only two `.expect()` calls exist:
   - `crates/ak-core/src/event.rs:169` — `serde_json::to_vec(payload)` (safe for current `EventPayload` types; `serde_json::Number` forbids `NaN`/`Infinity`).
   - `crates/ak-runtime/src/lib.rs:298` — `projection.run_id` inside `replay_events` immediately after `RunProjection::from_events` guarantees non-empty projection.
3. **Pure-Rust boundary:** First-party code is 100% Rust with no external native C libraries (`redb` is Rust; no SQLite or OpenSSL). Transitive dependencies include OS interface crates (`libc`, `rustix`, `windows-sys`, `windows-link`, `getrandom`) and `wasm-bindgen-shared` (`links = "wasm_bindgen"` metadata for wasm targets). Zero transitive `unsafe`/FFI is **not** claimed.
4. **Transactional integrity & corruption resistance:** `RedbEventStore` uses `Durability::Immediate`, enables `set_check_integrity_on_open(true)`, validates schema version `1`, enforces canonical lowercase hyphenated UUIDs in `RUNS`/`EVENT_IDS`, checks run-head parity, verifies global `EventId` uniqueness, validates full run projections through `RunProjection::from_events`, and ensures bidirectional index parity and equal cardinalities. Read commands open via `ReadOnlyDatabase` and never create missing files.
5. **Pre-persistence redaction:** `FlightRecorder::append` runs `SecretRedactor::redact_payload` before `EventEnvelope::new` and SHA-256 digesting. Both JSON string values and object keys are redacted recursively, leftmost-longest, without re-scanning `[REDACTED]`. Empty secrets and redacted-key collisions abort prior to persistence.
6. **Replay isolation:** `replay_events(run_id, &[EventEnvelope])` performs no I/O, requires `projection.run_id == Some(run_id)`, and rejects nonterminal histories (`RuntimeError::IncompleteRun`).
7. **Output & export safety:** Human output escapes objectives, outcomes, and payloads via `serde_json::to_string`. File export writes to a same-directory `tempfile::NamedTempFile`, calls `sync_all()`, and uses `persist_noclobber(path)` (atomic no-overwrite). Stdout/stderr writes are fallible and propagate errors cleanly without panicking on broken pipes.
8. **CI/supply-chain hygiene:** `.github/workflows/ci.yml` and `release-verify.yml` pin GitHub Actions to commit SHAs, default to `contents: read`, disable checkout credential persistence, and restrict `id-token: write` / `attestations: write` strictly to the final attestation job. No publishing step exists.

## Prior Review Fixes Verified on Disk

Raw transcripts of earlier review passes are not stored in the repository; the following fixes and regression tests are confirmed present in the current source:

- Canonical UUID index validation and duplicate parsed-run rejection → `noncanonical_uuid_index_encodings_are_rejected`.
- Bidirectional `RUNS` ↔ `EVENTS` ↔ `EVENT_IDS` verification and run-head parity → `orphaned_events_and_damaged_id_indexes_are_rejected`.
- Integrity-on-open and truncated DB error handling → `truncated_database_returns_an_error_without_panicking`.
- Read-only queries without database creation → `read_only_open_does_not_create_or_append`, `read_commands_do_not_create_a_missing_database`.
- Tool name/input consistency guards → `contradictory_tool_names_and_inputs_are_rejected`.
- Recursive key/value secret redaction and collision rejection → `redaction_is_recursive_literal_and_leftmost_longest`, `arbitrary_registered_secrets_are_removed`.
- Replay run-ID check and terminal-state requirement → `replay_uses_only_the_supplied_recorded_events`, `replay_rejects_valid_but_incomplete_history`.
- RFC 3339 projection timestamps → `projection_timestamps_are_rfc3339_strings`.
- Fallible CLI stdout/stderr output → `output_tests::output_errors_are_returned_without_panicking`.

## Open Findings & Residual Risks (Carried Forward)

| Severity | Finding | Location / Area | Status / Plan |
|---|---|---|---|
| **High (Process Gate)** | Final comprehensive independent review blocked by provider rate limits | Governance | **Open** — must run once available or be explicitly accepted by maintainer before closing M1 as `VERIFIED` |
| **Medium** | `cargo-audit` not executed locally; macOS/Windows CI unexecuted | Supply chain / CI | **Open** — install `cargo-audit` or run GitHub Actions |
| **Medium** | Full-DB O(N) `verify_all()` on every open/read; full materialization on `list`/`export`; no event/payload/checkpoint size or nesting limits | `crates/ak-store/src/lib.rs`, `ak-runtime` | **Deferred to M2** (Phase B8) |
| **Medium** | Synchronous `redb` I/O inside `pub async fn record_mock` runs directly on Tokio `current_thread` | `crates/ak-runtime/src/lib.rs`, `ak-cli` | **Deferred to M2** (dedicated blocking storage worker) |
| **Medium** | Unkeyed payload-only SHA-256 digest; unencrypted database at rest | `crates/ak-core/src/event.rs`, `ak-store` | **Documented limitation** (threat model) |
| **Medium** | Literal-only exact-value redaction (`str::find` loop); low-level `EventStore` callers bypass redactor | `crates/ak-runtime/src/redaction.rs` | **Documented limitation**; broader detection planned for M3 |
| **Low** | `InvalidCausation` diagnostic reports `self.seen_event_ids.last()` (UUIDv4-sorted max rather than sequence-previous event) | `crates/ak-core/src/state.rs:179` | **Deferred to M2** |
| **Low** | `ak_core::Error` unused; CLI `--no-color` hidden unused flag; `FromStr` accepts non-canonical UUIDs normalized before DB lookup | `ak-core`, `ak-cli` | **Deferred cleanup** |
| **Low** | Minor Unix TOCTOU between `path.exists()`, `builder.create()`, and `set_permissions(0o600)`; `export_file` does not `fsync` parent dir after `persist_noclobber`; symlink/path-replacement races in untrusted dirs | `ak-store`, `ak-cli` | **Documented / M2 hardening** |
| **Low** | `deny.toml` contains 6 unmatched license allowances; 2 duplicate Windows-only transitive crate versions (`windows-link`, `windows-sys`) | `deny.toml`, `Cargo.lock` | **Non-blocking warnings** |

## Conclusion

No confirmed high/critical **code** defect was identified in the local Mission 01 flight-recorder scope. Residual operational risks are documented accurately in [docs/threat-model.md](../threat-model.md). Mission 01 remains **`CONDITIONALLY VERIFIED`** until the blocked independent-review gate and unexecuted `cargo audit`/CI gates are resolved or explicitly waived.
