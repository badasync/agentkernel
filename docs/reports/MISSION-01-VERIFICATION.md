# Mission 01 Verification Record

**Final status:** `VERIFIED` per the [closeout evidence](MISSION-01-REPORT.md#final-verification).

## Historical Phase A record

**Date:** 2026-12-31  
**Source of Truth:** Captured files under `docs/reports/evidence/` and Phase A checks performed on 2026-12-31. No previously passing test suites were re-run unnecessarily during Phase A.

## Summary Matrix

| Check | Result | Evidence / Notes |
|---|---|---|
| `cargo fmt --all -- --check` | **PASS** | `evidence/fmt.txt` (0 bytes, no diffs). |
| `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | `evidence/clippy.txt` (finished in 0.25s, clean). Note: `.github/workflows/ci.yml` additionally passes `--locked`. |
| `cargo test --workspace --locked` (stable `1.92.0`) | **PASS** | `evidence/test-stable.txt` — **31 passed, 0 failed, 0 ignored**, 0 doc-tests. |
| `cargo +1.90.0 test --workspace --locked` (MSRV `1.90.0`) | **PASS** | `evidence/test-msrv.txt` — **31 passed, 0 failed, 0 ignored**, 0 doc-tests. |
| `cargo build --workspace --release --locked` | **PASS** | `evidence/build-release.txt` (12.36s); binary `target/release/agent-kernel` (`3.1M`). |
| `cargo deny check` (`0.22.3`) | **PASS (warnings)** | `evidence/cargo-deny.txt` — `advisories ok, bans ok, licenses ok, sources ok`. Non-blocking warnings: 6 unmatched license allowances in `deny.toml` (`BSD-2-Clause`, `BSD-3-Clause`, `CC0-1.0`, `ISC`, `Unicode-DFS-2016`, `Zlib`) and 2 duplicate Windows-only transitive crate versions (`windows-link` `0.2.1`/`0.101.0`, `windows-sys` `0.61.2`/`0.101.0`). |
| `cargo audit --deny warnings` | **PASS (CI)** | Not installed locally; passed on GitHub Actions (`52864534123`, `cargo-audit 0.23.0`) on `main` commit `24cd91f`. |
| Multi-process CLI demo & persistence | **PASS** | `evidence/demo-session.txt`, run `f6f67db8-c62f-4592-8d13-444bfef14c98`, 8 events `Completed`. |
| Replay equality | **PASS** | `diff -u evidence/final-demo.json evidence/final-replay.json` → identical (1,553 bytes each); `evidence/replay-diff.txt` (0 bytes). |
| JSONL export | **PASS** | `evidence/final-run.jsonl` (8 lines, 4,398 bytes, mode `0600`, ignored by `.gitignore` `*.jsonl` — fresh clones contain `evidence/final-export-summary.txt`); `sha256sum` verified: `ebeb508164df9d3a5462d8fa0e51b461a201649dc03b3dca1816ae97ec844fa6` (matches `evidence/final-export-summary.txt`). |
| Secret redaction check | **PASS** | `evidence/redaction-check.txt` (`true` for absence of `AK-DEMO-` prefix in export). `recording_restart_export_and_replay_preserve_projection` scans raw `events.redb` bytes for the exact canary. |
| Secret & artifact repository scan (Phase A) | **PASS** | Regex scan across all non-`target/` files for `AK-DEMO-<32hex>`, `sk-*`, `ghp_*`, `AKIA*`, and private key headers found **0 matches**. Only generated file outside `target/` is `docs/reports/evidence/final-run.jsonl`, which is ignored by `.gitignore`. |
| Markdown relative link check (Phase A) | **PASS** | Previously broken link `docs/architecture.md:197` → `reports/MISSION-02-PROPOSAL.md` resolved by creating [MISSION-02-PROPOSAL.md](MISSION-02-PROPOSAL.md). |
| GitHub Actions (Linux/macOS/Windows, `release-verify.yml`) | **PARTIAL** | Run `52864534123` on `main` (`24cd91f`): `ubuntu-24.04` & `windows-2022` (stable + `1.90.0`), lint, and audit/deny **PASSED**. `macos-14` cancelled (`'macos-14-arm64-us-default'` unsupported; tracked in `#3`). `release-verify.yml` unexecuted. |
| Final comprehensive independent review | **BLOCKED** | Blocked by provider rate limits. |

*Evidence caveat:* The saved `.txt` captures record tool stdout/stderr without embedded shell command headers or exit codes; pass/fail status reflects captured outputs cross-referenced with [MISSION-01-PROGRESS.md](MISSION-01-PROGRESS.md).

## Automated Test Catalog (31 Tests)

### `ak-cli` (1 unit + 3 integration)
- `output_tests::output_errors_are_returned_without_panicking` — `write_output` returns `BrokenPipe` cleanly without panicking.
- `complete_cli_workflow_survives_process_restarts` — Separate `demo`/`list`/`inspect`/`replay`/`export` subprocesses match projections and produce deterministic sequential JSONL.
- `export_never_overwrites_and_invalid_runs_fail_cleanly` — Export preserves existing destination files; missing runs and malformed UUIDs fail cleanly on stderr.
- `read_commands_do_not_create_a_missing_database` — `list` fails without creating a missing database file.

### `ak-core` (11 integration)
- `envelope_round_trip_preserves_schema_and_digest`
- `successful_history_projects_recorded_results`
- `payload_tampering_is_rejected`
- `schema_type_and_timestamp_validation_fail_closed`
- `first_event_and_terminal_transitions_are_enforced`
- `run_correlation_causation_and_duplicate_ids_are_enforced`
- `operation_order_and_causation_are_enforced`
- `failed_and_cancelled_histories_are_valid_terminal_projections`
- `contradictory_tool_names_and_inputs_are_rejected`
- `projection_timestamps_are_rfc3339_strings`
- `sequence_gaps_are_rejected` *(proptest, gaps `3..1_000`)*

### `ak-runtime` (6 integration)
- `recording_restart_export_and_replay_preserve_projection` *(includes raw `events.redb` byte scan for generated secret)*
- `redaction_is_recursive_literal_and_leftmost_longest` *(values, object keys, empty secret rejection, collision rejection)*
- `replay_rejects_valid_but_incomplete_history`
- `replay_uses_only_the_supplied_recorded_events`
- `arbitrary_registered_secrets_are_removed` *(proptest)*
- `store_errors_remain_typed`

### `ak-store` (10 integration)
- `committed_events_survive_restart`
- `stale_append_and_invalid_batch_are_atomic`
- `runs_are_isolated_and_event_ids_are_globally_unique`
- `second_process_style_open_is_rejected`
- `payload_corruption_and_sequence_gaps_fail_closed_on_reopen`
- `unknown_database_schema_is_rejected`
- `orphaned_events_and_damaged_id_indexes_are_rejected`
- `read_only_open_does_not_create_or_append`
- `truncated_database_returns_an_error_without_panicking`
- `noncanonical_uuid_index_encodings_are_rejected`

## Known Test Coverage Gaps (Carried to Mission 02)

- No doc-tests (`0` across all crates).
- No explicit tests for `InvalidCheckpoint` (`last_sequence == 0` or `>= event.sequence`), `ToolFailed` mismatch, or `RunFailed`/`RunCancelled` interrupting a pending operation.
- No CLI tests for `AGENT_KERNEL_DATA_DIR`, Unix `0700`/`0600` store creation modes, or adversarial control characters in human output.
- No test directly exercising a cross-`run_id` mixed batch passed to `EventStore::append`.
- No subprocess `SIGKILL` crash-injection tests, resource-limit tests, or concurrent reader/writer contention tests (planned for Mission 02).
- No local `cargo audit` run; no macOS or Windows test execution.
