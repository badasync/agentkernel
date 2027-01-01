# Mission 02 storage performance

## Scope and reproduction

This baseline measures the store at `a613035` with the benchmark in this
change. One case measures reopening and reclaiming expired, unstarted leases.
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
| `v1_append_per_s` | 759 | 806 | 491 | 385 | 331 | 491 |
| `v1_replay_per_s` | 768572 | 766941 | 175092 | 170399 | 405010 | 405010 |
| `after_append_bytes` | 561152 | 561152 | 561152 | 561152 | 561152 | 561152 |
| `submit_p50_us` | 1053.56 | 1061.80 | 1477.89 | 1519.63 | 1475.38 | 1475.38 |
| `submit_p95_us` | 2036.25 | 1900.62 | 5255.43 | 5737.84 | 5403.93 | 5255.43 |
| `dedup_p50_us` | 1030.87 | 1020.88 | 1032.71 | 1047.61 | 1051.14 | 1032.71 |
| `dedup_p95_us` | 1803.04 | 1360.59 | 2474.49 | 2958.45 | 3768.47 | 2474.49 |
| `submit_per_s` | 789 | 794 | 456 | 419 | 464 | 464 |
| `after_submit_bytes` | 839680 | 839680 | 839680 | 561152 | 561152 | 839680 |
| `checkpoint_p50_us` | 3062.85 | 2641.61 | 3417.32 | 5056.86 | 6109.69 | 3417.32 |
| `checkpoint_p95_us` | 9332.10 | 3850.92 | 7121.18 | 10179.35 | 8956.69 | 8956.69 |
| `after_checkpoint_bytes` | 1675264 | 1675264 | 1675264 | 1118208 | 1118208 | 1675264 |
| `verified_reopen_us` | 23701.91 | 17813.03 | 30671.90 | 27169.33 | 65094.52 | 27169.33 |
| `reclaim_us` | 1725.11 | 1422.56 | 2564.05 | 1703.41 | 9860.66 | 1725.11 |
| `reopen_and_reclaim_us` | 25427.02 | 19235.60 | 33235.95 | 28872.74 | 74955.18 | 28872.74 |
| `final_bytes` | 1675264 | 1658880 | 1675264 | 1110016 | 1118208 | 1658880 |
| `claim_1_per_s` | 835 | 759 | 341 | 289 | 391 | 391 |
| `claim_1_p50_us` | 1034.88 | 1071.02 | 1751.04 | 1999.84 | 1696.85 | 1696.85 |
| `claim_1_p95_us` | 1869.86 | 2246.19 | 6541.02 | 8625.18 | 5814.79 | 5814.79 |
| `claim_4_per_s` | 808 | 647 | 336 | 353 | 395 | 395 |
| `claim_4_p50_us` | 1080.49 | 1245.34 | 3435.01 | 3477.62 | 3042.50 | 3042.50 |
| `claim_4_p95_us` | 14970.44 | 19387.29 | 34254.70 | 31041.77 | 26369.39 | 26369.39 |
| `crash_recovery_us` | 9848.98 | 12590.43 | 19202.27 | 16001.63 | 14332.38 | 14332.38 |
| `peak_rss_kib` | 6004 | 6120 | 6200 | 6300 | 5972 | 6120 |

The suffix `_us` denotes microseconds. Rates count events, submissions or
claims per second. Logical file lengths can change in chunks as redb
allocates pages. The final database grew by 1,036,288 to 1,601,536 bytes
from initialization.

## Interpretation

The four-thread p95 claim time exceeded the single-thread p95 in each
trial. Median throughput was similar at 395 and 391 claims per second.
Longer queueing at a single writer can affect tail latency. Reopening and
validating the mixed database took longer than the requeue transaction
in every trial. The two recovery workloads use different history sizes.

The results cover a shared Linux machine and small, warm-cache datasets.
They cannot predict cold restarts, operator reconciliation latency, power
loss, larger histories or other hardware. The spread across trials argues
for repeating these measurements on an idle machine before tuning.
