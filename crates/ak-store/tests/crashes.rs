//! Kill the real database owner while it holds the next write transaction.
//! Each preceding commit has returned. No execution sleeps or crash hooks in production.
#![forbid(unsafe_code)]

use ak_core::{
    ActionId, AttemptId, RunId, StoreError, TaskId, VersionedEvent, WorkerId, WorkflowId,
    action::{MockAction, Outcome, Resolution},
    execution::{ExecutionPayload, ExecutionState, RecordedRun},
    execution::{LEASE_DURATION, Lease, Task, TaskState},
    retry::{Decision, Failure, RetryConfig, StopReason},
};
use ak_store::RedbEventStore;
use std::{
    fs,
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tempfile::TempDir;
use time::OffsetDateTime;

const CHILD: &str = "AK_STORE_CRASH_CHILD";
const BOUNDARIES: [&str; 6] = [
    "submit",
    "claim",
    "checkpoint",
    "start",
    "finish",
    "settled",
];

fn input() -> MockAction {
    MockAction {
        non_idempotent: true,
        value: 7,
        ..Default::default()
    }
}

fn lease(task: Task) -> Lease {
    let TaskState::Leased(owner) = task.state else {
        panic!("expected active lease")
    };
    owner
}

fn wait_for_kill() -> ! {
    let stage = std::env::var("AK_STORE_BOUNDARY").unwrap();
    fs::File::create_new(format!("ready-{stage}")).unwrap();
    // The parent keeps the pipe open. EOF also prevents an orphan if it dies.
    let _ = std::io::stdin().read_exact(&mut [0]);
    panic!("parent disconnected before termination");
}

fn writer(token: &str) {
    let workflow: WorkflowId = token.parse().unwrap();
    assert_eq!(fs::read_to_string("fixture").unwrap(), token);
    let stop = std::env::var("AK_STORE_BOUNDARY").unwrap();
    if stop == "retry" {
        let db = RedbEventStore::open_with_clock("./db", || FIRST_RETRY).unwrap();
        assert_eq!(
            db.recover(|| panic!("must use the recorded due time"))
                .unwrap(),
            1
        );
        let task = db.claim_task(WorkerId::new()).unwrap().unwrap();
        let owner = lease(task);
        assert_eq!(owner.fencing_token, 2);
        db.start_action(task.task_id, owner).unwrap();
        wait_for_kill();
    }
    let pure = matches!(stop.as_str(), "pure" | "schedule" | "scheduled");
    assert!(BOUNDARIES.contains(&stop.as_str()) || pure);
    let armed = Arc::new(AtomicBool::new(false));
    let trigger = armed.clone();
    let db = RedbEventStore::open_with_clock("./db", move || {
        if trigger.load(Ordering::SeqCst) {
            wait_for_kill()
        }
        OffsetDateTime::UNIX_EPOCH
    })
    .unwrap();
    let arm = |name: &str| armed.store(stop == name, Ordering::SeqCst);
    let run = RunId::new();
    let action = ActionId::new();
    fs::write("ids", serde_json::to_vec(&(run, action)).unwrap()).unwrap();

    arm("submit");
    let id = if pure {
        db.submit_with_policy(
            workflow,
            run,
            action,
            MockAction::default(),
            RetryConfig {
                policy: Default::default(),
                max_total_retries: 1,
                deadline_utc: None,
            },
        )
    } else {
        db.submit_action(workflow, run, None, action, input())
    }
    .unwrap()
    .task_id;
    fs::write("task", id.to_string()).unwrap();
    arm("claim");
    let owner = lease(db.claim_task(WorkerId::new()).unwrap().unwrap());
    fs::write("owner", serde_json::to_vec(&owner).unwrap()).unwrap();
    arm("checkpoint");
    let checkpoint = db.save_worker_checkpoint(id, owner).unwrap();
    fs::write("checkpoint", checkpoint.to_string()).unwrap();
    arm("start");
    let attempt = db.start_action(id, owner).unwrap();
    fs::write("attempt", attempt.to_string()).unwrap();
    if stop == "pure" {
        wait_for_kill();
    }
    if pure {
        arm("schedule");
        db.fail_action(
            id,
            owner,
            attempt,
            Failure::Retryable {
                retry_after_ms: Some(50),
            },
            25,
        )
        .unwrap();
        assert_eq!(stop, "scheduled");
        wait_for_kill();
    }
    arm("finish");
    db.finish_action(id, owner, attempt, Outcome::Completed)
        .unwrap();
    assert_eq!(stop, "settled");
    wait_for_kill();
}

// Always reap the child on timeout and assertion failures, before deleting the fixture.
struct Writer(Child);
impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn crash(dir: &Path, workflow: WorkflowId, boundary: &str) {
    fs::write(dir.join("fixture"), workflow.to_string()).unwrap();
    let mut child = Writer(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "committed_prefix_survives_killed_writer"])
            .env(CHILD, workflow.to_string())
            .env("AK_STORE_BOUNDARY", boundary)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let start = Instant::now();
    while !dir.join(format!("ready-{boundary}")).try_exists().unwrap() {
        if let Some(status) = child.0.try_wait().unwrap() {
            panic!("writer exited before {boundary}: {status}");
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "timeout at {boundary}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    child.0.kill().unwrap();
    assert!(!child.0.wait().unwrap().success());
}

#[test]
fn committed_prefix_survives_killed_writer() {
    if let Ok(token) = std::env::var(CHILD) {
        return writer(&token);
    }
    for boundary in BOUNDARIES {
        eprintln!("killing database owner at {boundary}");
        let temp = TempDir::new().unwrap();
        let dir = temp.path();
        let workflow = WorkflowId::new();
        crash(dir, workflow, boundary);

        let (run, action): (RunId, ActionId) =
            serde_json::from_slice(&fs::read(dir.join("ids")).unwrap()).unwrap();
        let db = RedbEventStore::open_with_clock(dir.join("db"), || {
            OffsetDateTime::UNIX_EPOCH + LEASE_DURATION
        })
        .unwrap();
        let claim = || db.claim_task(WorkerId::new()).unwrap();
        if boundary == "submit" {
            assert!(matches!(db.checkpoints(run), Err(StoreError::RunNotFound(id)) if id == run));
            assert_eq!(claim(), None);
            continue;
        }
        let id: TaskId = fs::read_to_string(dir.join("task"))
            .unwrap()
            .parse()
            .unwrap();
        let task = db.task(id).unwrap().unwrap();
        assert_eq!(
            db.submit_action(workflow, run, None, action, input())
                .unwrap(),
            task
        );
        let record = db.action_record(id).unwrap();
        let checkpoints = db.checkpoints(run).unwrap();
        assert_eq!(record.input, input());
        assert_eq!(
            record.attempts,
            u32::from(matches!(boundary, "finish" | "settled"))
        );
        assert_eq!(record.completion.is_some(), boundary == "settled");
        if boundary == "claim" {
            assert_eq!(task.state, TaskState::Queued);
            assert!(checkpoints.is_empty());
            assert_eq!(lease(claim().unwrap()).fencing_token, 1);
            assert_eq!(claim(), None);
            continue;
        }

        let owner: Lease = serde_json::from_slice(&fs::read(dir.join("owner")).unwrap()).unwrap();
        if boundary == "checkpoint" {
            assert!(checkpoints.is_empty());
        } else {
            assert_eq!(checkpoints.len(), 1);
            let saved = checkpoints[0].1;
            assert_eq!(
                saved.to_string(),
                fs::read_to_string(dir.join("checkpoint")).unwrap()
            );
            assert_eq!(
                db.checkpoint(saved).unwrap().pending_actions[&action],
                (id, TaskState::Leased(owner))
            );
        }
        assert_eq!(claim(), None);
        if matches!(boundary, "checkpoint" | "start") {
            assert_eq!(task.state, TaskState::Leased(owner));
            assert_eq!(db.recover(|| panic!("no attempt to retry")).unwrap(), 1);
            let next = claim().unwrap();
            assert_eq!(next.task_id, id);
            assert_eq!(lease(next).fencing_token, owner.fencing_token + 1);
            assert!(matches!(
                db.start_action(id, owner),
                Err(StoreError::StaleFencingToken)
            ));
        } else {
            let attempt: AttemptId = fs::read_to_string(dir.join("attempt"))
                .unwrap()
                .parse()
                .unwrap();
            assert_eq!(record.latest, Some(attempt));
            assert_eq!(
                task.state,
                if boundary == "finish" {
                    TaskState::InFlight(owner)
                } else {
                    TaskState::Completed
                }
            );
            assert_eq!(db.requeue_expired().unwrap(), 0);
            assert!(
                db.finish_action(id, owner, attempt, Outcome::Failed)
                    .is_err()
            );
            assert_eq!(db.action_record(id).unwrap(), record);
            let changed = db
                .recover(|| panic!("cannot repeat a non-idempotent action"))
                .unwrap();
            assert_eq!(changed, usize::from(boundary == "finish"));
            assert_eq!(claim(), None);
            if boundary == "finish" {
                assert_eq!(db.task(id).unwrap().unwrap().state, TaskState::Ambiguous);
                drop(db);
                reconcile_after_restart(dir, run, id, attempt);
                continue;
            }
            assert_eq!(
                db.execution(run).unwrap().state(),
                ExecutionState::Completed
            );
        }
        assert_eq!(claim(), None);
    }
}

fn reconcile_after_restart(dir: &Path, run: RunId, id: TaskId, attempt: AttemptId) {
    let path = dir.join("db");
    let db = RedbEventStore::open(&path).unwrap();
    assert!(db.execution(run).unwrap().awaiting_reconciliation());
    assert_eq!(db.recover(|| panic!("already ambiguous")).unwrap(), 0);
    assert!(db.claim_task(WorkerId::new()).unwrap().is_none());
    assert!(
        db.reconcile(id, AttemptId::new(), Resolution::Completed)
            .is_err()
    );
    db.reconcile(id, attempt, Resolution::Completed).unwrap();
    assert!(db.reconcile(id, attempt, Resolution::Failed).is_err());
    drop(db);
    let db = RedbEventStore::open_read_only(path).unwrap();
    assert_eq!(
        db.execution(run).unwrap().state(),
        ExecutionState::Completed
    );
    assert_eq!(db.action_record(id).unwrap().attempts, 1);
    let events = db.execution_events(run).unwrap();
    assert!(events.iter().any(|e| matches!(e.payload,
        ExecutionPayload::Reconciled{task_id, attempt: resolved, resolution: Resolution::Completed}
            if task_id == id && resolved == attempt)));
    RecordedRun::replay(events.into_iter().map(VersionedEvent::V2), 100).unwrap();
}

const FIRST_RETRY: OffsetDateTime = time::macros::datetime!(1970-01-01 00:00:30.025 UTC);

#[test]
fn two_killed_pure_attempts_spend_only_one_workflow_retry() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    let workflow = WorkflowId::new();
    crash(dir, workflow, "pure");
    let path = dir.join("db");
    let id: TaskId = fs::read_to_string(dir.join("task"))
        .unwrap()
        .parse()
        .unwrap();
    let db = RedbEventStore::open_with_clock(&path, || OffsetDateTime::UNIX_EPOCH + LEASE_DURATION)
        .unwrap();
    let task = db.task(id).unwrap().unwrap();
    let first = db.action_record(id).unwrap().latest.unwrap();
    assert_eq!(db.recover(|| 25).unwrap(), 1);
    assert_eq!(
        db.task(id).unwrap().unwrap().state,
        TaskState::WaitingRetry(FIRST_RETRY)
    );
    assert_eq!(db.execution(task.run_id).unwrap().remaining_retries(), 0);
    assert_eq!(db.claim_task(WorkerId::new()).unwrap(), None);
    drop(db);

    // The second process promotes the committed schedule and dies after starting it.
    crash(dir, workflow, "retry");
    let db = RedbEventStore::open_with_clock(&path, || FIRST_RETRY + LEASE_DURATION).unwrap();
    let second = db.action_record(id).unwrap();
    assert_eq!(second.attempts, 2);
    assert_ne!(first, second.latest.unwrap());
    assert_eq!(db.recover(|| 0).unwrap(), 1);
    drop(db);
    let db = RedbEventStore::open(path).unwrap();
    assert_eq!(db.recover(|| 0).unwrap(), 0);
    assert_eq!(
        db.execution(task.run_id).unwrap().state(),
        ExecutionState::Failed
    );
    assert_eq!(db.task(id).unwrap().unwrap().state, TaskState::Failed);
    assert_eq!(db.claim_task(WorkerId::new()).unwrap(), None);
    let events = db.execution_events(task.run_id).unwrap();
    assert!(events.iter().any(|e| matches!(
        e.payload,
        ExecutionPayload::RetryDecided {
            decision: Decision::Stop(StopReason::BudgetExhausted),
            ..
        }
    )));
    RecordedRun::replay(events.into_iter().map(VersionedEvent::V2), 100).unwrap();
}

#[test]
fn killed_retry_transaction_preserves_either_intent_or_exact_due_time() {
    for boundary in ["schedule", "scheduled"] {
        let temp = TempDir::new().unwrap();
        let dir = temp.path();
        crash(dir, WorkflowId::new(), boundary);
        let id: TaskId = fs::read_to_string(dir.join("task"))
            .unwrap()
            .parse()
            .unwrap();
        let path = dir.join("db");
        let db = RedbEventStore::open_with_clock(&path, || OffsetDateTime::UNIX_EPOCH).unwrap();
        let task = db.task(id).unwrap().unwrap();
        let run = task.run_id;
        let first = db.action_record(id).unwrap();
        assert_eq!(first.attempts, 1);
        assert_eq!(db.recover(|| panic!("must wait")).unwrap(), 0);
        let due = if boundary == "schedule" {
            assert!(matches!(task.state, TaskState::InFlight(_)));
            assert_eq!(db.execution(run).unwrap().remaining_retries(), 1);
            drop(db);
            let db = RedbEventStore::open_with_clock(&path, || {
                OffsetDateTime::UNIX_EPOCH + LEASE_DURATION
            })
            .unwrap();
            assert_eq!(db.recover(|| 25).unwrap(), 1);
            assert_eq!(
                db.task(id).unwrap().unwrap().state,
                TaskState::WaitingRetry(FIRST_RETRY)
            );
            FIRST_RETRY
        } else {
            let due = OffsetDateTime::UNIX_EPOCH + time::Duration::milliseconds(50);
            assert_eq!(task.state, TaskState::WaitingRetry(due));
            assert_eq!(db.execution(run).unwrap().remaining_retries(), 0);
            drop(db);
            due
        };
        let db = RedbEventStore::open_with_clock(&path, move || due).unwrap();
        assert_eq!(db.recover(|| panic!("must reuse schedule")).unwrap(), 1);
        let next = db.claim_task(WorkerId::new()).unwrap().unwrap();
        assert_eq!(next.task_id, id);
        assert_eq!(next.action_id, task.action_id);
        let owner = lease(next);
        let attempt = db.start_action(id, owner).unwrap();
        assert_ne!(Some(attempt), first.latest);
        db.finish_action(id, owner, attempt, Outcome::Completed)
            .unwrap();
        drop(db);
        let db = RedbEventStore::open_read_only(path).unwrap();
        let projection = db.execution(run).unwrap();
        assert_eq!(projection.remaining_retries(), 0);
        assert_eq!(projection.state(), ExecutionState::Completed);
        let events = db.execution_events(run).unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e.payload, ExecutionPayload::RetryDecided { .. }))
                .count(),
            1
        );
        RecordedRun::replay(events.into_iter().map(VersionedEvent::V2), 100).unwrap();
    }
}
