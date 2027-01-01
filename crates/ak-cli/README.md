# Local workflow commands

Build with `cargo build --release --locked -p ak-cli`. The binary is
`target/release/agent-kernel`. Choose one database with `--db PATH` on every
invocation. Only one process can own a writable database at a time.

## Submit a local mock action

Save the following as `workflow.json`. Use fresh UUIDv4 values for a new
workflow. Keep all three IDs unchanged to resubmit the same intent safely.

```json
{
  "workflow_id": "2daa1993-358c-43b1-92be-a17f349191f3",
  "run_id": "804d1feb-71fe-4119-84a7-85ad7dbad61a",
  "action_id": "963e46d2-8f1f-4f48-82aa-1289b765f00e",
  "input": { "value": 42 }
}
```

```sh
agent-kernel --db local.redb run --script workflow.json --enqueue-only --json
agent-kernel --db local.redb resume 804d1feb-71fe-4119-84a7-85ad7dbad61a
agent-kernel --db local.redb replay 804d1feb-71fe-4119-84a7-85ad7dbad61a --json
```

Omitting `--enqueue-only` also drives ready work. Missing IDs are generated
on each invocation. Input is required and defaults within it are zero or
false. The supported mock fields are `value` (signed 64-bit result),
`transient_failures` (0–255), `permanent_failure` and `non_idempotent`.
The latter exercises unknown-outcome recovery. No external action executes.
Scripts are limited to 64 KiB. Keep secrets out of persisted inputs.

A root script can include this optional `retry` object. The following
settings are the defaults. An optional `deadline_utc` accepts RFC 3339 UTC.

```json
{
  "policy": {
    "max_attempts": 3,
    "initial_delay_ms": 100,
    "multiplier": 2,
    "max_delay_ms": 60000
  },
  "max_total_retries": 2
}
```

For a continuation, reuse the workflow ID, supply the current completed
run ID as `parent_run_id`, and choose new run and action IDs. Omit `retry`
to inherit the policy and remaining budget. A previously committed action
with identical input returns its original task. Conflicting inputs fail.

## Operate and inspect

| Command | Behavior |
| --- | --- |
| `status RUN_ID` | Read the current tasks, attempts, cancellation and retry budget. |
| `resume RUN_ID` | Drive ready work for the run. Invoke again after a scheduled retry becomes due. |
| `cancel RUN_ID` | Request cooperative cancellation. Completed effects remain recorded. |
| `recover` | Reconcile recoverable work across the database. Use resume for execution. |
| `recover --reconcile TASK_ID --attempt ATTEMPT_ID --outcome completed` | Resolve the exact ambiguous attempt from status. Choices are completed, failed and retry. Choosing retry explicitly permits another attempt. |
| `checkpoint list RUN_ID` | List verified snapshot IDs and prefix sequences. |
| `inspect RUN_ID` | Show the projection and ordered events. |
| `replay RUN_ID` | Reconstruct a terminal run offline. |

Each command accepts `--json`. Exit 0 means the command succeeded. Check
the returned state to distinguish workflow success from pending, failed
or cancelled work. Exit 1 reports an operation error on stderr. Exit 2
indicates invalid command-line usage.

The flight recorder keeps its `demo`, `list`, `inspect`, `replay` and
`export RUN_ID [--output PATH]` commands. Plain list and export cover v1 histories.
Use `list --durable` to discover all v2 run IDs, including unfinished
work whose submitting process exited before printing a generated ID.

The worker runs a database-wide recovery pass before dispatching. Expired
leases, deadlines and due retries can advance in other runs. Only tasks
in the requested run can be claimed and executed. A targeted claim uses
the first eligible task in that run and records a distinct
`RunTaskClaimed` event. The general scheduler retains global FIFO.
A workflow can queue multiple actions by submitting each with
`--enqueue-only` and matching workflow and run IDs, then using `resume`.

The Rust example `interrupted` is for subprocess tests and demonstrations.
It creates a fresh database with a historical clock, starts an action,
prints `READY` after a durable commit and parks until the parent kills it.
A normal `recover` with the current clock sees an expired lease immediately.

The recovery count includes requeued leases, decisions on interrupted
attempts and promoted retries. Deadline expiration can fail a pending
task even when the count is zero. Use status to check the final state.
