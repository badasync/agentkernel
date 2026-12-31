# Engineering Task Graph

## Mission 01 — Flight Recorder Foundation

| ID | Issue | Title | Status | Gate Type |
|---|---|---|---|---|
| M1-G01 | `#1` | Comprehensive independent review of four-crate baseline | In progress (AI review running) | Review |
| M1-G02 | `#2` | Dependency vulnerability audit (`cargo-audit` and `cargo-deny`) | In progress (audit running; `cargo-audit` runs in CI) | Security / CI |
| M1-G03 | `#3` | Cross-platform CI verification (Linux, macOS, Windows; stable & 1.90.0) | In progress (CI triggered on `main`) | CI |
| M1-G04 | `#4` | Public repository governance, templates, policies, and branch protection | In progress (governance PR) | Governance |
| M1-G05 | `#5` | Public documentation readiness and accuracy audit | In progress (audit running) | Docs |
| M1-G06 | `#6` | crates.io package naming decision (preserve Agent Kernel brand) | Open (owner decision) | Governance |
| M1-G07 | `#8` | Validate release verification workflow without publishing | In progress (review running) | CI |

## Mission 02 — Durable Execution Engine (Dependency Graph)

Implementation begins **only** after Mission 01 gates are satisfied or the owner explicitly approves documented exceptions.

```mermaid
flowchart TD
    M1["Mission 01 Gates\n(#1-#6, #8 or owner exception)"] --> M201["#10 M2-01\nExecution architecture & ADRs"]
    M201 --> M202["#11 M2-02\nVersioned event schema (v1 compat)"]
    M201 --> M203["#13 M2-03\nStorage perf, limits & blocking worker"]
    M202 --> M204["#15 M2-04\nDurable persistent task queue"]
    M203 --> M204
    M202 --> M206["#17 M2-06\nVersioned checkpoint engine"]
    M203 --> M206
    M202 --> M207["#18 M2-07\nCross-run idempotency tracking"]
    M203 --> M207
    M204 --> M205["#16 M2-05\nWorker ownership & fencing"]
    M204 --> M209["#21 M2-09\nRetry, backoff, jitter & Retry-After"]
    M202 --> M209
    M207 --> M209
    M204 --> M208["#19 M2-08\nCrash recovery & reconciliation"]
    M205 --> M208
    M206 --> M208
    M207 --> M208
    M204 --> M210["#22 M2-10\nCooperative cancellation"]
    M205 --> M210
    M208 --> M210
    M206 --> M211["#23 M2-11\nRuntime CLI commands"]
    M208 --> M211
    M209 --> M211
    M210 --> M211
    M208 --> M212["#24 M2-12\nChaos & subprocess crash-injection tests"]
    M209 --> M212
    M210 --> M212
    M211 --> M212
    M211 --> M213["#25 M2-13\nEnd-to-end developer demonstration"]
    M212 --> M213
```

### Recommended Execution Waves (Max 3 Concurrent, Non-Overlapping Files)

1. **Wave 1 (Serialized Architecture):** `#10` (M2-01) — ADRs & interfaces frozen before code.
2. **Wave 2 (Core + Storage Foundation):** `#11` (M2-02 in `ak-core`) and `#13` (M2-03 in `ak-store` / worker boundary), carefully coordinated.
3. **Wave 3 (Durable Primitives):** `#15` (M2-04 queue), `#17` (M2-06 checkpoints), `#18` (M2-07 idempotency) — serialized on `ak-store` schema changes.
4. **Wave 4 (Execution Control):** `#16` (M2-05 ownership/fencing), `#21` (M2-09 retry/backoff/jitter).
5. **Wave 5 (Recovery & Cancellation):** `#19` (M2-08 crash recovery), then `#22` (M2-10 cooperative cancellation).
6. **Wave 6 (CLI, Chaos & Demo):** `#23` (M2-11 CLI), `#24` (M2-12 crash-injection tests), `#25` (M2-13 end-to-end demo).
