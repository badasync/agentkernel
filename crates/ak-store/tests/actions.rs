use ak_core::{
    ActionId, AttemptId, RunId, WorkerId, WorkflowId,
    action::{MockAction, Outcome},
    execution::TaskState,
};
use ak_store::RedbEventStore;
use tempfile::TempDir;

#[test]
fn concurrent_duplicates_converge_and_conflicting_inputs_fail_across_continuations() {
    let d = TempDir::new().unwrap();
    let path = d.path().join("db");
    let db = RedbEventStore::open(&path).unwrap();
    let w = WorkflowId::new();
    let r = RunId::new();
    let a = ActionId::new();
    let input = MockAction {
        value: 7,
        ..Default::default()
    };
    let submit = || db.submit_action(w, r, None, a, input).unwrap();
    let task = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..8).map(|_| s.spawn(submit)).collect();
        let first = submit();
        for j in jobs {
            assert_eq!(j.join().unwrap(), first);
        }
        first
    });
    assert!(db.submit_task(w, r, task.task_id, a).is_err());
    assert!(
        db.submit_action(w, RunId::new(), Some(r), a, input)
            .is_err()
    );
    assert!(
        db.submit_action(w, RunId::new(), Some(RunId::new()), a, input)
            .is_err()
    );
    let next = RunId::new();
    let b = ActionId::new();
    assert!(db.submit_action(w, next, Some(r), b, input).is_err());
    let TaskState::Leased(l) = db.claim_task(WorkerId::new()).unwrap().unwrap().state else {
        panic!()
    };
    let id = task.task_id;
    let attempt = db.start_action(id, l).unwrap();
    assert!(db.start_action(id, l).is_err());
    assert!(
        db.finish_action(id, l, AttemptId::new(), Outcome::Completed)
            .is_err()
    );
    db.finish_action(id, l, attempt, Outcome::Completed)
        .unwrap();
    assert!(db.finish_action(id, l, attempt, Outcome::Failed).is_err());
    drop(db);
    let db = RedbEventStore::open(&path).unwrap();
    let child = db.submit_action(w, next, Some(r), b, input).unwrap();
    assert!(
        db.submit_action(w, RunId::new(), Some(r), ActionId::new(), input)
            .is_err()
    );
    assert!(
        db.submit_action(w, next, Some(r), a, MockAction::default())
            .is_err()
    );
    let old = db.submit_action(w, next, Some(r), a, input).unwrap();
    assert_eq!(old.task_id, id);
    assert_eq!(old.state, TaskState::Completed);
    assert_eq!(db.action_record(id).unwrap().latest, Some(attempt));
    drop(db);
    let db = RedbEventStore::open(&path).unwrap();
    assert_eq!(
        db.claim_task(WorkerId::new()).unwrap().unwrap().task_id,
        child.task_id
    );
    assert!(db.claim_task(WorkerId::new()).unwrap().is_none());
}

#[test]
fn unknown_outcomes_and_incomplete_attempts_never_dispatch_twice() {
    let d = TempDir::new().unwrap();
    for unknown in [true, false] {
        let path = d.path().join(unknown.to_string());
        let db = RedbEventStore::open(&path).unwrap();
        let w = WorkflowId::new();
        let r = RunId::new();
        let a = ActionId::new();
        let input = MockAction {
            non_idempotent: true,
            ..Default::default()
        };
        let id = db.submit_action(w, r, None, a, input).unwrap().task_id;
        let TaskState::Leased(l) = db.claim_task(WorkerId::new()).unwrap().unwrap().state else {
            panic!()
        };
        let attempt = db.start_action(id, l).unwrap();
        if unknown {
            db.finish_action(id, l, attempt, Outcome::Ambiguous)
                .unwrap();
        }
        drop(db);
        let db = RedbEventStore::open_with_clock(&path, move || l.expires_at).unwrap();
        let found = db.submit_action(w, r, None, a, input).unwrap();
        assert_eq!(
            found.state,
            if unknown {
                TaskState::Ambiguous
            } else {
                TaskState::InFlight(l)
            }
        );
        assert_eq!(db.requeue_expired().unwrap(), 0);
        assert!(db.claim_task(WorkerId::new()).unwrap().is_none());
        assert!(
            db.submit_action(w, RunId::new(), Some(r), ActionId::new(), input)
                .is_err()
        );
    }
}

#[test]
fn legacy_tasks_have_default_input_and_settlement_releases_capacity() {
    let d = TempDir::new().unwrap();
    let db = RedbEventStore::open(d.path().join("db")).unwrap();
    let w = WorkflowId::new();
    let r = RunId::new();
    let a = ActionId::new();
    let id = ak_core::TaskId::new();
    db.submit_task(w, r, id, a).unwrap();
    assert!(
        db.submit_action(
            w,
            r,
            None,
            a,
            MockAction {
                value: 9,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert_eq!(
        db.submit_action(w, r, None, a, MockAction::default())
            .unwrap()
            .task_id,
        id
    );
    for _ in 1..ak_store::TASK_CAPACITY {
        db.submit_task(w, r, ak_core::TaskId::new(), ActionId::new())
            .unwrap();
    }
    let TaskState::Leased(l) = db.claim_task(WorkerId::new()).unwrap().unwrap().state else {
        panic!()
    };
    let attempt = db.start_action(id, l).unwrap();
    db.finish_action(id, l, attempt, Outcome::Completed)
        .unwrap();
    let c = db.save_checkpoint(r).unwrap();
    let snapshot = db.checkpoint(c).unwrap();
    assert!(snapshot.completed_actions.contains_key(&a));
    assert!(!snapshot.pending_actions.contains_key(&a));
    db.submit_task(
        WorkflowId::new(),
        RunId::new(),
        ak_core::TaskId::new(),
        ActionId::new(),
    )
    .unwrap();
}
