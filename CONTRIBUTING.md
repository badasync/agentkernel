# Contributing

Agent Kernel is an unreleased, Rust-native infrastructure project. Contributions must preserve the local-first, model-agnostic boundaries and distinguish implemented behavior from proposals.

## Development setup

Install stable Rust 1.90 or newer with Rustfmt and Clippy. Build and test without credentials or external services:

```bash
cargo build --workspace --locked
cargo test --workspace --locked
./target/debug/agent-kernel --db ./demo.redb demo
```

Before submitting a change, run:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo deny check
```

Install `cargo-deny` and `cargo-audit` with the versions pinned in CI when checking supply-chain changes. Default tests must remain offline and use mocks.

## Design and compatibility

- Keep `ak-core` independent of other workspace crates and keep replay free of provider/tool adapters.
- Use typed errors and stable serializable contracts. Avoid unnecessary `unsafe`, global state, hardcoded credentials, and new native dependencies.
- Add an ADR for changes to crate boundaries, persistence, lifecycle, redaction, replay, CLI machine output, or supply-chain policy.
- Treat event schema, database format, and JSON/JSONL shapes as compatibility contracts. Reject unknown versions; never silently rewrite history.
- Add regression coverage for invalid transitions, sequence/digest corruption, restart persistence, redaction, and replay behavior affected by a change.
- Update documentation when behavior changes. Do not add performance, adoption, or security claims without reproducible evidence.

Use small pull requests with a clear rationale and verification output. By contributing, you agree that your contributions are licensed under both MIT and Apache-2.0.

Report vulnerabilities through the private process in [SECURITY.md](SECURITY.md), not a public issue.
