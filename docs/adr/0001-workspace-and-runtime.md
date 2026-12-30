# ADR 0001: Four-crate M1 workspace

Status: Accepted

## Context

The target architecture names many future components. Empty provider, policy, tools, and SDK crates would add manifests without behavior. redb is synchronous, while the CLI can use a small async boundary for later orchestration.

## Decision

Use `ak-core`, `ak-store`, `ak-runtime`, and `ak-cli` only. Core owns contracts and pure reduction; store implements redb; runtime owns mock recording and replay; CLI composes them. Runtime depends only on core. Keep storage calls synchronous and never hold redb transactions across `.await`. The CLI uses a current-thread Tokio runtime. Forbid first-party unsafe code and declare Rust 1.90 as MSRV.

## Consequences

The slice has clear dependency direction and few public abstractions. Live provider, policy, tool, and SDK crates remain future milestones. Full storage work currently executes on the CLI runtime thread; larger workloads need a reviewed blocking-worker boundary.
