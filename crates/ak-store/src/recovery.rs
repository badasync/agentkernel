//! Restart uses the same verified projection as live execution. A pass is
//! repeatable. Each transition commits separately and rechecks its preconditions.
use super::{RedbEventStore, backend, queue::JOURNAL};
use ak_core::{
    AttemptId, RunId, StoreError, TaskId,
    action::Resolution,
    execution::{ExecutionEvent, ExecutionPayload as Payload, ExecutionProjection, TaskState},
};
use redb::ReadableTable;

impl RedbEventStore {
    pub fn execution(&self, run: RunId) -> Result<ExecutionProjection, StoreError> {
        self.queue_lock()?
            .as_ref()
            .and_then(|q| q.run(run))
            .cloned()
            .ok_or(StoreError::RunNotFound(run))
    }

    pub fn execution_events(&self, run: RunId) -> Result<Vec<ExecutionEvent>, StoreError> {
        let guard = self.queue_lock()?;
        let expected = guard
            .as_ref()
            .and_then(|q| q.run(run))
            .ok_or(StoreError::RunNotFound(run))?
            .event_count();
        let mut events = Vec::with_capacity(expected);
        let tx = self.snapshot()?;
        let journal = tx.open_table(JOURNAL).map_err(backend)?;
        for row in journal.iter().map_err(backend)? {
            let (_, data) = row.map_err(backend)?;
            let event: ExecutionEvent = serde_json::from_str(data.value())?;
            if event.run_id == run {
                events.push(event);
            }
        }
        if events.len() != expected {
            return Err(StoreError::Corruption("execution prefix changed".into()));
        }
        Ok(events)
    }

    /// An operator must identify the exact unresolved attempt. A stale
    /// decision can never settle a later attempt of the same logical action.
    pub fn reconcile(
        &self,
        task_id: TaskId,
        attempt: AttemptId,
        resolution: Resolution,
    ) -> Result<(), StoreError> {
        self.execution_update(|tx, q| {
            let now = self.now();
            let id = q.task(task_id).ok_or(StoreError::IdentityConflict)?.run_id;
            q.append(
                tx,
                id,
                now,
                Payload::Reconciled {
                    task_id,
                    attempt,
                    resolution,
                },
            )?;
            q.settle(tx, id, now)
        })
    }

    pub fn recover(&self, mut sample: impl FnMut() -> u64) -> Result<usize, StoreError> {
        let mut count = self.requeue_expired()?;
        let pending: Vec<_> = {
            let guard = self.queue_lock()?;
            let now = self.now();
            let q = guard.as_ref().ok_or(StoreError::IdentityConflict)?;
            let mut pending = Vec::new();
            for task in q.active_tasks() {
                let run = q.run(task.run_id).ok_or(StoreError::IdentityConflict)?;

                if let TaskState::InFlight(lease) = task.state
                    && lease.expires_at <= now
                {
                    let action = run
                        .action(task.task_id)
                        .ok_or(StoreError::IdentityConflict)?;
                    pending.push((
                        task,
                        lease,
                        action.latest.ok_or(StoreError::IdentityConflict)?,
                        action.input.non_idempotent,
                        run.state() == ak_core::execution::ExecutionState::Cancelling,
                    ));
                }
            }
            pending
        };
        for (task, lease, attempt, unknown, cancelling) in pending {
            let task_id = task.task_id;
            if unknown {
                self.execution_update(|tx, q| {
                    q.append(
                        tx,
                        task.run_id,
                        self.now(),
                        Payload::OutcomeUnknown {
                            task_id,
                            lease,
                            attempt,
                        },
                    )
                })?;
            } else if cancelling {
                self.execution_update(|tx, q| {
                    let now = self.now();
                    q.append(
                        tx,
                        task.run_id,
                        now,
                        Payload::CancellationExpired { task_id, lease },
                    )?;
                    q.settle(tx, task.run_id, now)
                })?;
            } else {
                let mut draws = 0;
                loop {
                    draws += 1;
                    match self.retry_interrupted(task_id, lease, attempt, sample()) {
                        Err(StoreError::Retry(ak_core::retry::RetryError::Resample))
                            if draws < 16 =>
                        {
                            continue;
                        }
                        result => {
                            result?;
                            break;
                        }
                    }
                }
            }
            count += 1;
        }
        Ok(count + self.promote_due()?)
    }
}

impl RedbEventStore {
    pub fn cancel_run(&self, run: RunId) -> Result<(), StoreError> {
        self.execution_update(|tx, q| {
            let projection = q.run(run).ok_or(StoreError::RunNotFound(run))?;
            if projection.state().is_terminal()
                || projection.cancellation() != ak_core::execution::CancellationState::None
            {
                return Ok(());
            }
            let now = self.now();
            q.append(tx, run, now, Payload::CancellationRequested {})?;
            q.settle(tx, run, now)
        })
    }

    /// Worker confirmation that no effect occurred. Report any uncertainty
    /// with finish_action(Outcome::Ambiguous) instead.
    pub fn acknowledge_cancel(
        &self,
        task_id: TaskId,
        lease: ak_core::execution::Lease,
    ) -> Result<(), StoreError> {
        self.execution_update(|tx, q| {
            let now = self.now();
            let task = q.authorize(task_id, lease, now)?;
            q.append(
                tx,
                task.run_id,
                now,
                Payload::CancellationAcknowledged { task_id, lease },
            )?;
            q.settle(tx, task.run_id, now)
        })
    }
}
