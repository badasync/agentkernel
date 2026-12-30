# Mega Swarm Operating Model

Agent Kernel organizes engineering work into **1 orchestrator + 20 specialized roles**. Roles are activated on demand with bounded concurrency rather than running 21 concurrent model requests.

## Roles

### Central Coordinator
- **Agent 00 — Mega Swarm Orchestrator:** Task graph, dependency ordering, assignments, concurrency limits, persistent state, integration.

### Architecture Division
- **Agent 01 — Systems Architect:** Boundaries, invariants, ADRs, compatibility.
- **Agent 02 — Product Manager:** Requirements, acceptance criteria, roadmap, scope.
- **Agent 03 — Research Engineer:** Rust ecosystem evaluation, dependency suitability, alternatives.
- **Agent 04 — API Architect:** Public Rust traits/types, error contracts, schema evolution.

### Implementation Division
- **Agent 05 — Rust Core Engineer:** `ak-core`.
- **Agent 06 — Storage Engineer:** `ak-store`, `redb`, indexes, checkpoints, migrations.
- **Agent 07 — Runtime Engineer:** `ak-runtime`, scheduling, recovery, retries, cancellation, idempotency.
- **Agent 08 — CLI Engineer:** `ak-cli`, commands, config, terminal output, DX.

### Quality Division
- **Agent 09 — Security Engineer:** Threat model, redaction, permission boundaries, side-effect safety.
- **Agent 10 — QA Engineer:** Unit, integration, property-based, and regression tests.
- **Agent 11 — Performance Engineer:** Benchmarking, memory profiling, storage complexity.
- **Agent 12 — Chaos and Reliability Engineer:** Crash injection, recovery boundaries, corruption, concurrency failures.

### GitHub Division
- **Agent 13 — Issue Manager:** Issues, milestones, labels, dependencies.
- **Agent 14 — Pull Request Manager:** Diffs, commits, branches, PR creation, evidence.
- **Agent 15 — Independent Reviewer:** Independent diff/test review (never the implementation agent).
- **Agent 16 — Merge Engineer:** Gate verification and approved merges.

### Infrastructure Division
- **Agent 17 — DevOps Engineer:** GitHub Actions, cross-platform CI, artifact integrity.
- **Agent 18 — Documentation Engineer:** README, architecture, Mermaid diagrams, guides.
- **Agent 19 — Release Engineer:** Versioning, changelog, release verification (no unauthorized publishing).
- **Agent 20 — Dependency Auditor:** `cargo audit`, `cargo deny`, licenses, native dependencies, advisories.

## Execution Rules

1. **Bounded concurrency:** Start with at most **3 concurrent sub-agents**.
2. **Isolation:** Parallel implementation requires separate Git worktrees and non-overlapping file ownership.
3. **Serialization:** Serialize incompatible schema, storage, and public API changes.
4. **Rate-limit handling:** On provider rate limits, stop spawning new agents, persist state, respect `Retry-After`, apply bounded backoff, and resume cleanly without losing work.
5. **Truthfulness:** Never claim an agent is active unless a real sub-agent execution is running; disclose same-account limitations honestly.

## Required Handover Payload

Every agent handover must record: agent role, issue number, branch, base commit, current commit, changed files, completed tasks, actual verification results, remaining risks, and next action. Never include credentials, hidden prompts, personal data, or unredacted debug logs.
