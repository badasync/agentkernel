# Merge Policy

A pull request may be merged into `main` **only** when every applicable gate passes:

1. **Linked issue:** The PR references an existing GitHub issue with defined acceptance criteria.
2. **Scope discipline:** Small, coherent change set with no unrelated modifications.
3. **Independent technical review:** Completed review outcome `APPROVED` matching the exact commit SHA being merged, with all `Critical`/`High` and blocking security findings resolved.
4. **Required GitHub approvals:** Present when branch protection requires them. Never bypass branch protection or fabricate approvals under a shared account.
5. **Required CI checks:** All required checks in `.github/workflows/ci.yml` pass on the PR's latest commit (lint, Linux/macOS/Windows × stable/`1.90.0`, `cargo-audit`, `cargo-deny`).
6. **Conversations resolved:** Every review thread addressed and resolved.
7. **Documentation accurate:** README, docs, ADRs, and CHANGELOG updated where behavior or contracts changed.
8. **Clean merge strategy:** Prefer **squash merge** with a Conventional Commit title. Never force-push or rewrite `main`.

If any mandatory gate is unavailable or failing, leave the PR open and document the exact blocker.
