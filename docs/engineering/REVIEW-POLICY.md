# Review Policy

Every pull request targeting `main` requires an **independent technical review** by an agent or engineer who did **not** author the implementation.

## Mandatory Review Checklist

- Actual source diff and tests inspected (not only summaries).
- Architecture and crate-boundary compatibility preserved.
- Rust ownership, lifetime, and concurrency correctness.
- Typed error handling; no silent failure or unnecessary panic paths.
- Race conditions, fencing, and data-corruption risks evaluated.
- Security posture: redaction, permissions, input validation, side-effect safety, no secrets.
- Resource exhaustion and scaling limits checked.
- Backward compatibility for schema, storage format, and CLI JSON/JSONL contracts.
- Test coverage proportional to risk (unit, integration, property, regression, crash tests).
- Documentation and ADR accuracy.

## Outcomes

- **`APPROVED`** — No blocking issues on the reviewed commit.
- **`CHANGES REQUESTED`** — One or more blocking defects or missing tests/docs must be fixed.
- **`BLOCKED`** — Review cannot complete (e.g., missing context, rate limits, unresolved design conflict).

Every finding must cite: **severity** (`Critical` / `High` / `Medium` / `Low`), **exact file path & line range**, **concrete impact**, and **recommended fix**.

## Commit Binding & Single-Account Disclosure

- Approval applies **only** to the exact commit SHA reviewed. Every new head requires re-review.
- An AI sub-agent review is **not** equivalent to a separate human GitHub account approval. When operating under a single GitHub account, agents must never fabricate independent GitHub approvals and must request owner approval where required.

## Autonomous review under a shared account

The owner reduced required GitHub approvals from one to zero. Every PR still needs
a separate AI reviewer who did not implement the change. Record a PR comment
with the full head SHA, reviewer role, scope, findings, resolutions and verdict.
Identify AI reviews and the account recording them. Never submit a self-approval.
A new head invalidates the record, including after a base update. Review the
updated diff, tests and integration before recording a fresh verdict.

The owner accepted the [four-crate AI baseline review](https://github.com/badasync/agentkernel/issues/1#issuecomment-8239408430)
of `28f87bf` for Mission 01 [under this policy](https://github.com/badasync/agentkernel/issues/1#issuecomment-8239624516).
This decision covers that baseline only.
