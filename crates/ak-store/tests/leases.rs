use ak_core::{
    ActionId, LeaseToken, RunId, StoreError, TaskId, WorkerId, WorkflowId,
    execution::{Lease, Task, TaskState},
};
use ak_store::{MAX_ACTIVE_LEASES, RedbEventStore};
use std::sync::{
    Arc, Barrier,
    atomic::{AtomicI64, Ordering},
};
use tempfile::TempDir;
use time::OffsetDateTime;

fn open(dir: &TempDir, clock: &Arc<AtomicI64>) -> RedbEventStore {
    let clock = Arc::clone(clock);
    RedbEventStore::open_with_clock(dir.path().join("db"), move || {
        OffsetDateTime::from_unix_timestamp(clock.load(Ordering::SeqCst)).unwrap()
    })
    .unwrap()
}

fn lease(task: Task) -> Lease {
    let TaskState::Leased(lease) = task.state else {
        panic!("missing lease")
    };
    lease
}

fn submit(db: &RedbEventStore) -> Task {
    db.submit_task(
        WorkflowId::new(),
        RunId::new(),
        TaskId::new(),
        ActionId::new(),
    )
    .unwrap()
}

#[test]
fn only_current_lease_can_renew_and_checkpoint_across_restart() {
    let dir = TempDir::new().unwrap();
    let now = Arc::new(AtomicI64::new(0));
    let db = open(&dir, &now);
    let task = submit(&db);
    let id = task.task_id;
    let worker = WorkerId::new();
    let first = lease(db.claim_task(worker).unwrap().unwrap());
    for wrong in [
        Lease {
            worker_id: WorkerId::new(),
            ..first
        },
        Lease {
            lease_token: LeaseToken::new(),
            ..first
        },
        Lease {
            fencing_token: 2,
            ..first
        },
        Lease {
            expires_at: first.expires_at + time::Duration::SECOND,
            ..first
        },
    ] {
        assert!(matches!(
            db.save_worker_checkpoint(id, wrong),
            Err(StoreError::StaleFencingToken)
        ));
        assert!(matches!(
            db.renew_lease(id, wrong),
            Err(StoreError::StaleFencingToken)
        ));
    }
    now.store(29, Ordering::SeqCst);
    let renewed = db.renew_lease(id, first).unwrap();
    assert_eq!(renewed.expires_at.unix_timestamp(), 59);
    assert!(matches!(
        db.save_worker_checkpoint(id, first),
        Err(StoreError::StaleFencingToken)
    ));
    let saved = db.save_worker_checkpoint(id, renewed).unwrap();
    drop(db);
    let db = open(&dir, &now);
    assert_eq!(lease(db.task(id).unwrap().unwrap()), renewed);
    assert_eq!(
        db.checkpoint(saved).unwrap().pending_actions[&task.action_id],
        (id, TaskState::Leased(renewed))
    );
    now.store(58, Ordering::SeqCst);
    assert_eq!(db.requeue_expired().unwrap(), 0);
    now.store(59, Ordering::SeqCst);
    assert!(matches!(
        db.renew_lease(id, renewed),
        Err(StoreError::StaleFencingToken)
    ));
    assert!(matches!(
        db.save_worker_checkpoint(id, renewed),
        Err(StoreError::StaleFencingToken)
    ));
    assert_eq!(db.requeue_expired().unwrap(), 1);
    drop(db);
    let db = open(&dir, &now);
    assert_eq!(db.requeue_expired().unwrap(), 0);
    let second = lease(db.claim_task(worker).unwrap().unwrap());
    assert_ne!(second.lease_token, renewed.lease_token);
    assert_eq!(second.fencing_token, 2);
    // Even if UTC goes backwards, displacement invalidated the previous owner.
    now.store(58, Ordering::SeqCst);
    db.save_worker_checkpoint(id, second).unwrap();
    assert!(matches!(
        db.save_worker_checkpoint(id, renewed),
        Err(StoreError::StaleFencingToken)
    ));
    assert!(matches!(
        db.renew_lease(id, renewed),
        Err(StoreError::StaleFencingToken)
    ));
    drop(db);
    let db = open(&dir, &now);
    assert_eq!(db.checkpoints(task.run_id).unwrap().len(), 2);
    assert_eq!(lease(db.task(id).unwrap().unwrap()), second);
}

#[test]
fn competing_reclaims_fence_the_old_worker() {
    let dir = TempDir::new().unwrap();
    let now = Arc::new(AtomicI64::new(0));
    let db = open(&dir, &now);
    let task = submit(&db);
    let old = lease(db.claim_task(WorkerId::new()).unwrap().unwrap());
    now.store(30, Ordering::SeqCst);
    let start = Barrier::new(3);
    let compete = || {
        start.wait();
        let count = db.requeue_expired().unwrap();
        (count, db.claim_task(WorkerId::new()).unwrap())
    };
    std::thread::scope(|scope| {
        let a = scope.spawn(compete);
        let b = scope.spawn(compete);
        start.wait();
        assert!(matches!(
            db.renew_lease(task.task_id, old),
            Err(StoreError::StaleFencingToken)
        ));
        let (x, first) = a.join().unwrap();
        let (y, second) = b.join().unwrap();
        assert_eq!(x + y, 1);
        assert_eq!(lease(first.xor(second).unwrap()).fencing_token, 2);
    });
}

#[test]
fn lease_capacity_and_fifo_survive_restart() {
    let dir = TempDir::new().unwrap();
    let now = Arc::new(AtomicI64::new(0));
    let db = open(&dir, &now);
    for _ in 0..MAX_ACTIVE_LEASES {
        submit(&db);
        db.claim_task(WorkerId::new()).unwrap().unwrap();
    }
    let waiting = submit(&db);
    drop(db);
    let db = open(&dir, &now);
    assert!(db.claim_task(WorkerId::new()).unwrap().is_none());
    now.store(30, Ordering::SeqCst);
    assert_eq!(db.requeue_expired().unwrap(), MAX_ACTIVE_LEASES);
    assert_eq!(
        db.claim_task(WorkerId::new()).unwrap().unwrap().task_id,
        waiting.task_id
    );
}
