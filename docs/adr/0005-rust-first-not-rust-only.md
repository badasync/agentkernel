# ADR 0005: Rust-first, not Rust-only

Status: Accepted

## Context

Agent Kernel is a Rust-native durable execution kernel. Earlier governance rules mandated 100% first-party Rust across the entire repository and prohibited Python, JavaScript, TypeScript, and shell scripts. While Rust is essential for the execution kernel, storage engine, scheduler, state machines, and CLI, restricting automation, developer tooling, evaluation pipelines, and future SDKs to Rust adds friction without improving kernel safety or reliability.

## Decision

Adopt a **Rust-first, not Rust-only** engineering constitution:

1. **Rust remains primary for the kernel:** `ak-core`, `ak-store`, `ak-runtime`, `ak-cli`, durable scheduling, checkpoints, crash recovery, retry engines, idempotency, policy enforcement, and performance-critical components remain first-party Rust (`edition = "2024"`, MSRV `1.90`, `#![forbid(unsafe_code)]`).
2. **Core Rust independence:** The Rust workspace under `crates/` must remain independently buildable, testable, and usable without Node.js, Python, Docker, or mandatory cloud services.
3. **Permitted supporting technologies:**
   - **Bash / PowerShell:** Installation, setup, verification, local demos, and repository maintenance (`scripts/`).
   - **TypeScript:** Future SDKs (`packages/`), developer tooling, and visualization/dashboard apps (`apps/`) when eligible.
   - **Python:** AI experimentation, benchmark analysis, test utilities, and evaluation pipelines when justified.
   - **Docker / containers:** Optional reproducible dev/test environments.
4. **Boundaries & security:** Do not duplicate core execution logic across languages; external SDKs communicate through documented versioned interfaces. Every additional ecosystem must pin dependencies, maintain lockfiles, run linting/testing/vulnerability/license checks, and preserve least-privilege execution.

## Consequences

- `AGENTS.md` is updated to replace the 100%-Rust-only restriction with the Rust-first policy.
- Developer automation scripts (`scripts/verify.sh`, `scripts/doctor.sh`, `scripts/demo.sh`) can be written in portable POSIX/Bash shell without violating repository policy.
- Autonomous runtime tool execution and Mission 02 external side-effect restrictions remain unchanged.
