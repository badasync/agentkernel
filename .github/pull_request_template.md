## Linked Issue

Closes #

## Summary

- What changed and why:
- Affected crates / paths:
- Schema, storage, or public API compatibility impact:

## Verification Evidence

Record **actual** results only (mark unavailable checks explicitly):

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings`
- [ ] `cargo test --workspace --locked`
- [ ] `cargo +1.90.0 test --workspace --locked`
- [ ] `cargo build --workspace --release --locked`
- [ ] `cargo deny check`
- [ ] `cargo audit`

## Security & Safety Checklist

- [ ] No credentials, tokens, personal paths, or unredacted sensitive logs included.
- [ ] No unnecessary `unsafe` code (`#![forbid(unsafe_code)]` preserved).
- [ ] Replay remains pure and free of network, provider, tool, clock, and RNG access.
- [ ] Relevant tests and documentation/ADR updates included.
- [ ] No unrelated changes bundled.

## Handover Metadata

- **Agent / Author role:**
- **Base commit SHA:**
- **Independent review status:** `PENDING` / `APPROVED` / `CHANGES REQUESTED` / `BLOCKED`
