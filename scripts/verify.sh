#!/usr/bin/env bash
set -euo pipefail

# Run the Agent Kernel local verification suite.
# Usage: ./scripts/verify.sh [--with-msrv]

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

# Accept the former opt-in switch for existing callers. MSRV now always runs.
if (( $# > 1 )) || { (( $# == 1 )) && [[ "$1" != "--with-msrv" ]]; }; then
  echo "Usage: $0 [--with-msrv]" >&2
  exit 2
fi

echo "==> cargo fmt --all -- --check"
cargo fmt --all -- --check

echo "==> cargo clippy --workspace --all-targets --locked -- -D warnings"
cargo clippy --workspace --all-targets --locked -- -D warnings

echo "==> cargo test --workspace --locked"
cargo test --workspace --locked

echo "==> cargo +1.90.0 test --workspace --locked"
cargo +1.90.0 test --workspace --locked

echo "==> cargo build --workspace --release --locked"
cargo build --workspace --release --locked

echo "==> cargo deny check"
cargo deny check

echo "==> cargo audit --deny warnings"
cargo audit --deny warnings

echo "Verification complete."
