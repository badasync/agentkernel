# ADR 0013 — Recovering a verified execution prefix

Accepted on merge for #19. The single owning process verifies every journal
row and checkpoint on open as specified in ADR 0009. The reconstructed
projection already includes events after the last checkpoint. We deliberately
retain the full scan to verify cross-run ownership, key uniqueness and budgets.
No snapshot is trusted as an independent dispatch source.

Before admission there is no work. Queued or leased actions have persisted
intent. An unstarted expired lease can return to the FIFO. A start without a
result remains in flight until its lease expires. Automatic retry applies
only to a pure mock action with remaining budget and time. An unknown
non-idempotent outcome blocks new dispatch in that run. The operator must
identify the exact ambiguous attempt to record success, failure or authorize
a bounded retry. That authorization can duplicate a real effect. The kernel
does not contact any external system.

Recovery commits one transition or scheduler batch at a time. Repeat the
pass after a lost response. Completed and failed tasks are retained. No
restart creates a continuation or transfers a still-valid credential.
