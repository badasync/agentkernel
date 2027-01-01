use std::{path::PathBuf, thread};

use ak_core::{
    ActionId, AttemptId, EventEnvelope, RunId, StoreError, TaskId, WorkerId, WorkflowId,
    action::MockAction,
    execution::{Lease, Task},
    retry::{Decision, Failure, RetryConfig},
};
use tokio::sync::{mpsc, oneshot};

use super::{RedbEventStore, limits::Batch};

type Command = Box<dyn FnOnce(&RedbEventStore) + Send>;

/// One dedicated thread owns the store. Submission never waits for queue space.
/// Once accepted, a command runs even if the caller drops the response future.
pub struct StorageWorker {
    commands: mpsc::Sender<Command>,
    stopped: oneshot::Receiver<()>,
}

fn stopped() -> StoreError {
    StoreError::Backend("storage worker stopped".into())
}

impl StorageWorker {
    /// Open and verify the database on the worker. Up to 16 commands may wait.
    pub async fn open(path: PathBuf, capacity: usize) -> Result<Self, StoreError> {
        if !(1..=16).contains(&capacity) {
            return Err(super::limit("worker capacity must be 1..=16"));
        }
        let (commands, mut queue) = mpsc::channel::<Command>(capacity);
        let (ready, start) = oneshot::channel();
        let (done, stopped_rx) = oneshot::channel();
        thread::Builder::new()
            .name("ak-store".into())
            .spawn(move || {
                match RedbEventStore::open(path) {
                    Ok(db) => {
                        let _ = ready.send(Ok(()));
                        while let Some(command) = queue.blocking_recv() {
                            command(&db);
                        }
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                    }
                }
                let _ = done.send(());
            })?;
        start.await.map_err(|_| stopped())??;
        Ok(Self {
            commands,
            stopped: stopped_rx,
        })
    }

    async fn submit<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&RedbEventStore) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        let (send, recv) = oneshot::channel();
        self.commands
            .try_send(Box::new(move |store| {
                let _ = send.send(operation(store));
            }))
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => super::limit("worker queue full"),
                mpsc::error::TrySendError::Closed(_) => stopped(),
            })?;
        recv.await.map_err(|_| stopped())?
    }

    /// Encode before queueing to bound retained bytes per command.
    pub async fn append(&self, expected: u64, events: &[EventEnvelope]) -> Result<(), StoreError> {
        let batch = Batch::encode(events)?;
        self.submit(move |db| db.commit_batch(expected, batch))
            .await
    }

    pub async fn runs_page(
        &self,
        after: Option<RunId>,
        count: usize,
    ) -> Result<Vec<(RunId, u64)>, StoreError> {
        self.submit(move |db| db.runs_page(after, count)).await
    }

    pub async fn events_page(
        &self,
        id: RunId,
        after: u64,
        count: usize,
    ) -> Result<Vec<EventEnvelope>, StoreError> {
        self.submit(move |db| db.events_page(id, after, count))
            .await
    }

    pub async fn submit_task(
        &self,
        workflow_id: WorkflowId,
        run_id: RunId,
        task_id: TaskId,
        action_id: ActionId,
    ) -> Result<Task, StoreError> {
        self.submit(move |db| db.submit_task(workflow_id, run_id, task_id, action_id))
            .await
    }

    pub async fn submit_with_policy(
        &self,
        workflow: WorkflowId,
        run: RunId,
        action: ActionId,
        input: MockAction,
        config: RetryConfig,
    ) -> Result<Task, StoreError> {
        self.submit(move |db| db.submit_with_policy(workflow, run, action, input, config))
            .await
    }

    pub async fn fail_action(
        &self,
        task_id: TaskId,
        lease: Lease,
        attempt: AttemptId,
        failure: Failure,
        sample: u64,
    ) -> Result<Decision, StoreError> {
        self.submit(move |db| db.fail_action(task_id, lease, attempt, failure, sample))
            .await
    }

    pub async fn promote_due(&self) -> Result<usize, StoreError> {
        self.submit(|db| db.promote_due()).await
    }

    pub async fn claim_task(&self, worker_id: WorkerId) -> Result<Option<Task>, StoreError> {
        self.submit(move |db| db.claim_task(worker_id)).await
    }

    pub async fn renew_lease(&self, task_id: TaskId, lease: Lease) -> Result<Lease, StoreError> {
        self.submit(move |db| db.renew_lease(task_id, lease)).await
    }

    pub async fn requeue_expired(&self) -> Result<usize, StoreError> {
        self.submit(|db| db.requeue_expired()).await
    }

    pub async fn save_worker_checkpoint(
        &self,
        task_id: TaskId,
        lease: Lease,
    ) -> Result<ak_core::CheckpointId, StoreError> {
        self.submit(move |db| db.save_worker_checkpoint(task_id, lease))
            .await
    }

    pub async fn task(&self, id: TaskId) -> Result<Option<Task>, StoreError> {
        self.submit(move |db| db.task(id)).await
    }

    pub async fn save_checkpoint(&self, run: RunId) -> Result<ak_core::CheckpointId, StoreError> {
        self.submit(move |db| db.save_checkpoint(run)).await
    }
    pub async fn checkpoints(
        &self,
        run: RunId,
    ) -> Result<Vec<(u64, ak_core::CheckpointId)>, StoreError> {
        self.submit(move |db| db.checkpoints(run)).await
    }
    pub async fn checkpoint(
        &self,
        id: ak_core::CheckpointId,
    ) -> Result<ak_core::checkpoint::CheckpointSnapshot, StoreError> {
        self.submit(move |db| db.checkpoint(id)).await
    }
    /// Drain accepted work and wait until the file lock has been released.
    pub async fn shutdown(self) -> Result<(), StoreError> {
        drop(self.commands);
        self.stopped.await.map_err(|_| stopped())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn queue_full_fails_fast_and_shutdown_drains() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("db");
        for capacity in [0, 17] {
            assert!(StorageWorker::open(path.clone(), capacity).await.is_err());
        }
        let worker = StorageWorker::open(path, 1).await.unwrap();
        let permit = worker.commands.reserve().await.unwrap();
        assert!(
            matches!(worker.runs_page(None,1).await,Err(StoreError::Backend(message)) if message.contains("queue full"))
        );
        let (sent, received) = oneshot::channel();
        permit.send(Box::new(move |_| {
            let _ = sent.send(thread::current().id());
        }));
        worker.shutdown().await.unwrap();
        assert_ne!(received.await.unwrap(), thread::current().id());
    }
}
