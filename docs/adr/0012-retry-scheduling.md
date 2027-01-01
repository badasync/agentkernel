# ADR 0012 — Durable retry schedules

Accepted on merge for #21. Extends ADRs 0006, 0010 and 0011.

## Configuration and bounds

Use `submit_with_policy` on the first root action. Its transaction writes
`RetryConfigured` immediately after `RunStarted`, before the first intent.
The event records the policy, optional UTC deadline and workflow retry
balance. Further submissions cannot reset it. A continuation copies its
completed parent's policy, deadline and remaining balance. The global
journal reducer checks this relationship on commit and reopen. Unconfigured
histories keep a zero retry allowance and their original snapshot encoding.

For reproducible arithmetic the multiplier is a positive integer. Delays
are integer milliseconds from 1 through 86,400,000. The action limit of
1–256 attempts includes the first start. Default policy permits three
attempts with a 100 ms initial cap, multiplier 2 and 60 s maximum. The
workflow allowance is a separate u32 count. Storage admission limits still
apply. No budget reserves space in the journal.

## Decisions and recovery

A worker reports a known failure using its lease and attempt ID. Unknown
outcomes require the ambiguity path. The scheduler can classify an expired
in-flight attempt as interrupted only for a pure mock action. Both paths
verify the exact credential, action state and attempt under the writer.
Permanent failures and exhausted budgets stop. `ActionFinished` with a
failed outcome remains an explicit terminal failure.

The runtime supplies a uniform u64. The pure reducer uses rejection
sampling to select a whole millisecond from zero through the exponential
cap inclusive, then applies the Retry-After floor and clamps to the maximum.
A rejected sample aborts admission. Callers must bound redraws, as
`sample_decision` does with 16 draws. The writer samples UTC after acquiring
the transaction. `RetryDecided` records the report, accepted sample and
either a stop reason or the next attempt time. Replay checks the decision
from the recorded inputs without a clock or random generator.

A scheduled retry consumes one workflow credit in the same commit.
Checkpoints retain the balance, attempt counts and waiting timestamps.
`promote_due` queues eligible tasks by due time and task ID behind earlier
FIFO work. A new claim increments the fence. A new start increments the
attempt count. The original action ID and input remain unchanged.

The deadline is exclusive. Claim, promotion and abandoned lease recovery
fail overdue pending work, releasing its capacity. Starting a previously
claimed task at or beyond the deadline is rejected. The next scheduler
pass records its failure. A deadline cannot resolve an in-flight outcome.
UTC changes can advance or delay scheduling. The store does not run a
timer thread. The owner must drive promotion and supply independent draws.
