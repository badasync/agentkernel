//! Transactional retry scheduling. Only committed events drive promotion.
use super::{RedbEventStore, queue::Queue};
use ak_core::{
    AttemptId, StoreError, TaskId,
    execution::{ExecutionError, ExecutionPayload as Payload, Lease, TaskState},
    retry::{Decision, Failure, FailureReport, RetryCause},
};
use redb::WriteTransaction;
use time::OffsetDateTime;

impl Queue {
    pub(crate) fn record_failure(
        &mut self,
        tx: &WriteTransaction,
        task_id: TaskId,
        now: OffsetDateTime,
        report: FailureReport,
    ) -> Result<Decision, StoreError> {
        let task = self.task(task_id).ok_or(StoreError::StaleFencingToken)?;
        let run = self
            .run(task.run_id)
            .ok_or(StoreError::RunNotFound(task.run_id))?;
        let decision = run
            .failure_decision(task_id, now, report)
            .map_err(|e| match e {
                ExecutionError::Retry(err) => StoreError::Retry(err),
                other => other.into(),
            })?;
        self.append(
            tx,
            task.run_id,
            now,
            Payload::RetryDecided {
                task_id,
                report,
                decision,
            },
        )?;
        self.settle(tx, task.run_id, now)?;
        Ok(decision)
    }

    /// A deadline stops new dispatch. Never infer an outcome for an action
    /// that crossed the start boundary.
    pub(crate) fn expire_deadlines(
        &mut self,
        tx: &WriteTransaction,
        now: OffsetDateTime,
    ) -> Result<(), StoreError> {
        let expired: Vec<_> = self
            .active_tasks()
            .filter(|t| {
                matches!(
                    t.state,
                    TaskState::Queued | TaskState::Leased(_) | TaskState::WaitingRetry(_)
                ) && self.run(t.run_id).is_some_and(|r| r.deadline_reached(now))
            })
            .collect();
        for task in expired {
            self.append(
                tx,
                task.run_id,
                now,
                Payload::DeadlineExceeded {
                    task_id: task.task_id,
                },
            )?;
            self.settle(tx, task.run_id, now)?;
        }
        Ok(())
    }
}

impl RedbEventStore {
    /// Record a known failure under the current worker credentials. An unknown
    /// outcome must be reported separately as ambiguous. On RetryError::Resample
    /// no state changed and the caller can supply a fresh random word.
    pub fn fail_action(
        &self,
        task_id: TaskId,
        lease: Lease,
        attempt: AttemptId,
        failure: Failure,
        sample: u64,
    ) -> Result<Decision, StoreError> {
        self.execution_update(|tx, q| {
            let now = self.now();
            q.authorize(task_id, lease, now)?;
            q.record_failure(
                tx,
                task_id,
                now,
                FailureReport {
                    lease,
                    attempt,
                    cause: RetryCause::Failed(failure),
                    sample,
                },
            )
        })
    }

    /// Scheduler only. Expired pure attempts consume the same retry budget
    /// as observed failures. Never redispatch non-idempotent work here.
    pub fn retry_interrupted(
        &self,
        task_id: TaskId,
        lease: Lease,
        attempt: AttemptId,
        sample: u64,
    ) -> Result<Decision, StoreError> {
        self.execution_update(|tx, q| {
            q.record_failure(
                tx,
                task_id,
                self.now(),
                FailureReport {
                    lease,
                    attempt,
                    cause: RetryCause::Interrupted,
                    sample,
                },
            )
        })
    }

    /// Fail overdue pending work and append due retries to the FIFO tail,
    /// ordered by persisted schedule and then by task ID for deterministic ties.
    pub fn promote_due(&self) -> Result<usize, StoreError> {
        self.execution_update(|tx, q| {
            let now = self.now();
            q.expire_deadlines(tx, now)?;
            let mut due: Vec<_> = q
                .active_tasks()
                .filter_map(|t| match t.state {
                    TaskState::WaitingRetry(at) if at <= now => Some((at, t.task_id, t.run_id)),
                    _ => None,
                })
                .collect();
            due.sort_unstable();
            for &(_, task_id, run_id) in &due {
                q.append(tx, run_id, now, Payload::RetryDue { task_id })?;
            }
            Ok(due.len())
        })
    }
}
