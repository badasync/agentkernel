# DevOps and supply chain

## Required pull-request gates

`.github/workflows/ci.yml` defines formatting and Clippy, locked tests on Linux/macOS/Windows with stable and Rust 1.90.0, RustSec audit, and `cargo-deny` license/ban/source checks. Actions are pinned to reviewed commit SHAs, checkout credentials are disabled, and default workflow permission is `contents: read`. Tests require no credentials or external services.

Local equivalents:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo audit --deny warnings
cargo deny --locked check
```

`Cargo.lock` is committed for reproducible dependency resolution. `deny.toml` allows a small set of permissive licenses and denies unknown registries and Git sources. Advisory and license exceptions require documented review. Dependabot proposes Cargo and GitHub Actions updates for normal CI review.

## Dependency review

Selected for M1: Tokio, Serde, redb, Clap, Tracing, `tracing-subscriber`, Thiserror, UUID, `time`, SHA-2, `serde_json`, and `tempfile` (runtime dep of `ak-cli` for no-overwrite export, and dev-dep in tests); Proptest is development-only. redb 5.0.1 sets the declared MSRV of Rust 1.90. Reqwest/rustls is deferred to live-provider work, Criterion to a measured benchmark milestone, and native TLS is not used.

The current Cargo graph includes system-interface crates such as `libc` and `rustix`; no claim is made that the complete dependency tree avoids all system FFI, assembly, or `unsafe` internals. Review `cargo tree`, `cargo deny`, target-specific SBOMs, and transitive build scripts when dependencies change.

## Release verification

`.github/workflows/release-verify.yml` supports version tags and manual dispatch with `dry_run=true`. Manual runs reject false, use a commit-specific label and skip the entire privileged attestation job. The following describes the tag path. It reruns CI, checks tag/version/main ancestry, builds x86_64 Linux/macOS/Windows binaries, generates CycloneDX SBOMs and SHA-256 checksums, verifies the bundle, and creates GitHub build-provenance attestations. OIDC and attestation permissions are limited to the final job. It has no package, GitHub Release, container, or service publishing step.

The workflow is proposed repository automation and has not been executed by a local mission verification. A maintainer must test it in the intended GitHub environment before relying on it.

For local release reproduction:

```bash
rustup toolchain install stable --profile minimal
cargo +stable build --release --locked --package ak-cli --bin agent-kernel
sha256sum target/release/agent-kernel
```

Locked dependencies alone do not make binaries byte-for-byte reproducible. Pin the Rust toolchain, runner image, linker, system libraries, and build environment, then compare independent builds before making that claim. Checksums provide integrity, while provenance binds artifacts to the GitHub build; neither proves correctness.

## Operations

The application is local-only. Diagnostics use Tracing and stderr; JSON/JSONL stdout remains machine-readable. There is no telemetry. Use consistent database paths, close the writer before backup, and test restored logs before relying on them. No retention, online backup, container image, or remote deployment is implemented.
