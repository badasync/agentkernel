# Engineering Task Graph

## Mission 01 — Flight Recorder Foundation

| ID | Issue | Title | Status | Gate Type |
|---|---|---|---|---|
| M1-G01 | `#1` | Comprehensive independent review of four-crate baseline | Closed | Review |
| M1-G02 | `#2` | Dependency vulnerability audit (`cargo-audit` and `cargo-deny`) | Closed | Security / CI |
| M1-G03 | `#3` | Cross-platform CI verification (Linux, macOS, Windows; stable & 1.90.0) | Closed | CI |
| M1-G04 | `#4` | Public repository governance, templates, policies, and branch protection | Closed | Governance |
| M1-G05 | `#5` | Public documentation readiness and accuracy audit | Closed | Docs |
| M1-G06 | `#6` | crates.io package naming decision (preserve Agent Kernel brand) | Closed | Governance |
| M1-G07 | `#8` | Validate release verification workflow without publishing | Closed ([dry run](https://github.com/badasync/agentkernel/actions/runs/53044900830)) | CI |

## Mission 02 — Durable Execution Engine (Dependency Graph)

All Mission 01 gates are closed. All 13 Mission 02 tasks are [verified](../reports/MISSION-02-VERIFICATION.md). [PR #48](https://github.com/badasync/agentkernel/pull/48) delivered the final tests and demos.

| Task | Issue | Reference | Delivered scope |
|---|---|---|---|
| M2-01 | #10 | #33 | Execution architecture |
| M2-02 | #11 | #35 | Versioned events and execution reducer |
| M2-03 | #13 | #36 | Bounded storage and blocking worker |
| M2-04 | #15 | #38 | FIFO submission and atomic first claims |
| M2-06 | #17 | #39 | Snapshots validated against execution history |
| M2-05 | #16 | [#42](https://github.com/badasync/agentkernel/pull/42) | Worker fencing and renewal |
| M2-07 | #18 | [#43](https://github.com/badasync/agentkernel/pull/43) | Workflow-scoped action identity |
| M2-09 | #21 | [#44](https://github.com/badasync/agentkernel/pull/44) | Persistent retry budgets |
| M2-08 | #19 | [#45](https://github.com/badasync/agentkernel/pull/45) | Recovery and reconciliation |
| M2-10 | #22 | [#45](https://github.com/badasync/agentkernel/pull/45) | Durable cooperative cancellation |
| M2-11 | #23 | [#47](https://github.com/badasync/agentkernel/pull/47) | Mock runtime and durable CLI |
| M2-12 | #24 | [Process tests](../../crates/ak-store/tests/crashes.rs) | Crash and retry race coverage |
| M2-13 | #25 | [Demo guide](../../scripts/README.md) | Recovery and cancellation demonstrations |

```mermaid
flowchart TD
    M1["Mission 01 Gates\n(#1-#6 and #8)"] --> M201["#10 M2-01\nExecution architecture & ADRs"]
    M201 --> M202["#11 M2-02\nVersioned event schema (v1 compat)"]
    M201 --> M203["#13 M2-03\nStorage perf, limits & blocking worker"]
    M202 --> M204["#15 M2-04\nDurable persistent task queue"]
    M203 --> M204
    M202 --> M206["#17 M2-06\nVersioned checkpoint engine"]
    M203 --> M206
    M202 --> M207["#18 M2-07\nCross-run idempotency tracking"]
    M203 --> M207
    M204 --> M205["#16 M2-05\nWorker ownership & fencing"]
    M205 --> M207
    M204 --> M209["#21 M2-09\nRetry, backoff, jitter & Retry-After"]
    M202 --> M209
    M207 --> M209
    M204 --> M208["#19 M2-08\nCrash recovery & reconciliation"]
    M205 --> M208
    M206 --> M208
    M207 --> M208
    M209 --> M208
    M204 --> M210["#22 M2-10\nCooperative cancellation"]
    M205 --> M210
    M208 --> M210
    M209 --> M210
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

### Dependency rationale

Changes to shared reducers and storage contracts were serialized. Reviewers checked the integrated diff after each base update.

1. **Ownership (#16) → action identity (#18).** The first claim supplies an initial lease. Enforce renewal, expiry and fencing before workers can write action intent or outcomes. Validate ownership inside the same transaction as each mutation.
2. **Retry scheduling (#21) → recovery (#19).** Persist attempts, deadlines and budgets before recovery can safely schedule another attempt. Validate checkpoint prefixes and apply later events. Leave unknown non-idempotent outcomes for explicit reconciliation.
3. **Cancellation (#22).** Check pending cancellation during recovery and retry dispatch. Preserve unresolved outcomes.
4. **Runtime CLI (#23) → crash testing (#24) → demonstration (#25).** Exercise the public commands across actual process termination and restart.

See [ADR 0006](../adr/0006-durable-execution-architecture.md) for the execution contracts and [ADR 0008](../adr/0008-durable-task-queue.md) for the initial claim boundary.

## Mission 03 — Agent Intelligence Layer

[Milestone](https://github.com/badasync/agentkernel/milestone/3) · 1 of 14 tasks delivered on architecture merge.
[Architecture](../adr/0018-agent-composition.md) governs the boundaries.
The status below describes the tree containing this document.

| Task | Issue | Depends on | Status |
| --- | --- | --- | --- |
| M3-01 | [#50 Define architecture, threat model and acceptance gates](https://github.com/badasync/agentkernel/issues/50) | Mission 02 | Delivered |
| M3-02 | [#51 Provider contracts, context and streaming](https://github.com/badasync/agentkernel/issues/51) | #50 | Pending |
| M3-03 | [#52 Tool registry and authorization](https://github.com/badasync/agentkernel/issues/52) | #50 | Pending |
| M3-04 | [#53 Durable agent journal and budgets](https://github.com/badasync/agentkernel/issues/53) | #51, #52 | Pending |
| M3-05 | [#54 Approval lifecycle and mock loop](https://github.com/badasync/agentkernel/issues/54) | #53 | Pending |
| M3-06 | [#55 Agent configuration and operator CLI](https://github.com/badasync/agentkernel/issues/55) | #54 | Pending |
| M3-07 | [#56 HTTP transport and secret isolation](https://github.com/badasync/agentkernel/issues/56) | #51 | Pending |
| M3-08 | [#57 OpenAI adapter](https://github.com/badasync/agentkernel/issues/57) | #56 | Pending |
| M3-09 | [#58 Anthropic adapter](https://github.com/badasync/agentkernel/issues/58) | #56 | Pending |
| M3-10 | [#59 OpenAI-compatible adapter](https://github.com/badasync/agentkernel/issues/59) | #57 | Pending |
| M3-11 | [#60 Live adapter composition and demos](https://github.com/badasync/agentkernel/issues/60) | #55, #57, #58, #59 | Pending |
| M3-12 | [#61 Adversarial and process reliability tests](https://github.com/badasync/agentkernel/issues/61) | #60 | Pending |
| M3-13 | [#62 Performance and observability](https://github.com/badasync/agentkernel/issues/62) | #61 | Pending |
| M3-14 | [#63 Verification and handover](https://github.com/badasync/agentkernel/issues/63) | #62 | Pending |

### Integration rules

- Develop provider contracts and tool policy independently after #50. Agree
  on stable IDs and canonical typed inputs before extending the reducer.
- Integrate reservations, grant consumption and recovery under the single
  writer. Test rejection and restart before exposing operator commands.
- Isolate transport from the offline loop. Review each adapter in a separate
  PR against local fixtures. A supported wire subset is specific to a profile.
- Land integrated adversarial testing before collecting performance evidence.
  Keep credentials and paid requests out of default checks. Record consent,
  limits and outcomes separately if an operator authorizes live verification.
- Keep reports and evidence tied to the reviewed source. Only classify the
  mission verified after all acceptance criteria pass.
