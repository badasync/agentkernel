use ak_core::{
    ActionId, RunId, WorkerId, WorkflowId,
    action::MockAction,
    execution::TaskState,
    retry::{Decision, Failure, RetryConfig, StopReason},
};
use ak_store::RedbEventStore;
use std::{sync::Barrier, thread};
use tempfile::TempDir;
use time::{Duration, OffsetDateTime};

#[test]
fn separate_attempts_compete_for_one_workflow_credit() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("db");
    let now = OffsetDateTime::UNIX_EPOCH;
    let db = RedbEventStore::open_with_clock(&path, move || now).unwrap();
    let workflow = WorkflowId::new();
    let run = RunId::new();
    let config = RetryConfig {
        policy: Default::default(),
        max_total_retries: 1,
        deadline_utc: None,
    };
    let actions = [ActionId::new(), ActionId::new()];
    let tasks = actions.map(|id| {
        db.submit_with_policy(workflow, run, id, MockAction::default(), config)
            .unwrap()
            .task_id
    });
    let attempts = tasks.map(|id| {
        let claimed = db.claim_task(WorkerId::new()).unwrap().unwrap();
        assert_eq!(claimed.task_id, id);
        let TaskState::Leased(lease) = claimed.state else {
            panic!()
        };
        (id, lease, db.start_action(id, lease).unwrap())
    });
    let gate = Barrier::new(2);
    let decisions = thread::scope(|scope| {
        let gate = &gate;
        let db = &db;
        let writers = attempts.map(|(id, lease, attempt)| {
            scope.spawn(move || {
                gate.wait();
                db.fail_action(
                    id,
                    lease,
                    attempt,
                    Failure::Retryable {
                        retry_after_ms: None,
                    },
                    25,
                )
                .unwrap()
            })
        });
        writers.map(|writer| writer.join().unwrap())
    });
    drop(db);
    let due = now + Duration::milliseconds(25);
    let winner = decisions
        .iter()
        .position(|d| *d == Decision::RetryAt(due))
        .unwrap();
    let loser = 1 - winner;
    assert_eq!(
        decisions[loser],
        Decision::Stop(StopReason::BudgetExhausted)
    );

    let db = RedbEventStore::open_with_clock(path, move || due).unwrap();
    assert_eq!(db.execution(run).unwrap().remaining_retries(), 0);
    // Lost responses may cause duplicate submissions even after budget depletion.
    let repeat = || {
        db.submit_with_policy(
            workflow,
            run,
            actions[winner],
            MockAction::default(),
            config,
        )
        .unwrap()
    };
    thread::scope(|scope| {
        let other = scope.spawn(repeat);
        let task = repeat();
        assert_eq!(other.join().unwrap(), task);
        assert_eq!(task.task_id, tasks[winner]);
        assert_eq!(task.state, TaskState::WaitingRetry(due));
    });
    assert_eq!(db.execution(run).unwrap().remaining_retries(), 0);
    assert_eq!(
        db.task(tasks[loser]).unwrap().unwrap().state,
        TaskState::Failed
    );
    assert_eq!(db.promote_due().unwrap(), 1);
    let next = db.claim_task(WorkerId::new()).unwrap().unwrap();
    assert_eq!(next.task_id, tasks[winner]);
    assert_eq!(next.action_id, actions[winner]);
    assert!(db.claim_task(WorkerId::new()).unwrap().is_none());
}
