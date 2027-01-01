# Mission 02 verification record

**VERIFIED** for the single-node mock execution scope. All 13 tasks merged.
The [implementation on main](https://github.com/badasync/agentkernel/commit/194d3873972585ad3ff7087617990a86aff0dd97)
has the same Git tree as the tested candidate and PR #48. Each final-wave PR
passed all eight required checks. These include formatting and Clippy,
the dependency audit and six stable and MSRV test jobs across Ubuntu 24.04,
macOS 15 and Windows Server 2022. No branch protection override was used.

## Local gate evidence

The integrated candidate `b9b50d5058a33207c8761678237ab6634cf6b730`
has Git tree `e672e62098739f62b8c2c5ade704166b57f52aa2`.
The [gate log](evidence/mission-02/gates.txt) records successful commands
on Linux x86-64. The workspace declares edition 2024 and Rust 1.90.
Stored output replaces local filesystem prefixes with placeholders and
strips trailing whitespace. A successful format check emits no output.

| Gate | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | [Pass](evidence/mission-02/live24-clippy.txt) |
| `cargo test --workspace --locked` | [98 passed, 0 failed, 0 ignored](evidence/mission-02/live24-test.txt) |
| `cargo +1.90.0 test --workspace --locked` | [98 passed, 0 failed, 0 ignored](evidence/mission-02/live24-+1.90.0.txt) |
| `cargo build --workspace --release --locked` | [Pass](evidence/mission-02/live24-build.txt) |
| `cargo deny check` | [Pass with duplicate Windows dependency warnings](evidence/mission-02/live24-deny.txt) |
| `cargo audit --deny warnings` | [Pass](evidence/mission-02/live24-audit.txt) |

The test count sums the passed totals reported by each test binary.
The [recovery transcript](evidence/mission-02/accepted-recovery-demo.txt)
and [cancellation transcript](evidence/mission-02/accepted-cancellation-demo.txt)
record independent CLI processes sharing one database per demo. See the
[report](MISSION-02-REPORT.md) for reproduction and the
[security review](MISSION-02-SECURITY-REVIEW.md) for limits.

## Final implementation wave

The starting point was `5f025b56d477fab28ac8152d374b28b3b5a0eda2`.
An independent AI reviewer inspected each head. The shared account
recorded the reviews. They do not represent separate human approvals.

| PR | Reviewed head | Review | Hosted CI |
| --- | --- | --- | --- |
| [#44 retry budgets](https://github.com/badasync/agentkernel/pull/44) | `5330702140efad390d127833e983b2064385499b` | [Review](https://github.com/badasync/agentkernel/pull/44#issuecomment-8287715717) | [Checks](https://github.com/badasync/agentkernel/actions/runs/53079850056) |
| [#45 recovery and cancellation](https://github.com/badasync/agentkernel/pull/45) | `557c865642dab3819c3de04f824a3db2545f09e7` | [Review](https://github.com/badasync/agentkernel/pull/45#issuecomment-8287785782) | [Checks](https://github.com/badasync/agentkernel/actions/runs/53179564089) |
| [#47 runtime and CLI](https://github.com/badasync/agentkernel/pull/47) | `f223a4b456dd6c40d1a3ca1131297b127b36fd73` | [Review](https://github.com/badasync/agentkernel/pull/47#issuecomment-8287872097) | [Checks](https://github.com/badasync/agentkernel/actions/runs/53180160990) |
| [#48 reliability and demos](https://github.com/badasync/agentkernel/pull/48) | `95812adc5d87cbcbcca32a058bb22a21046408ae` | [Review](https://github.com/badasync/agentkernel/pull/48#issuecomment-8287985476) | [Checks](https://github.com/badasync/agentkernel/actions/runs/53180720157) |

## Release verification

The [manual dry run](https://github.com/badasync/agentkernel/actions/runs/53179876200)
used the integrated candidate above. The full CI gate, source validation,
three x86-64 builds, software bills of materials and checksum verification
passed. GitHub Actions assembled `agent-kernel-v0.1.0-dryrun-b9b50d5-verification`.
The tag-only attestation job was intentionally skipped. No tag, public
release or package publication was requested.
