#!/usr/bin/env bash
set -euo pipefail

# Check local developer prerequisites for Agent Kernel.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

check_cmd() {
  local cmd="$1"
  local label="$2"
  if command -v "$cmd" >/dev/null 2>&1; then
    local version=""
    IFS= read -r version < <("$cmd" --version 2>/dev/null || true)
    printf "[OK]      %-16s %s\n" "$label" "$version"
  else
    printf "[MISSING] %-16s not found in PATH\n" "$label"
    return 1
  fi
}

missing_required=0
check_cmd rustc "rustc" || missing_required=1
check_cmd cargo "cargo" || missing_required=1
check_cmd rustup "rustup" || missing_required=1
check_cmd git "git" || missing_required=1

if command -v rustup >/dev/null 2>&1; then
  if grep -q '^1\.90\.0' < <(rustup toolchain list); then
    printf "[OK]      %-16s installed\n" "MSRV 1.90.0"
  else
    printf "[OPT]     %-16s not installed (optional: rustup toolchain install 1.90.0)\n" "MSRV 1.90.0"
  fi
fi

check_cmd cargo-deny "cargo-deny" || true
check_cmd cargo-audit "cargo-audit" || true
check_cmd jq "jq (M2 demos)" || true
check_cmd gh "gh CLI" || true

if [[ "$missing_required" -ne 0 ]]; then
  echo "One or more required tools are missing." >&2
  exit 1
fi

echo "Core Rust prerequisites satisfied."
