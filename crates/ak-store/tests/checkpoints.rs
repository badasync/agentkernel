use ak_core::{ActionId, RunId, TaskId, WorkerId, WorkflowId, execution::TaskState};
use ak_store::RedbEventStore;
use redb::{Database, TableDefinition};
use tempfile::TempDir;

const TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("execution_checkpoints");

#[test]
fn historical_snapshot_cannot_roll_back_a_later_claim() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("db");
    let db = RedbEventStore::open(&path).unwrap();
    let run = RunId::new();
    assert!(db.save_checkpoint(run).is_err());
    let task = db
        .submit_task(WorkflowId::new(), run, TaskId::new(), ActionId::new())
        .unwrap();
    let first = db.save_checkpoint(run).unwrap();
    let claimed = db.claim_task(WorkerId::new()).unwrap().unwrap();
    let second = db.save_checkpoint(run).unwrap();
    drop(db);
    let db = RedbEventStore::open_read_only(&path).unwrap();
    let list = db.checkpoints(run).unwrap();
    assert_eq!(list, vec![(3, first), (5, second)]);
    let snapshot = db.checkpoint(first).unwrap();
    assert_eq!(snapshot.workflow_id, task.workflow_id);
    assert_eq!(
        snapshot.pending_actions[&task.action_id],
        (task.task_id, TaskState::Queued)
    );
    assert_eq!(
        db.checkpoint(second).unwrap().pending_actions[&task.action_id].1,
        claimed.state
    );
    assert_eq!(db.task(task.task_id).unwrap(), Some(claimed));
    assert!(db.save_checkpoint(run).is_err());
}

#[test]
fn reject_missing_swapped_or_orphaned_snapshot_rows() {
    for mode in 0..3 {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("db");
        let db = RedbEventStore::open(&path).unwrap();
        let run = RunId::new();
        db.submit_task(WorkflowId::new(), run, TaskId::new(), ActionId::new())
            .unwrap();
        let a = db.save_checkpoint(run).unwrap().to_string();
        let b = db.save_checkpoint(run).unwrap().to_string();
        drop(db);
        {
            let db = Database::create(&path).unwrap();
            let tx = db.begin_write().unwrap();
            {
                let mut table = tx.open_table(TABLE).unwrap();
                let bytes = table
                    .remove(a.as_str())
                    .unwrap()
                    .unwrap()
                    .value()
                    .to_owned();
                if mode == 1 {
                    let other = table
                        .insert(b.as_str(), bytes.as_slice())
                        .unwrap()
                        .unwrap()
                        .value()
                        .to_owned();
                    table.insert(a.as_str(), other.as_slice()).unwrap();
                }
                if mode == 2 {
                    table.insert(a.as_str(), bytes.as_slice()).unwrap();
                    table.insert("orphan", bytes.as_slice()).unwrap();
                }
            }
            tx.commit().unwrap();
        }
        assert!(RedbEventStore::open_read_only(&path).is_err());
        assert!(RedbEventStore::open(&path).is_err());
    }
}

#[test]
fn snapshot_limit_rolls_back_the_body_and_marker_together() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("db");
    let db = RedbEventStore::open(&path).unwrap();
    let run = RunId::new();
    db.submit_task(WorkflowId::new(), run, TaskId::new(), ActionId::new())
        .unwrap();
    for _ in 0..256 {
        db.save_checkpoint(run).unwrap();
    }
    assert!(db.save_checkpoint(run).is_err());
    drop(db);
    let db = RedbEventStore::open(&path).unwrap();
    assert_eq!(db.checkpoints(run).unwrap().len(), 256);
    let task = db.claim_task(WorkerId::new()).unwrap().unwrap();
    let TaskState::Leased(lease) = task.state else {
        panic!()
    };
    let attempt = db.start_action(task.task_id, lease).unwrap();
    assert_eq!(db.try_save_checkpoint(run).unwrap(), None);
    db.finish_with_checkpoint(
        task.task_id,
        lease,
        attempt,
        ak_core::action::Outcome::Completed,
    )
    .unwrap();
    drop(db);
    let db = RedbEventStore::open(&path).unwrap();
    assert_eq!(db.checkpoints(run).unwrap().len(), 256);
    assert_eq!(
        db.execution(run).unwrap().state(),
        ak_core::execution::ExecutionState::Completed
    );
}
