#!/usr/bin/env bash
set -euo pipefail

# Run the Agent Kernel local verification suite.
# Usage: ./scripts/verify.sh [--with-msrv]

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

WITH_MSRV=false
if [[ "${1:-}" == "--with-msrv" ]]; then
  WITH_MSRV=true
elif [[ -n "${1:-}" ]]; then
  echo "Usage: $0 [--with-msrv]" >&2
  exit 2
fi

echo "==> cargo fmt --all -- --check"
cargo fmt --all -- --check

echo "==> cargo clippy --workspace --all-targets --locked -- -D warnings"
cargo clippy --workspace --all-targets --locked -- -D warnings

echo "==> cargo test --workspace --locked"
cargo test --workspace --locked

if [[ "$WITH_MSRV" == "true" ]]; then
  if rustup toolchain list | grep -q '^1\.90\.0'; then
    echo "==> cargo +1.90.0 test --workspace --locked"
    cargo +1.90.0 test --workspace --locked
  else
    echo "Error: Rust 1.90.0 toolchain is not installed (run: rustup toolchain install 1.90.0)" >&2
    exit 1
  fi
fi

echo "==> cargo build --workspace --release --locked"
cargo build --workspace --release --locked

if command -v cargo-deny >/dev/null 2>&1; then
  echo "==> cargo deny check"
  cargo deny check
else
  echo "Warning: cargo-deny not found in PATH; skipping cargo deny check" >&2
fi

if command -v cargo-audit >/dev/null 2>&1; then
  echo "==> cargo audit --deny warnings"
  cargo audit --deny warnings
else
  echo "Warning: cargo-audit not found in PATH; skipping cargo audit" >&2
fi

echo "Verification complete."
