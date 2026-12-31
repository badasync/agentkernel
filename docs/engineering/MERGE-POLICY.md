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

## Protected main and manual review gate

Keep pull requests mandatory, with zero required account approvals. Enforce
protection for admins, conversation resolution, current branches and all eight
GitHub Actions checks (format and Clippy, six platform/toolchain tests and the
dependency audit). Keep force pushes and deletion disabled.

The Merge Engineer must read the latest review and verify reviewer independence,
the exact head, resolved findings and absence of superseding objections. A shared
account cannot authenticate a separate agent by comment text alone. Until a trusted
reviewer identity can attest the head, perform this check manually on every merge.
Record the review permalink and verified SHA in the merge evidence.

Use the reviewed SHA as a precondition. For example, after reading PR 42's review,
set `reviewed` to its full commit ID and run these commands in the official checkout.

```bash
test -n "$reviewed" &&
  test "$(gh pr view 42 --json headRefOid --jq .headRefOid)" = "$reviewed" &&
  gh pr checks 42 --required &&
  gh pr merge 42 --squash --match-head-commit "$reviewed"
```

Stop on skipped, missing or unsuccessful checks, unresolved conversations or a
stale base. Never use admin override or queue a merge ahead of review.
