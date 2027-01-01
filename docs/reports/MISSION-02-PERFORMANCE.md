# Mission 02 storage performance

## Scope and reproduction

This baseline measures the integrated recovery, cancellation and targeted claim code
with the benchmark in this change. One case measures reopening and reclaiming expired, unstarted leases.
Another recovers a pure action after abrupt subprocess exit.

```sh
cargo build --locked --release -p ak-store --example measure
target/release/examples/measure  # warm-up
for sample in 1 2 3 4 5; do target/release/examples/measure; done
```

The benchmark creates temporary databases and removes them on normal exit.
No existing database path is accepted. Each invocation prints its own metrics.
The Linux peak RSS measurement reads VmHWM from /proc/self/status. On other
systems use the platform process profiler for peak RSS.

## Environment and workload

- Linux 7.0.0-56-generic x86_64, Intel Core i7-10750H, six cores and
  twelve hardware threads, 15.4 GiB RAM, ext4 on TEAM TM8FP6512G NVMe.
  Shared development machine with normal page caching, concurrent builds and frequency scaling.
- Rust 1.92.0 release profile, thin LTO, one codegen unit, redb 5.0.1,
  immediate durability. All calls use the synchronous store. No async
  channel, external action, or provider is involved.
- Append one v1 run in 512 individual commits with a start, 510 checkpoint
  markers and completion. Construct events before timing. Verify readback.
  Replay the loaded history 100 times using the pure projection, including
  cloning and validation. V1 markers have no snapshot bodies.
- Submit 128 tasks in a single new v2 workflow with pregenerated IDs,
  using the default mock input. Resubmit all 128 actions with identical IDs
  and inputs, then save 32 scheduler snapshots. The dedup metric includes
  the entire idempotent submission transaction, including writer admission
  and validation. Claim 16 tasks and close the store.
  Advance a virtual UTC clock by 31 seconds. Measure verified reopen and
  transactional requeue separately. File sizes report logical lengths.
- In two separate fresh databases, each with 128 tasks, compare one and
  four threads over eight synchronized batches of 16 successful claims.
  Advance virtual time and requeue between batches outside timing.
  Throughput includes barrier release and joins. Request latency includes
  writer contention. Wall time uses Instant throughout.
- In a separate fresh database a subprocess persists one pure action, a
  claim, a checkpoint and the start of the first attempt. It exits without
  running destructors. Advance the virtual clock by 31 seconds. Time the
  parent's verified open and recovery through committing a retry schedule
  with a fixed random sample of 25. Exclude process startup, actual waiting
  and the next attempt. Peak RSS measures the parent process alone.
- Report medians across five fresh processes after one discarded warm-up.
  Within each process use nearest-rank percentiles over 32 checkpoints or
  128 requests per operation and thread configuration. UUIDs vary between trials. Timings
  describe this workload and environment only.

## Measurements

| Metric | Trial 1 | Trial 2 | Trial 3 | Trial 4 | Trial 5 | Median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `empty_bytes` | 73728 | 73728 | 73728 | 73728 | 73728 | 73728 |
| `v1_append_per_s` | 625 | 635 | 611 | 618 | 642 | 625 |
| `v1_replay_per_s` | 559033 | 785179 | 637210 | 510003 | 722004 | 637210 |
| `after_append_bytes` | 561152 | 561152 | 561152 | 561152 | 561152 | 561152 |
| `submit_p50_us` | 1501.71 | 1373.13 | 1382.44 | 1438.52 | 1365.75 | 1382.44 |
| `submit_p95_us` | 3078.74 | 2358.26 | 2500.41 | 2837.25 | 2372.05 | 2500.41 |
| `dedup_p50_us` | 1380.01 | 1336.66 | 1349.98 | 1356.00 | 1357.91 | 1356.00 |
| `dedup_p95_us` | 1818.43 | 1725.73 | 1748.00 | 1705.54 | 1744.59 | 1744.59 |
| `submit_per_s` | 549 | 635 | 635 | 590 | 655 | 635 |
| `after_submit_bytes` | 839680 | 839680 | 561152 | 839680 | 835584 | 839680 |
| `checkpoint_p50_us` | 4548.63 | 2823.24 | 2813.51 | 2773.85 | 2564.99 | 2813.51 |
| `checkpoint_p95_us` | 11321.34 | 4878.09 | 3913.67 | 3408.17 | 3802.94 | 3913.67 |
| `after_checkpoint_bytes` | 1675264 | 1675264 | 1118208 | 1675264 | 1667072 | 1675264 |
| `verified_reopen_us` | 27806.08 | 24119.97 | 23102.75 | 24420.97 | 19355.78 | 24119.97 |
| `reclaim_us` | 2090.42 | 1677.90 | 2067.75 | 1629.07 | 1441.24 | 1677.90 |
| `reopen_and_reclaim_us` | 29896.51 | 25797.88 | 25170.51 | 26050.04 | 20797.02 | 25797.88 |
| `final_bytes` | 1675264 | 1675264 | 1118208 | 1675264 | 1658880 | 1675264 |
| `claim_1_per_s` | 374 | 664 | 620 | 616 | 648 | 620 |
| `claim_1_p50_us` | 1767.21 | 1362.78 | 1384.15 | 1421.37 | 1366.97 | 1384.15 |
| `claim_1_p95_us` | 6408.40 | 2335.55 | 2452.82 | 2714.77 | 2381.23 | 2452.82 |
| `claim_4_per_s` | 606 | 605 | 594 | 640 | 618 | 606 |
| `claim_4_p50_us` | 1502.89 | 1471.31 | 1513.95 | 1421.91 | 1448.40 | 1471.31 |
| `claim_4_p95_us` | 19260.76 | 19919.66 | 19696.84 | 19264.09 | 19970.69 | 19696.84 |
| `crash_recovery_us` | 11656.32 | 12155.69 | 67423.72 | 12015.28 | 11892.05 | 12015.28 |
| `peak_rss_kib` | 6080 | 6344 | 6108 | 6032 | 6332 | 6108 |

The suffix `_us` denotes microseconds. Rates count events, submissions or
claims per second. Logical file lengths can change in chunks as redb
allocates pages. The final database grew by 1,044,480 to 1,601,536 bytes
from initialization.

## Interpretation

The four-thread claim benchmark includes time waiting for the single writer.
Tail latency and throughput depend on host load. Verified reopen includes
validation of the mixed database. Crash recovery uses a smaller database
with one unfinished action and excludes waiting for the lease to expire.

The results cover a shared Linux machine and small, warm-cache datasets.
They cannot predict cold restarts, operator reconciliation latency, power
loss, larger histories or other hardware. The spread across trials argues
for repeating these measurements on an idle machine before tuning.
