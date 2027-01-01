#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
command -v jq >/dev/null || { echo 'Install jq to validate the demo JSON.' >&2; exit 1; }
cargo build --locked -p ak-cli --bin agent-kernel
tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
kernel() {
    "${CARGO_TARGET_DIR:-target}/debug/agent-kernel" --db "$tmp/demo.redb" "$@" --json
}
echo '{"input":{"value":42}}' > "$tmp/script.json"
kernel run --script "$tmp/script.json" --enqueue-only > "$tmp/queued"
run="$(jq -er 'select(.tasks[0].state == "Queued") | .run_id' "$tmp/queued")"
echo "Cancelling queued run $run"
kernel cancel "$run" > "$tmp/cancelled"
jq -e 'select(.state == "Cancelled" and .tasks[0].action.attempts == 0 and
    .tasks[0].action.completion == null)' "$tmp/cancelled"
kernel recover | jq -e 'select(.recovered == 0)'
kernel status "$run" > "$tmp/status"
kernel replay "$run" > "$tmp/replay"
jq -es 'length == 3 and .[0] == .[1] and .[1] == .[2]' \
    "$tmp/cancelled" "$tmp/status" "$tmp/replay" > /dev/null
echo 'Cancellation survived recovery and offline replay. No attempt started.'
