use ak_core::{
    ActionId, AttemptId, RunId, StoreError, TaskId, WorkerId, WorkflowId,
    action::{MockAction, Outcome},
    execution::{Lease, Task, TaskState},
    retry::{Decision, Failure, RetryConfig, RetryError, RetryPolicy, StopReason},
};
use ak_store::RedbEventStore;
use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};
use tempfile::TempDir;
use time::{Duration, OffsetDateTime};

const NOW: OffsetDateTime = time::macros::datetime!(2026-12-31 23:59:59.123456789 UTC);
const TRANSIENT: Failure = Failure::Retryable {
    retry_after_ms: None,
};

fn open(dir: &TempDir, clock: &Arc<AtomicI64>) -> RedbEventStore {
    let clock = clock.clone();
    RedbEventStore::open_with_clock(dir.path().join("db"), move || {
        NOW + Duration::milliseconds(clock.load(Ordering::SeqCst))
    })
    .unwrap()
}

fn config(retries: u32) -> RetryConfig {
    RetryConfig {
        policy: RetryPolicy::default(),
        max_total_retries: retries,
        deadline_utc: None,
    }
}

fn submit(db: &RedbEventStore, config: RetryConfig) -> Task {
    db.submit_with_policy(
        WorkflowId::new(),
        RunId::new(),
        ActionId::new(),
        MockAction::default(),
        config,
    )
    .unwrap()
}

fn claim(db: &RedbEventStore, task: TaskId) -> Lease {
    let taken = db.claim_task(WorkerId::new()).unwrap().unwrap();
    assert_eq!(taken.task_id, task);
    let TaskState::Leased(lease) = taken.state else {
        panic!()
    };
    lease
}

fn start(db: &RedbEventStore, task: TaskId) -> (Lease, AttemptId) {
    let lease = claim(db, task);
    (lease, db.start_action(task, lease).unwrap())
}

#[test]
fn restart_preserves_schedule_attempts_checkpoint_and_continuation_budget() {
    let dir = TempDir::new().unwrap();
    let now = Arc::new(AtomicI64::new(0));
    let db = open(&dir, &now);
    let task = submit(&db, config(1));
    let id = task.task_id;
    let (lease, attempt) = start(&db, id);
    assert!(
        db.fail_action(id, lease, AttemptId::new(), TRANSIENT, 1)
            .is_err()
    );
    assert!(matches!(
        db.fail_action(id, lease, attempt, TRANSIENT, u64::MAX),
        Err(StoreError::Retry(RetryError::Resample))
    ));
    let at = NOW + Duration::milliseconds(500);
    assert_eq!(
        db.fail_action(
            id,
            lease,
            attempt,
            Failure::Retryable {
                retry_after_ms: Some(500)
            },
            15
        )
        .unwrap(),
        Decision::RetryAt(at)
    );
    let checkpoint = db.save_checkpoint(task.run_id).unwrap();
    drop(db);
    let db = open(&dir, &now);
    let snapshot = db.checkpoint(checkpoint).unwrap();
    assert_eq!(snapshot.remaining_budget.remaining_retries, 0);
    assert_eq!(snapshot.retry_states[&task.action_id], 1);
    assert_eq!(
        snapshot.pending_actions[&task.action_id],
        (id, TaskState::WaitingRetry(at))
    );
    assert!(
        db.submit_with_policy(
            task.workflow_id,
            task.run_id,
            task.action_id,
            MockAction::default(),
            config(2)
        )
        .is_err()
    );
    assert_eq!(
        db.submit_with_policy(
            task.workflow_id,
            task.run_id,
            task.action_id,
            MockAction::default(),
            config(1)
        )
        .unwrap()
        .state,
        TaskState::WaitingRetry(at)
    );
    now.store(499, Ordering::SeqCst);
    assert_eq!(db.promote_due().unwrap(), 0);
    assert!(db.claim_task(WorkerId::new()).unwrap().is_none());
    now.store(500, Ordering::SeqCst);
    std::thread::scope(|scope| {
        let a = scope.spawn(|| db.promote_due().unwrap());
        let b = scope.spawn(|| db.promote_due().unwrap());
        assert_eq!(a.join().unwrap() + b.join().unwrap(), 1);
    });
    let (second, next) = start(&db, id);
    assert_ne!(attempt, next);
    assert_eq!(second.fencing_token, 2);
    assert_eq!(db.action_record(id).unwrap().attempts, 2);
    assert!(matches!(
        db.fail_action(id, lease, attempt, TRANSIENT, 42),
        Err(StoreError::StaleFencingToken)
    ));
    db.finish_action(id, second, next, Outcome::Completed)
        .unwrap();
    let child = db
        .submit_action(
            task.workflow_id,
            RunId::new(),
            Some(task.run_id),
            ActionId::new(),
            MockAction::default(),
        )
        .unwrap();
    drop(db);
    let db = open(&dir, &now);
    let (lease, attempt) = start(&db, child.task_id);
    assert_eq!(
        db.fail_action(child.task_id, lease, attempt, TRANSIENT, 0)
            .unwrap(),
        Decision::Stop(StopReason::BudgetExhausted)
    );
    assert_eq!(
        db.task(child.task_id).unwrap().unwrap().state,
        TaskState::Failed
    );
}

#[test]
fn deadline_blocks_late_claim_start_and_promotion_but_preserves_unknown_outcomes() {
    let dir = TempDir::new().unwrap();
    let now = Arc::new(AtomicI64::new(0));
    let db = open(&dir, &now);
    let config = RetryConfig {
        deadline_utc: Some(NOW + Duration::milliseconds(100)),
        ..config(5)
    };
    let waiting = submit(&db, config).task_id;
    let (l, a) = start(&db, waiting);
    assert_eq!(
        db.fail_action(waiting, l, a, TRANSIENT, 99).unwrap(),
        Decision::RetryAt(NOW + Duration::milliseconds(99))
    );
    let late = submit(&db, config).task_id;
    let (l, a) = start(&db, late);
    assert_eq!(
        db.fail_action(late, l, a, TRANSIENT, 100).unwrap(),
        Decision::Stop(StopReason::DeadlineExceeded)
    );
    let live = submit(&db, config).task_id;
    let credentials = start(&db, live);
    let leased = submit(&db, config).task_id;
    let lease = claim(&db, leased);
    let queued = submit(&db, config).task_id;
    now.store(100, Ordering::SeqCst);
    assert!(db.start_action(leased, lease).is_err());
    assert!(db.claim_task(WorkerId::new()).unwrap().is_none());
    assert_eq!(db.promote_due().unwrap(), 0);
    drop(db);
    let db = open(&dir, &now);
    for id in [late, waiting, leased, queued] {
        assert_eq!(db.task(id).unwrap().unwrap().state, TaskState::Failed);
    }
    assert_eq!(
        db.task(live).unwrap().unwrap().state,
        TaskState::InFlight(credentials.0)
    );
    db.finish_action(live, credentials.0, credentials.1, Outcome::Completed)
        .unwrap();
}

#[test]
fn interrupted_attempts_require_expiry_pure_input_and_budget() {
    let dir = TempDir::new().unwrap();
    let now = Arc::new(AtomicI64::new(0));
    let db = open(&dir, &now);
    let id = submit(&db, config(2)).task_id;
    let (l, a) = start(&db, id);
    assert!(db.retry_interrupted(id, l, a, 0).is_err());
    let unsafe_input = MockAction {
        non_idempotent: true,
        ..Default::default()
    };
    let uncertain = db
        .submit_with_policy(
            WorkflowId::new(),
            RunId::new(),
            ActionId::new(),
            unsafe_input,
            config(2),
        )
        .unwrap()
        .task_id;
    let (old, attempt) = start(&db, uncertain);
    let legacy = db
        .submit_action(
            WorkflowId::new(),
            RunId::new(),
            None,
            ActionId::new(),
            MockAction::default(),
        )
        .unwrap()
        .task_id;
    let (legacy_lease, legacy_attempt) = start(&db, legacy);
    now.store(30_000, Ordering::SeqCst);
    assert!(db.fail_action(id, l, a, TRANSIENT, 0).is_err());
    assert!(db.retry_interrupted(uncertain, old, attempt, 0).is_err());
    assert_eq!(
        db.retry_interrupted(legacy, legacy_lease, legacy_attempt, 0)
            .unwrap(),
        Decision::Stop(StopReason::BudgetExhausted)
    );
    assert_eq!(
        db.retry_interrupted(id, l, a, 0).unwrap(),
        Decision::RetryAt(l.expires_at)
    );
    assert!(db.retry_interrupted(id, l, a, 0).is_err());
    assert_eq!(db.promote_due().unwrap(), 1);
    assert_eq!(claim(&db, id).fencing_token, 2);
    assert!(db.claim_task(WorkerId::new()).unwrap().is_none());
}

#[test]
fn maximum_hint_is_capped_and_attempt_limit_survives_restart() {
    let dir = TempDir::new().unwrap();
    let now = Arc::new(AtomicI64::new(0));
    let db = open(&dir, &now);
    let id = submit(&db, config(10)).task_id;
    let (l, a) = start(&db, id);
    let hint = Failure::Retryable {
        retry_after_ms: Some(u64::MAX),
    };
    let at = NOW + Duration::minutes(1);
    assert_eq!(
        db.fail_action(id, l, a, hint, u64::MAX - 100).unwrap(),
        Decision::RetryAt(at)
    );
    drop(db);
    now.store(60_000, Ordering::SeqCst);
    for expected in [
        Decision::RetryAt(at),
        Decision::Stop(StopReason::AttemptsExhausted),
    ] {
        let db = open(&dir, &now);
        assert_eq!(db.promote_due().unwrap(), 1);
        let (l, a) = start(&db, id);
        assert_eq!(db.fail_action(id, l, a, TRANSIENT, 0).unwrap(), expected);
    }
}

#[test]
fn reopening_rejects_a_validly_digested_continuation_budget_reset() {
    use ak_core::execution::{ExecutionEvent, ExecutionPayload};
    use redb::{Database, ReadableTable, TableDefinition};
    let dir = TempDir::new().unwrap();
    let now = Arc::new(AtomicI64::new(0));
    let db = open(&dir, &now);
    let task = submit(&db, config(1));
    let (l, a) = start(&db, task.task_id);
    db.finish_action(task.task_id, l, a, Outcome::Completed)
        .unwrap();
    let child = RunId::new();
    db.submit_action(
        task.workflow_id,
        child,
        Some(task.run_id),
        ActionId::new(),
        MockAction::default(),
    )
    .unwrap();
    drop(db);
    let path = dir.path().join("db");
    {
        let db = Database::create(&path).unwrap();
        let tx = db.begin_write().unwrap();
        {
            let mut table = tx
                .open_table(TableDefinition::<u64, &str>::new("execution_events"))
                .unwrap();
            let (key, event) = table
                .iter()
                .unwrap()
                .map(|row| {
                    let (k, v) = row.unwrap();
                    (
                        k.value(),
                        serde_json::from_str::<ExecutionEvent>(v.value()).unwrap(),
                    )
                })
                .find(|(_, e)| e.run_id == child && e.sequence == 3)
                .unwrap();
            let forged = ExecutionEvent::new(
                event.event_id,
                event.run_id,
                event.sequence,
                event.timestamp_utc,
                event.causation_id,
                ExecutionPayload::RetryConfigured {
                    config: config(2),
                    remaining_retries: 2,
                },
            )
            .unwrap();
            let row = serde_json::to_string(&forged).unwrap();
            table.insert(key, row.as_str()).unwrap();
        }
        tx.commit().unwrap();
    }
    assert!(matches!(
        RedbEventStore::open_read_only(path),
        Err(StoreError::Corruption(_))
    ));
}
