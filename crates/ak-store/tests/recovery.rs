use ak_core::{
    ActionId, AttemptId, RunId, VersionedEvent, WorkerId, WorkflowId,
    action::{MockAction, Resolution},
    execution::{ExecutionState, RecordedRun, TaskState},
    retry::RetryConfig,
};
use ak_store::RedbEventStore;
use tempfile::TempDir;
use time::OffsetDateTime;

#[test]
fn validated_prefix_recovers_expired_attempt_according_to_effect_class() {
    for unknown in [true, false] {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("db");
        let db = RedbEventStore::open_with_clock(&path, || OffsetDateTime::UNIX_EPOCH).unwrap();
        let run = RunId::new();
        let task = db
            .submit_with_policy(
                WorkflowId::new(),
                run,
                ActionId::new(),
                MockAction {
                    non_idempotent: unknown,
                    ..Default::default()
                },
                RetryConfig {
                    policy: Default::default(),
                    max_total_retries: 1,
                    deadline_utc: None,
                },
            )
            .unwrap();
        let id = task.task_id;
        let checkpoint = db.save_checkpoint(run).unwrap();
        let TaskState::Leased(lease) = db.claim_task(WorkerId::new()).unwrap().unwrap().state
        else {
            panic!()
        };
        let attempt = db.start_action(id, lease).unwrap();
        assert_eq!(db.recover(|| 0).unwrap(), 0);
        drop(db);
        let db = RedbEventStore::open_with_clock(&path, move || lease.expires_at).unwrap();
        assert_eq!(db.checkpoint(checkpoint).unwrap().run_id, run);
        assert!(db.recover(|| 0).unwrap() > 0);
        assert_eq!(db.recover(|| 0).unwrap(), 0);
        if unknown {
            assert!(db.execution(run).unwrap().awaiting_reconciliation());
            assert!(db.claim_task(WorkerId::new()).unwrap().is_none());
            assert!(
                db.reconcile(id, AttemptId::new(), Resolution::Completed)
                    .is_err()
            );
            db.reconcile(id, attempt, Resolution::Completed).unwrap();
            assert!(db.reconcile(id, attempt, Resolution::Retry).is_err());
            assert_eq!(
                db.execution(run).unwrap().state(),
                ExecutionState::Completed
            );
            let events = db.execution_events(run).unwrap();
            RecordedRun::replay(events.into_iter().map(VersionedEvent::V2), 100).unwrap();
        } else {
            assert_eq!(db.execution(run).unwrap().remaining_retries(), 0);
            assert_eq!(db.task(id).unwrap().unwrap().state, TaskState::Queued);
        }
    }
}

#[test]
fn ambiguity_blocks_siblings_but_other_workflows_progress() {
    let dir = TempDir::new().unwrap();
    let db = RedbEventStore::open(dir.path().join("db")).unwrap();
    let w = WorkflowId::new();
    let r = RunId::new();
    let input = MockAction {
        non_idempotent: true,
        ..Default::default()
    };
    let first = db
        .submit_with_policy(
            w,
            r,
            ActionId::new(),
            input,
            RetryConfig {
                policy: Default::default(),
                max_total_retries: 1,
                deadline_utc: None,
            },
        )
        .unwrap();
    let sibling = db
        .submit_action(w, r, None, ActionId::new(), input)
        .unwrap();
    let other = db
        .submit_action(
            WorkflowId::new(),
            RunId::new(),
            None,
            ActionId::new(),
            input,
        )
        .unwrap();
    let claim = || db.claim_task(WorkerId::new()).unwrap().unwrap();
    let TaskState::Leased(l) = claim().state else {
        panic!()
    };
    let attempt = db.start_action(first.task_id, l).unwrap();
    db.finish_action(
        first.task_id,
        l,
        attempt,
        ak_core::action::Outcome::Ambiguous,
    )
    .unwrap();
    assert_eq!(claim().task_id, other.task_id);
    assert!(db.claim_task(WorkerId::new()).unwrap().is_none());
    db.reconcile(first.task_id, attempt, Resolution::Retry)
        .unwrap();
    assert_eq!(db.execution(r).unwrap().remaining_retries(), 0);
    assert_eq!(claim().task_id, sibling.task_id);
    assert_eq!(claim().task_id, first.task_id);
    drop(db);
    RedbEventStore::open(dir.path().join("db")).unwrap();
}

#[test]
fn replay_preserves_pre_barrier_sibling_claim() {
    use ak_core::{
        EventId,
        execution::{ExecutionEvent, ExecutionPayload},
    };
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("db");
    let db = RedbEventStore::open(&path).unwrap();
    let (w, r) = (WorkflowId::new(), RunId::new());
    let submit = || db.submit_action(w, r, None, ActionId::new(), MockAction::default());
    let first = submit().unwrap();
    let second = submit().unwrap();
    let TaskState::Leased(l) = db.claim_task(WorkerId::new()).unwrap().unwrap().state else {
        panic!()
    };
    let attempt = db.start_action(first.task_id, l).unwrap();
    db.finish_action(
        first.task_id,
        l,
        attempt,
        ak_core::action::Outcome::Ambiguous,
    )
    .unwrap();
    assert!(submit().is_err());
    let last = db.execution_events(r).unwrap().pop().unwrap();
    drop(db);
    let now = last.timestamp_utc;
    let event = ExecutionEvent::new(
        EventId::new(),
        r,
        last.sequence + 1,
        now,
        Some(last.event_id),
        ExecutionPayload::TaskClaimed {
            task_id: second.task_id,
            lease: ak_core::execution::Lease {
                worker_id: WorkerId::new(),
                lease_token: ak_core::LeaseToken::new(),
                fencing_token: 1,
                expires_at: now + ak_core::execution::LEASE_DURATION,
            },
        },
    )
    .unwrap();
    {
        let db = redb::Database::open(&path).unwrap();
        let tx = db.begin_write().unwrap();
        tx.open_table(redb::TableDefinition::<u64, &str>::new("execution_events"))
            .unwrap()
            .insert(
                event.sequence,
                serde_json::to_string(&event).unwrap().as_str(),
            )
            .unwrap();
        tx.open_table(redb::TableDefinition::<&str, &str>::new("metadata"))
            .unwrap()
            .insert("execution_head", event.sequence.to_string().as_str())
            .unwrap();
        tx.commit().unwrap();
    }
    let db = RedbEventStore::open(&path).unwrap();
    let TaskState::Leased(lease) = db.task(second.task_id).unwrap().unwrap().state else {
        panic!()
    };
    assert!(db.start_action(second.task_id, lease).is_err());
}
