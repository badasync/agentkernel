//! Workflow-wide deduplication is rebuilt from the ordered journal on open.
use super::{RUNS, RedbEventStore, backend};
use ak_core::{
    ActionId, AttemptId, IdempotencyKey, RunId, StoreError, TaskId, WorkflowId,
    action::{ActionRecord, MockAction, Outcome},
    execution::{ExecutionPayload as Payload, Lease, Task},
    retry::RetryConfig,
};
use redb::ReadableTable;

pub(crate) fn key(workflow: WorkflowId, action: ActionId) -> IdempotencyKey {
    IdempotencyKey::new(workflow, action.as_uuid().as_bytes())
}

impl RedbEventStore {
    /// The first submission chooses the task ID. Repeated submissions return
    /// that task, including its original run and any unresolved outcome.
    pub fn submit_action(
        &self,
        workflow: WorkflowId,
        run: RunId,
        parent: Option<RunId>,
        action: ActionId,
        input: MockAction,
    ) -> Result<Task, StoreError> {
        self.submit_inner(workflow, run, parent, action, input, None)
    }

    /// Configure a root on its first admission. Further submissions cannot
    /// reset the retry budget, change the deadline or replace its policy.
    pub fn submit_with_policy(
        &self,
        workflow: WorkflowId,
        run: RunId,
        action: ActionId,
        input: MockAction,
        config: RetryConfig,
    ) -> Result<Task, StoreError> {
        config.validate()?;
        self.submit_inner(workflow, run, None, action, input, Some(config))
    }

    fn submit_inner(
        &self,
        workflow: WorkflowId,
        run: RunId,
        parent: Option<RunId>,
        action: ActionId,
        input: MockAction,
        config: Option<RetryConfig>,
    ) -> Result<Task, StoreError> {
        self.execution_update(|tx, q| {
            if let Some(existing) = q.run(run) {
                if existing.workflow_id() != workflow
                    || existing.parent_run_id() != parent
                    || config.is_some_and(|c| existing.retry_config() != Some(c))
                {
                    return Err(StoreError::IdentityConflict);
                }
            } else if tx
                .open_table(RUNS)
                .map_err(backend)?
                .get(run.to_string().as_str())
                .map_err(backend)?
                .is_some()
            {
                return Err(StoreError::IdentityConflict);
            }
            if q.run(run).is_none() {
                let uuid = run.as_uuid();
                if uuid.get_version_num() != 4
                    || (uuid.as_bytes()[8] & 0xc0) != 0x80
                    || q.current.get(&workflow).copied() != parent
                    || parent.is_some_and(|p| {
                        !q.run(p).is_some_and(|r| {
                            r.state() == ak_core::execution::ExecutionState::Completed
                        })
                    })
                {
                    return Err(StoreError::IdentityConflict);
                }
            }
            if let Some(&id) = q.keys.get(&key(workflow, action)) {
                let task = q.task(id).ok_or(StoreError::IdentityConflict)?;
                let record = q
                    .run(task.run_id)
                    .and_then(|r| r.action(id))
                    .ok_or(StoreError::IdentityConflict)?;
                if record.input != input || task.action_id != action {
                    return Err(StoreError::IdentityConflict);
                }
                return Ok(task);
            }
            let now = self.now();
            if q.run(run).is_none() {
                let root = match parent {
                    Some(id) => q.run(id).ok_or(StoreError::RunNotFound(id))?.root_run_id(),
                    None => run,
                };
                q.append(
                    tx,
                    run,
                    now,
                    Payload::RunCreated {
                        workflow_id: workflow,
                        root_run_id: root,
                        parent_run_id: parent,
                    },
                )?;
                q.append(tx, run, now, Payload::RunStarted {})?;
                let inherited = parent
                    .and_then(|id| q.run(id))
                    .and_then(|p| Some((p.retry_config()?, p.remaining_retries())));
                if let Some((config, remaining_retries)) =
                    inherited.or_else(|| config.map(|c| (c, c.max_total_retries)))
                {
                    q.append(
                        tx,
                        run,
                        now,
                        Payload::RetryConfigured {
                            config,
                            remaining_retries,
                        },
                    )?;
                }
            }
            let task_id = TaskId::new();
            q.append(
                tx,
                run,
                now,
                Payload::ActionProposed {
                    task_id,
                    action_id: action,
                    input,
                    fingerprint: input.fingerprint(),
                },
            )?;
            q.task(task_id).ok_or(StoreError::IdentityConflict)
        })
    }

    pub fn action_record(&self, id: TaskId) -> Result<ActionRecord, StoreError> {
        let guard = self.queue_lock()?;
        let q = guard.as_ref().ok_or(StoreError::IdentityConflict)?;
        q.task(id)
            .and_then(|t| q.run(t.run_id))
            .and_then(|r| r.action(id))
            .ok_or(StoreError::IdentityConflict)
    }

    pub fn start_action(&self, task_id: TaskId, lease: Lease) -> Result<AttemptId, StoreError> {
        self.execution_update(|tx, q| {
            let now = self.now();
            let task = q.authorize(task_id, lease, now)?;
            let attempt = AttemptId::new();
            q.append(
                tx,
                task.run_id,
                now,
                Payload::ActionStarted {
                    task_id,
                    lease,
                    attempt,
                },
            )?;
            Ok(attempt)
        })
    }

    pub fn finish_action(
        &self,
        task_id: TaskId,
        lease: Lease,
        attempt: AttemptId,
        outcome: Outcome,
    ) -> Result<(), StoreError> {
        self.finish(task_id, lease, attempt, outcome, false)
    }

    /// Atomically include the outcome in a scheduler snapshot when space permits.
    pub fn finish_with_checkpoint(
        &self,
        task_id: TaskId,
        lease: Lease,
        attempt: AttemptId,
        outcome: Outcome,
    ) -> Result<(), StoreError> {
        self.finish(task_id, lease, attempt, outcome, true)
    }

    fn finish(
        &self,
        task_id: TaskId,
        lease: Lease,
        attempt: AttemptId,
        outcome: Outcome,
        snapshot: bool,
    ) -> Result<(), StoreError> {
        self.execution_update(|tx, q| {
            let now = self.now();
            let task = q.authorize(task_id, lease, now)?;
            q.append(
                tx,
                task.run_id,
                now,
                Payload::ActionFinished {
                    task_id,
                    lease,
                    attempt,
                    outcome,
                },
            )?;
            if snapshot && q.snapshot_capacity() {
                self.commit_checkpoint(tx, q, task.run_id, None, now)?;
            }
            q.settle(tx, task.run_id, now)
        })
    }
}
