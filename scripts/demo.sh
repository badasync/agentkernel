#!/usr/bin/env bash
set -euo pipefail

# Run the Mission 01 Flight Recorder demo in an isolated temporary directory
# without modifying persistent user data.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

DB_PATH="${TMP_DIR}/demo.redb"
EXPORT_PATH="${TMP_DIR}/run.jsonl"

echo "==> Building agent-kernel"
cargo build --package ak-cli --bin agent-kernel --locked

BIN="${CARGO_TARGET_DIR:-${ROOT_DIR}/target}/debug/agent-kernel"

echo "==> Recording mock demo run"
DEMO_JSON="$("$BIN" --db "$DB_PATH" demo --json)"
printf '%s\n' "$DEMO_JSON"

RUN_ID="$(printf '%s\n' "$DEMO_JSON" | sed -n 's/.*"run_id":[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
if [[ -z "$RUN_ID" ]]; then
  echo "Error: failed to extract run_id from demo JSON output" >&2
  exit 1
fi

echo "==> Listing runs"
"$BIN" --db "$DB_PATH" list

echo "==> Inspecting run $RUN_ID"
"$BIN" --db "$DB_PATH" inspect "$RUN_ID"

echo "==> Replaying run $RUN_ID (offline)"
"$BIN" --db "$DB_PATH" replay "$RUN_ID"

echo "==> Exporting JSONL to temporary file"
"$BIN" --db "$DB_PATH" export "$RUN_ID" --output "$EXPORT_PATH"
wc -l "$EXPORT_PATH"

echo "Demo completed cleanly (temporary files cleaned up)."
