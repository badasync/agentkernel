# ADR 0010 — Worker fencing and lease recovery

Accepted on merge for #16. Extends ADRs 0006, 0008 and 0009.

One process owns the redb writer. Async workers submit bounded commands
through StorageWorker. At most 16 tasks can acquire concurrent leases per
database under the new admission policy. Older histories with more leased
tasks remain readable. New claims wait for capacity. Expired tasks still
occupy capacity until explicit scheduler recovery.

A claim grants 30 seconds. A worker must renew before expiry and use the
returned lease for subsequent operations. The store samples trusted UTC
after acquiring the writer. A matching task, worker ID, random token, fence
and current expiry are required, with now strictly before expiry. A heartbeat
cannot shorten a lease. An unchanged expiry needs no journal write.
Deployment assumes a trustworthy UTC clock. Wall-clock changes may advance
or delay expiration. Fences survive clock changes and restarts.

Only an expired, unstarted lease can return directly to the FIFO tail.
The reducer retains its generation and checks the next increment. A claim
generates a fresh token. Worker checkpoints record the owning lease and
commit with a snapshot derived from the verified prefix. Scheduler snapshots
remain separate and accept no worker state. Both replay without a clock.
Fencing protects database writes within this trusted process. It cannot
revoke an operation in an external system or authenticate local callers.
Future in-flight actions require recovery classification before requeue.
