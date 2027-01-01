#![forbid(unsafe_code)]
//! Local benchmark. Run with cargo run --locked --release -p ak-store --example measure.
use ak_core::{
    ActionId, CorrelationId, EventEnvelope, EventPayload, EventStore, RunId, RunProjection,
    WorkerId, WorkflowId, action::MockAction, execution::TaskState, retry::RetryConfig,
};
use ak_store::{MAX_ACTIVE_LEASES, RedbEventStore};
use std::{
    hint::black_box,
    path::Path,
    sync::{
        Arc, Barrier,
        atomic::{AtomicI64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use time::OffsetDateTime;

const EVENTS: u64 = 512;
const TASKS: usize = 128;
const BATCHES: usize = 8;

fn timed<T>(operation: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let value = operation();
    (value, start.elapsed())
}

fn latency(label: &str, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    for p in [50, 95] {
        let elapsed = samples[(samples.len() * p).div_ceil(100) - 1];
        println!("{label}_p{p}_us {:.2}", elapsed.as_secs_f64() * 1e6);
    }
}

fn rate(label: &str, ops: u64, elapsed: Duration) {
    println!("{label}_per_s {:.0}", ops as f64 / elapsed.as_secs_f64());
}

fn history(store: &RedbEventStore) {
    let id = RunId::new();
    let mut parent = None;
    let events: Vec<_> = (1..=EVENTS)
        .map(|sequence| {
            let payload = match sequence {
                1 => EventPayload::RunStarted {
                    objective: "measure".into(),
                },
                EVENTS => EventPayload::RunCompleted {
                    outcome: "ok".into(),
                },
                _ => EventPayload::CheckpointSaved {
                    checkpoint_id: sequence.to_string(),
                    last_sequence: sequence - 1,
                },
            };
            let event = EventEnvelope::new(
                id,
                sequence,
                OffsetDateTime::UNIX_EPOCH,
                CorrelationId::for_run(id),
                parent,
                payload,
            );
            parent = Some(event.event_id);
            event
        })
        .collect();
    let (_, elapsed) = timed(|| {
        for event in &events {
            store
                .append(event.sequence, std::slice::from_ref(event))
                .unwrap();
        }
    });
    rate("v1_append", EVENTS, elapsed);
    let recorded = store.read(id).unwrap();
    assert_eq!(recorded, events);
    let (_, elapsed) = timed(|| {
        for _ in 0..100 {
            black_box(RunProjection::from_events(recorded.iter().cloned()).unwrap());
        }
    });
    rate("v1_replay", EVENTS * 100, elapsed);
}

fn enqueue(store: &RedbEventStore, measure: bool) -> (RunId, Duration) {
    let workflow = WorkflowId::new();
    let run = RunId::new();
    let ids: Vec<_> = (0..TASKS).map(|_| ActionId::new()).collect();
    let mut samples = Vec::with_capacity(TASKS);
    let (_, elapsed) = timed(|| {
        for &action in &ids {
            samples.push(
                timed(|| {
                    store
                        .submit_action(workflow, run, None, action, MockAction::default())
                        .unwrap()
                })
                .1,
            );
        }
    });
    if measure {
        latency("submit", samples);
        let hits = ids
            .into_iter()
            .map(|action| {
                let (task, delay) = timed(|| {
                    store
                        .submit_action(workflow, run, None, action, MockAction::default())
                        .unwrap()
                });
                assert_eq!(task.action_id, action);
                delay
            })
            .collect();
        latency("dedup", hits);
    }
    (run, elapsed)
}

fn open(path: &Path, clock: &Arc<AtomicI64>) -> RedbEventStore {
    let clock = Arc::clone(clock);
    RedbEventStore::open_with_clock(path, move || {
        OffsetDateTime::from_unix_timestamp(clock.load(Ordering::Relaxed)).unwrap()
    })
    .unwrap()
}

fn claims(path: &Path, workers: usize) {
    let now = Arc::new(AtomicI64::new(0));
    let store = &open(path, &now);
    enqueue(store, false);
    assert_eq!(MAX_ACTIVE_LEASES % workers, 0);
    let mut latencies = Vec::new();
    let mut wall = Duration::ZERO;
    for _ in 0..BATCHES {
        let ready = Barrier::new(workers + 1);
        thread::scope(|scope| {
            let jobs: Vec<_> = (0..workers)
                .map(|_| {
                    scope.spawn(|| {
                        let worker = WorkerId::new();
                        ready.wait();
                        ready.wait();
                        (0..MAX_ACTIVE_LEASES / workers)
                            .map(|_| timed(|| store.claim_task(worker).unwrap().unwrap()).1)
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            ready.wait();
            let start = Instant::now();
            ready.wait();
            for job in jobs {
                latencies.extend(job.join().unwrap());
            }
            wall += start.elapsed();
        });
        now.fetch_add(31, Ordering::Relaxed);
        assert_eq!(store.requeue_expired().unwrap(), MAX_ACTIVE_LEASES);
    }
    rate(&format!("claim_{workers}"), latencies.len() as u64, wall);
    latency(&format!("claim_{workers}"), latencies);
}

// Exit without closing redb, after the in-flight event is durable.
fn interrupt(run: RunId) -> ! {
    std::fs::create_dir(run.to_string()).unwrap();
    let path = Path::new(&run.to_string()).join("interrupted.redb");
    let db = RedbEventStore::open_with_clock(path, || OffsetDateTime::UNIX_EPOCH).unwrap();
    let task = db
        .submit_with_policy(
            WorkflowId::new(),
            run,
            ActionId::new(),
            MockAction::default(),
            RetryConfig {
                policy: Default::default(),
                max_total_retries: 1,
                deadline_utc: None,
            },
        )
        .unwrap();
    let TaskState::Leased(owner) = db.claim_task(WorkerId::new()).unwrap().unwrap().state else {
        panic!()
    };
    db.save_worker_checkpoint(task.task_id, owner).unwrap();
    db.start_action(task.task_id, owner).unwrap();
    std::process::exit(77)
}

fn crash_recovery(dir: &Path) {
    let run = RunId::new();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .arg(run.to_string())
        .current_dir(dir)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(77));
    let path = dir.join(run.to_string()).join("interrupted.redb");
    let (db, elapsed) = timed(|| {
        let db = RedbEventStore::open_with_clock(path, || {
            OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(31)
        })
        .unwrap();
        assert_eq!(db.recover(|| 25).unwrap(), 1);
        db
    });
    assert_eq!(db.execution(run).unwrap().remaining_retries(), 0);
    println!("crash_recovery_us {:.2}", elapsed.as_secs_f64() * 1e6);
}

fn main() {
    if let Some(arg) = std::env::args().nth(1) {
        interrupt(arg.parse().unwrap());
    }
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mixed.redb");
    let now = Arc::new(AtomicI64::new(0));
    let store = open(&path, &now);
    let size = || path.metadata().unwrap().len();
    println!("empty_bytes {}", size());
    history(&store);
    println!("after_append_bytes {}", size());
    let (run, elapsed) = enqueue(&store, true);
    rate("submit", TASKS as u64, elapsed);
    println!("after_submit_bytes {}", size());
    let snapshots = (0..32)
        .map(|_| timed(|| store.save_checkpoint(run).unwrap()).1)
        .collect();
    latency("checkpoint", snapshots);
    println!("after_checkpoint_bytes {}", size());
    for _ in 0..MAX_ACTIVE_LEASES {
        store.claim_task(WorkerId::new()).unwrap().unwrap();
    }
    drop(store);
    now.store(31, Ordering::Relaxed);
    let (store, reopen) = timed(|| open(&path, &now));
    let (count, reclaim) = timed(|| store.requeue_expired().unwrap());
    assert_eq!(count, MAX_ACTIVE_LEASES);
    println!("verified_reopen_us {:.2}", reopen.as_secs_f64() * 1e6);
    println!("reclaim_us {:.2}", reclaim.as_secs_f64() * 1e6);
    println!(
        "reopen_and_reclaim_us {:.2}",
        (reopen + reclaim).as_secs_f64() * 1e6
    );
    drop(store);
    println!("final_bytes {}", size());

    for workers in [1, 4] {
        claims(&dir.path().join(format!("claims-{workers}.redb")), workers);
    }
    crash_recovery(dir.path());
    if let Ok(status) = std::fs::read_to_string("/proc/self/status")
        && let Some(peak) = status.lines().find(|line| line.starts_with("VmHWM:"))
    {
        println!("peak_rss_kib {}", peak.split_whitespace().nth(1).unwrap());
    }
}
