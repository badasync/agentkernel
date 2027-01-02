# Optional v0.1.0-alpha.1 release plan

**Planning only.** The source baseline is the [Mission 02 closeout](https://github.com/badasync/agentkernel/commit/39f5e17dd3848ba2e5e6ef1eead1370dad524678).
The workspace is 0.1.0, unreleased. The existing release verifier requires
a tag matching the manifest version. A prerelease would require separate
review of the version, lockfile, release workflow and source ancestry.
Do not create a tag or publish packages or releases without owner approval.

## Draft notes and evaluation

The candidate records local mock workflows, recovers interrupted attempts,
persists retries, fences workers and supports cooperative cancellation.
It has no live provider or external tool execution. One process owns writes.
Recovery checks the full journal. Preserve backups and reconcile unknown
outcomes explicitly. See the [security review](MISSION-02-SECURITY-REVIEW.md).

For evaluation in a clean checkout of that revision, install Rust 1.90 or
newer and run the following from the repository root. The two demos also
require Bash and jq.

```sh
cargo build --workspace --release --locked
./target/release/agent-kernel --help
./scripts/recovery-demo.sh
./scripts/cancellation-demo.sh
```

Windows uses `target\release\agent-kernel.exe`. A future binary install
would verify the signed provenance and checksums before placing the binary
in a user-owned PATH directory.

## Candidate checklist

- Rerun the seven gates and all platform jobs on the proposed source.
- Build x86-64 GNU/Linux, macOS and Windows MSVC binaries, each with its
  target-specific CycloneDX JSON SBOM. Include licenses and release notes.
- Assemble SHA256SUMS. Verify every file with `sha256sum --check SHA256SUMS`
  or the platform equivalent. Require independent review of the bundle.
- The [prior dry run](https://github.com/badasync/agentkernel/actions/runs/53179876200)
  verified the implementation tree. Its artifacts are temporary. Repeat dry
  verification against the versioned candidate before any publication decision.
