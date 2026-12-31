use ak_core::{ActionId, RunId, StoreError, TaskId, WorkerId, WorkflowId, execution::TaskState};
use ak_store::{RedbEventStore, StorageWorker, TASK_CAPACITY};
use redb::{Database, ReadableTable, TableDefinition};
use tempfile::TempDir;

const JOURNAL: TableDefinition<u64, &str> = TableDefinition::new("execution_events");

#[test]
fn rejected_first_submission_does_not_migrate_or_reserve_a_run() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("db");
    let db = RedbEventStore::open(&path).unwrap();
    let run = RunId::new();
    let id = TaskId::new();
    let invalid = ActionId::from_uuid(uuid::Uuid::nil());
    assert!(db.submit_task(WorkflowId::new(), run, id, invalid).is_err());
    assert_eq!(db.task(id).unwrap(), None);
    drop(db);
    let db = RedbEventStore::open(&path).unwrap();
    let workflow = WorkflowId::new();
    let action = ActionId::new();
    let task = db.submit_task(workflow, run, id, action).unwrap();
    assert_eq!(db.submit_task(workflow, run, id, action).unwrap(), task);
    assert!(db.submit_task(workflow, run, id, ActionId::new()).is_err());
    assert!(
        db.submit_task(workflow, run, TaskId::new(), action)
            .is_err()
    );
    assert!(
        db.submit_task(workflow, RunId::new(), TaskId::new(), ActionId::new())
            .is_err()
    );
    assert!(
        db.submit_task(WorkflowId::new(), run, TaskId::new(), ActionId::new())
            .is_err()
    );
    assert_eq!(db.task(id).unwrap(), Some(task));
}

#[test]
fn concurrent_claim_has_one_winner_and_survives_reopen() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("db");
    let db = RedbEventStore::open(&path).unwrap();
    let task = db
        .submit_task(
            WorkflowId::new(),
            RunId::new(),
            TaskId::new(),
            ActionId::new(),
        )
        .unwrap();
    let winners = std::thread::scope(|scope| {
        let start = std::sync::Arc::new(std::sync::Barrier::new(4));
        let jobs: Vec<_> = (0..4)
            .map(|_| {
                let start = start.clone();
                let db = &db;
                scope.spawn(move || {
                    let worker = WorkerId::new();
                    start.wait();
                    db.claim_task(worker).unwrap().map(|t| (worker, t))
                })
            })
            .collect();
        jobs.into_iter()
            .filter_map(|job| job.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(winners.len(), 1);
    let (worker, claimed) = winners[0];
    assert_eq!(claimed.task_id, task.task_id);
    let TaskState::Leased(lease) = claimed.state else {
        panic!("missing lease")
    };
    assert_eq!(lease.worker_id, worker);
    assert_eq!(lease.fencing_token, 1);
    drop(db);
    let db = RedbEventStore::open(&path).unwrap();
    assert_eq!(db.claim_task(WorkerId::new()).unwrap(), None);
    assert_eq!(
        db.submit_task(task.workflow_id, task.run_id, task.task_id, task.action_id)
            .unwrap(),
        claimed
    );
}

#[tokio::test]
async fn worker_restores_fifo_across_runs() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("db");
    let worker = StorageWorker::open(path.clone(), 1).await.unwrap();
    let ids = [TaskId::new(), TaskId::new()];
    for id in ids {
        worker
            .submit_task(WorkflowId::new(), RunId::new(), id, ActionId::new())
            .await
            .unwrap();
    }
    worker.shutdown().await.unwrap();
    let worker = StorageWorker::open(path, 1).await.unwrap();
    for id in ids {
        assert_eq!(
            worker.task(id).await.unwrap().unwrap().state,
            TaskState::Queued
        );
        assert_eq!(
            worker
                .claim_task(WorkerId::new())
                .await
                .unwrap()
                .unwrap()
                .task_id,
            id
        );
    }
    worker.shutdown().await.unwrap();
}

#[test]
fn capacity_includes_leased_tasks_after_restart() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("db");
    let db = RedbEventStore::open(&path).unwrap();
    let workflow = WorkflowId::new();
    let run = RunId::new();
    for _ in 0..TASK_CAPACITY {
        db.submit_task(workflow, run, TaskId::new(), ActionId::new())
            .unwrap();
    }
    db.claim_task(WorkerId::new()).unwrap().unwrap();
    drop(db);
    let db = RedbEventStore::open(&path).unwrap();
    let rejected = TaskId::new();
    assert!(matches!(
        db.submit_task(workflow, run, rejected, ActionId::new()),
        Err(StoreError::QueueFull)
    ));
    assert_eq!(db.task(rejected).unwrap(), None);
}

#[test]
fn corrupt_payload_and_missing_tail_fail_on_both_open_modes() {
    for truncate in [false, true] {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("db");
        let db = RedbEventStore::open(&path).unwrap();
        let task = db
            .submit_task(
                WorkflowId::new(),
                RunId::new(),
                TaskId::new(),
                ActionId::new(),
            )
            .unwrap();
        db.claim_task(WorkerId::new()).unwrap().unwrap();
        drop(db);
        {
            let db = Database::create(&path).unwrap();
            let tx = db.begin_write().unwrap();
            {
                let mut journal = tx.open_table(JOURNAL).unwrap();
                if truncate {
                    journal.remove(4).unwrap();
                } else {
                    let forged = journal
                        .get(3)
                        .unwrap()
                        .unwrap()
                        .value()
                        .replace(&task.action_id.to_string(), &ActionId::new().to_string());
                    journal.insert(3, forged.as_str()).unwrap();
                }
            }
            tx.commit().unwrap();
        }
        assert!(RedbEventStore::open_read_only(&path).is_err());
        assert!(RedbEventStore::open(&path).is_err());
    }
}

#[test]
fn committed_claim_survives_process_exit_without_destructors() {
    const TOKEN: &str = "AK_QUEUE_CRASH_TOKEN";
    if let Ok(token) = std::env::var(TOKEN)
        && uuid::Uuid::parse_str(&token).is_ok()
        && std::fs::read_to_string(".ak-claim-test").as_deref().ok() == Some(token.as_str())
    {
        let db = RedbEventStore::open("./db").unwrap();
        db.claim_task(WorkerId::new()).unwrap().unwrap();
        std::process::exit(23);
    }
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("db");
    let db = RedbEventStore::open(&path).unwrap();
    let task = db
        .submit_task(
            WorkflowId::new(),
            RunId::new(),
            TaskId::new(),
            ActionId::new(),
        )
        .unwrap();
    drop(db);
    let token = uuid::Uuid::new_v4().to_string();
    std::fs::write(dir.path().join(".ak-claim-test"), &token).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "committed_claim_survives_process_exit_without_destructors",
        ])
        .current_dir(dir.path())
        .env(TOKEN, token)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(23));
    let db = RedbEventStore::open(&path).unwrap();
    assert!(matches!(
        db.task(task.task_id).unwrap().unwrap().state,
        TaskState::Leased(_)
    ));
    assert_eq!(db.claim_task(WorkerId::new()).unwrap(), None);
}
