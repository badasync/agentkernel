# ADR 0014 — Cooperative cancellation (#22)

Accepted on merge. One writer orders request, acknowledgement and result events.
The request revokes queued, delayed and unstarted work in the same commit.
Started workers retain only the ability to record outcomes or acknowledge
a safe stop before effects. Recovery can retire an expired pure mock attempt.
An expired non-idempotent attempt becomes ambiguous and requires an explicit
result. Reconciliation cannot restart cancelled work. A late known result
is preserved, and all-completed work wins over a request. A failure wins
over partial cancellation. Cancellation never reverses a committed effect.

This refines ADR 0006. Repeated requests and requests against terminal
runs succeed without appending another event. Read the execution projection
to distinguish a prior terminal outcome from an accepted request.
