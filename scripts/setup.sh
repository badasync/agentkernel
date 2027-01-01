#!/usr/bin/env bash
# Prepare a checkout with an existing Rust toolchain. Leave global tools alone.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
./scripts/doctor.sh
cargo fetch --locked
cargo build --workspace --locked
