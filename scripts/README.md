# Local development

Run these Bash scripts from a checkout with Git, rustup and stable Rust.
The two Mission 02 demos use jq 1.6+ to check the CLI's JSON responses.
Cargo may need network access to fetch dependencies on the first build.
The workflows execute local mock actions without API keys, network calls
or background services.

```bash
./scripts/doctor.sh
./scripts/setup.sh
./scripts/recovery-demo.sh
./scripts/cancellation-demo.sh
```

The doctor prints available tools. Setup fetches locked dependencies and
builds the workspace without installing global tools. Each demo also
builds what it needs, uses a private temporary database and removes it on
exit. Set `CARGO_TARGET_DIR` if your build outputs live outside `target`.
The original `./scripts/demo.sh` runs the Mission 01 flight recorder.

## Interrupted execution

The recovery demo starts the Rust example `interrupted` as a child. It
submits one pure mock action returning 42, claims a lease, saves a checkpoint
and commits the start of attempt one. The script waits for the child's
readiness message and sends SIGKILL to that process. A historical clock in
the example makes its lease expire before the ordinary CLI reopens the
database. This avoids a 30-second wait. The clock in the CLI is unchanged.

The script runs recovery, lists checkpoints and waits beyond the 100 ms
first retry cap before resuming. It resubmits the same IDs and parameters,
inspects the event log and compares offline replay with the stored result.
It checks two distinct attempts, one retry decision, one completion and
zero remaining credits. IDs and jitter vary between runs. This covers a
process crash with a pure local action. Unknown external effects still
require reconciliation.

## Cooperative cancellation

The cancellation demo queues an action with `--enqueue-only`, cancels it
before claim, then runs recovery, status and offline replay in separate
processes. It checks the cancelled state and zero execution attempts.
Cancelling work does not undo an effect that already occurred.

## Verification

`./scripts/verify.sh` runs formatting, Clippy, workspace tests on stable
and Rust 1.90.0, the release build, cargo-deny and cargo-audit. The legacy
`--with-msrv` option remains accepted. Missing tools or failed gates stop
the script with a nonzero exit. Use `rustup toolchain install 1.90.0` and
install cargo-deny and cargo-audit before verification. The script does
not publish packages or run hosted checks.
