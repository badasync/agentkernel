# ADR 0011 — Workflow action identity

Accepted on merge for #18. Extends ADR 0006.

The caller chooses a UUIDv4 ActionId as the stable step key. The single
writer indexes its raw UUID bytes through IdempotencyKey under WorkflowId.
The journal stores typed mock input with a versioned SHA-256 fingerprint.
Fixed field order, fixed widths and explicit defaults make JSON field order
irrelevant. The numeric value is the mock result on success. Supply no
secrets. Existing TaskQueued history means the default local mock input.

Submission commits intent and queue admission together. Identical submissions
return the original task, including across runs. A duplicate alone creates
no continuation. Different input fails closed. Only the current completed
parent can start a new segment with fresh work. One workflow has a linear
chain. Keys and attempts are retained for the life of the journal, subject
to the database admission limits. Reopening rebuilds both indexes.

A worker must commit ActionStarted before crossing the mock boundary and
present both its current lease and the exact attempt ID to settle. A lost
reply requires reading the task. In-flight and ambiguous tasks cannot be
reclaimed by lease expiry alone. No external operation is performed or
guaranteed exactly once. Reconciliation and retry scheduling are separate
transitions. Terminal replay now boxes the v2 projection to bound enum size.
