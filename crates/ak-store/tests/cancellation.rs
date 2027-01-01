use ak_core::{
    ActionId, RunId, WorkerId, WorkflowId,
    action::{MockAction, Outcome, Resolution},
    execution::{ExecutionState, Lease, Task, TaskState},
    retry::{Failure, RetryConfig},
};
use ak_store::RedbEventStore;
use tempfile::TempDir;
use time::OffsetDateTime;

fn setup(dir: &TempDir, unknown: bool) -> (RedbEventStore, Task, Lease) {
    let db = RedbEventStore::open_with_clock(dir.path().join("db"), || OffsetDateTime::UNIX_EPOCH)
        .unwrap();
    let t = db
        .submit_with_policy(
            WorkflowId::new(),
            RunId::new(),
            ActionId::new(),
            MockAction {
                non_idempotent: unknown,
                ..Default::default()
            },
            RetryConfig {
                policy: Default::default(),
                max_total_retries: 2,
                deadline_utc: None,
            },
        )
        .unwrap();
    let TaskState::Leased(l) = db.claim_task(WorkerId::new()).unwrap().unwrap().state else {
        panic!()
    };
    (db, t, l)
}

#[test]
fn cancellation_revokes_pending_and_delayed_siblings_and_fences_ack() {
    let dir = TempDir::new().unwrap();
    let (db, t, l) = setup(&dir, false);
    let a = db.start_action(t.task_id, l).unwrap();
    db.fail_action(
        t.task_id,
        l,
        a,
        Failure::Retryable {
            retry_after_ms: Some(500),
        },
        1,
    )
    .unwrap();
    let submit = || {
        db.submit_action(
            t.workflow_id,
            t.run_id,
            None,
            ActionId::new(),
            MockAction::default(),
        )
        .unwrap()
    };
    let active = submit();
    let unstarted = submit();
    submit();
    let claim = || {
        let TaskState::Leased(lease) = db.claim_task(WorkerId::new()).unwrap().unwrap().state
        else {
            panic!()
        };
        lease
    };
    let owner = claim();
    db.start_action(active.task_id, owner).unwrap();
    let revoked = claim();
    db.cancel_run(t.run_id).unwrap();
    assert!(db.start_action(unstarted.task_id, revoked).is_err());
    assert!(db.acknowledge_cancel(active.task_id, l).is_err());
    db.acknowledge_cancel(active.task_id, owner).unwrap();
    drop(db);
    let db = RedbEventStore::open(dir.path().join("db")).unwrap();
    db.cancel_run(t.run_id).unwrap();
    assert_eq!(db.recover(|| 0).unwrap(), 0);
    let run = db.execution(t.run_id).unwrap();
    assert!(run.tasks().all(|t| t.state == TaskState::Cancelled));
    assert_eq!(run.state(), ExecutionState::Cancelled);
}

#[test]
fn expired_cancellation_preserves_unknown_effects() {
    for unknown in [true, false] {
        let dir = TempDir::new().unwrap();
        let (db, t, l) = setup(&dir, unknown);
        let a = db.start_action(t.task_id, l).unwrap();
        db.cancel_run(t.run_id).unwrap();
        drop(db);
        let db = RedbEventStore::open(dir.path().join("db")).unwrap();
        assert!(db.acknowledge_cancel(t.task_id, l).is_err());
        db.recover(|| panic!()).unwrap();
        if unknown {
            assert!(db.execution(t.run_id).unwrap().awaiting_reconciliation());
            assert!(db.reconcile(t.task_id, a, Resolution::Retry).is_err());
            db.reconcile(t.task_id, a, Resolution::Completed).unwrap();
            assert_eq!(
                db.execution(t.run_id).unwrap().state(),
                ExecutionState::Completed
            );
        } else {
            assert_eq!(
                db.execution(t.run_id).unwrap().state(),
                ExecutionState::Cancelled
            );
        }
    }
}

#[test]
fn committed_success_survives_concurrent_cancel() {
    let dir = TempDir::new().unwrap();
    let (db, t, l) = setup(&dir, true);
    let a = db.start_action(t.task_id, l).unwrap();
    std::thread::scope(|s| {
        s.spawn(|| db.cancel_run(t.run_id).unwrap());
        s.spawn(|| {
            db.finish_action(t.task_id, l, a, Outcome::Completed)
                .unwrap()
        });
    });
    assert_eq!(
        db.execution(t.run_id).unwrap().state(),
        ExecutionState::Completed
    );
    assert!(db.action_record(t.task_id).unwrap().completion.is_some());
}

#[test]
fn late_known_failure_stops_without_consuming_retry_credit() {
    use ak_core::retry::{Decision, StopReason};
    for (failure, reason) in [
        (Failure::Permanent, StopReason::Permanent),
        (
            Failure::Retryable {
                retry_after_ms: None,
            },
            StopReason::CancellationRequested,
        ),
    ] {
        let dir = TempDir::new().unwrap();
        let (db, t, l) = setup(&dir, true);
        let attempt = db.start_action(t.task_id, l).unwrap();
        db.cancel_run(t.run_id).unwrap();
        assert_eq!(
            db.fail_action(t.task_id, l, attempt, failure, 0).unwrap(),
            Decision::Stop(reason)
        );
        drop(db);
        let db = RedbEventStore::open(dir.path().join("db")).unwrap();
        let projection = db.execution(t.run_id).unwrap();
        assert_eq!(projection.state(), ExecutionState::Failed);
        assert_eq!(projection.remaining_retries(), 2);
    }
}
