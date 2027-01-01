#!/usr/bin/env bash
# Kill only the private example process after its start transaction commits.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
command -v jq >/dev/null || { echo 'Install jq to validate the demo JSON.' >&2; exit 1; }
cargo build --locked -p ak-cli --bin agent-kernel --example interrupted
bin="${CARGO_TARGET_DIR:-target}/debug"
tmp="$(mktemp -d)"
child=""
cleanup() {
    if [[ -n "$child" ]]; then
        kill -KILL "$child" 2>/dev/null || true
        wait "$child" 2>/dev/null || true
    fi
    rm -rf -- "$tmp"
}
trap cleanup EXIT
trap 'exit 130' INT TERM
db="$tmp/demo.redb"
run="804d1feb-71fe-4119-84a7-85ad7dbad61a"
kernel() { "$bin/agent-kernel" --db "$db" "$@" --json; }

echo "Submitting, claiming and checkpointing one local action for $run"
"$bin/examples/interrupted" "$db" "$run" > "$tmp/ready" &
child=$!
deadline=$((SECONDS + 30))
until grep -qx READY "$tmp/ready" 2>/dev/null; do
    if ! kill -0 "$child" 2>/dev/null || (( SECONDS >= deadline )); then
        echo 'Writer exited early or failed to signal readiness within 30 seconds.' >&2
        exit 1
    fi
    sleep 0.05
done
echo "Killing writer $child during attempt one"
kill -KILL "$child"
status=0
wait "$child" 2>/dev/null || status=$?
child=""
[[ $status == 137 ]] || { echo "Unexpected writer exit $status" >&2; exit 1; }

# Open the unclean database for writing before any read-only commands.
kernel recover | jq -e 'select(.recovered >= 1)'
kernel checkpoint list "$run" | jq -e 'select(length == 1)'
# The first backoff cap is 100 ms. Jitter may also make it immediately due.
sleep 0.15
kernel resume "$run" > "$tmp/result"
jq -e 'select(.state == "Completed" and .remaining_retries == 0 and
    (.tasks | length) == 1 and .tasks[0].action.attempts == 2 and
    .tasks[0].action.completion != null)' "$tmp/result"

echo 'Resubmitting the same action and verifying that the history is unchanged'
jq '{workflow_id, run_id, retry, action_id:.tasks[0].action_id,
    input:.tasks[0].action.input}' "$tmp/result" > "$tmp/script.json"
kernel run --script "$tmp/script.json" > "$tmp/repeated"
kernel inspect "$run" > "$tmp/history"
kernel replay "$run" > "$tmp/replayed"
jq -e --slurpfile result "$tmp/result" --slurpfile repeated "$tmp/repeated" \
    --slurpfile replayed "$tmp/replayed" '
    [.events[].payload] as $log |
    select(.projection == $result[0] and $repeated == $result and $replayed == $result and
        ([$log[] | select(.kind == "ActionStarted") | .attempt] | unique | length) == 2 and
        ([$log[] | select(.kind == "RetryDecided")] | length) == 1 and
        ([$log[] | select(.kind == "ActionFinished")] | length) == 1) |
    [$log[].kind]' "$tmp/history"
echo 'Verified two distinct attempts, one committed completion and matching offline replay.'
