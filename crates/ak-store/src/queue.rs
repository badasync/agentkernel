//! The ordered v2 journal is the durable queue. All in-memory indexes are
//! rebuilt by the same reducer used at commit. No polling thread owns state.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use ak_core::{
    ActionId, EventId, LeaseToken, RunId, StoreError, TaskId, WorkerId, WorkflowId,
    execution::{
        ExecutionEvent, ExecutionPayload as Payload, ExecutionProjection, LEASE_DURATION, Lease,
        Task, TaskState,
    },
};
use redb::{
    Durability, ReadTransaction, ReadableTable, TableDefinition, TableError, WriteTransaction,
};
use time::OffsetDateTime;

use super::{EVENT_IDS, METADATA, RUNS, RedbEventStore, Storage, backend, limit};

pub const MAX_ACTIVE_LEASES: usize = 16;
pub const TASK_CAPACITY: usize = 256;
pub(crate) const JOURNAL: TableDefinition<u64, &str> = TableDefinition::new("execution_events");
const HEAD: &str = "execution_head";
const MAX_ROWS: usize = 65_536;
const MAX_ROW_BYTES: usize = 1024;

#[derive(Default)]
pub(crate) struct Queue {
    pub(super) checkpoints: BTreeMap<ak_core::CheckpointId, (RunId, u64, [u8; 32])>,
    pub(crate) keys: BTreeMap<ak_core::IdempotencyKey, TaskId>,
    pub(crate) current: BTreeMap<WorkflowId, RunId>,
    attempts: BTreeSet<ak_core::AttemptId>,
    runs: BTreeMap<RunId, ExecutionProjection>,
    events: BTreeSet<EventId>,
    outstanding: BTreeSet<TaskId>,
    owners: BTreeMap<TaskId, RunId>,
    ready: VecDeque<TaskId>,
}

fn damaged() -> StoreError {
    StoreError::Corruption("inconsistent execution journal".into())
}

impl Queue {
    pub(super) fn snapshot_capacity(&self) -> bool {
        self.checkpoints.len() < 256 && self.events.len() + 2 <= MAX_ROWS
    }

    pub(crate) fn run(&self, id: RunId) -> Option<&ExecutionProjection> {
        self.runs.get(&id)
    }

    pub(crate) fn task(&self, id: TaskId) -> Option<Task> {
        self.run(*self.owners.get(&id)?)?.task(id)
    }

    pub(crate) fn authorize(
        &self,
        task_id: TaskId,
        lease: Lease,
        now: OffsetDateTime,
    ) -> Result<Task, StoreError> {
        let task = self.task(task_id).ok_or(StoreError::StaleFencingToken)?;
        if !self
            .run(task.run_id)
            .ok_or_else(damaged)?
            .owns(task_id, lease, now)
        {
            return Err(StoreError::StaleFencingToken);
        }
        Ok(task)
    }

    fn eligible(&self, scope: Option<RunId>) -> Option<TaskId> {
        self.ready.iter().copied().find(|id| {
            self.task(*id)
                .filter(|t| scope.is_none_or(|r| t.run_id == r))
                .and_then(|t| self.run(t.run_id))
                .is_some_and(|r| !r.awaiting_reconciliation())
        })
    }

    fn leased(&self) -> impl Iterator<Item = (Task, Lease)> + '_ {
        self.active_tasks().filter_map(|task| match task.state {
            TaskState::Leased(lease) | TaskState::InFlight(lease) => Some((task, lease)),
            _ => None,
        })
    }

    fn load(tx: &ReadTransaction) -> Result<Self, StoreError> {
        let meta = tx.open_table(METADATA).map_err(backend)?;
        let version = meta
            .get("store_schema_version")
            .map_err(backend)?
            .ok_or_else(damaged)?;
        let head = meta.get(HEAD).map_err(backend)?;
        let journal = match (version.value(), tx.open_table(JOURNAL)) {
            ("1", Err(TableError::TableDoesNotExist(_))) if head.is_none() => {
                super::checkpoint::verify(tx, &BTreeMap::new())?;
                return Ok(Self::default());
            }
            ("2", Ok(table)) => table,
            _ => return Err(damaged()),
        };
        let ids = tx.open_table(EVENT_IDS).map_err(backend)?;
        let runs = tx.open_table(RUNS).map_err(backend)?;
        let mut queue = Self::default();
        for row in journal.iter().map_err(backend)? {
            let (ordinal, data) = row.map_err(backend)?;
            if ordinal.value() != queue.events.len() as u64 + 1
                || data.value().len() > MAX_ROW_BYTES
            {
                return Err(damaged());
            }
            let event: ExecutionEvent = serde_json::from_str(data.value())?;
            if runs
                .get(event.run_id.to_string().as_str())
                .map_err(backend)?
                .is_some()
                || ids
                    .get(event.event_id.to_string().as_str())
                    .map_err(backend)?
                    .is_some()
            {
                return Err(damaged());
            }
            queue.apply(&event)?;
        }
        if queue.events.is_empty()
            || head.ok_or_else(damaged)?.value() != queue.events.len().to_string()
            || queue.runs.values().any(|run| run.tasks().len() == 0)
        {
            return Err(damaged());
        }
        super::checkpoint::verify(tx, &queue.checkpoints)?;
        Ok(queue)
    }

    // Only called on a private candidate. Discard it on any failed check.
    fn apply(&mut self, event: &ExecutionEvent) -> Result<(), StoreError> {
        if self.events.len() >= MAX_ROWS {
            return Err(limit("execution journal"));
        }
        if !self.events.insert(event.event_id) {
            return Err(StoreError::IdentityConflict);
        }
        let id = event.run_id;
        if let Payload::RunCreated {
            workflow_id,
            parent_run_id,
            root_run_id,
        } = event.payload
        {
            if self.runs.contains_key(&id)
                || self.current.get(&workflow_id).copied() != parent_run_id
            {
                return Err(StoreError::IdentityConflict);
            }
            if let Some(parent) = parent_run_id {
                let previous = self.run(parent).ok_or_else(damaged)?;
                if previous.state() != ak_core::execution::ExecutionState::Completed
                    || previous.root_run_id() != root_run_id
                {
                    return Err(StoreError::IdentityConflict);
                }
            }
            self.current.insert(workflow_id, id);
            self.runs
                .insert(id, ExecutionProjection::start(event, MAX_ROWS)?);
            return Ok(());
        }
        // Every continuation carries the exact policy and remaining balance
        // of its completed parent, including zero. Recheck this on reopen.
        if event.sequence == 3
            && let Some(parent) = self.run(id).and_then(|r| r.parent_run_id())
        {
            let previous = self.run(parent).ok_or_else(damaged)?;
            let actual = match event.payload {
                Payload::RetryConfigured {
                    config,
                    remaining_retries,
                } => Some((config, remaining_retries)),
                _ => None,
            };
            if previous
                .retry_config()
                .map(|c| (c, previous.remaining_retries()))
                != actual
            {
                return Err(damaged());
            }
        }
        if let Payload::TaskClaimed { task_id, .. } = event.payload
            && self.eligible(None) != Some(task_id)
            // Prior schedulers always selected the global head, even when
            // its sibling had an unknown outcome. Preserve those journals.
            && self.ready.front() != Some(&task_id)
        {
            return Err(damaged());
        }
        if let Payload::RunTaskClaimed { task_id, .. } = event.payload
            && self.eligible(Some(id)) != Some(task_id)
        {
            return Err(damaged());
        }
        let run = self.runs.get_mut(&id).ok_or_else(damaged)?;
        run.apply(event)?;
        for task in run.tasks().filter(|t| {
            matches!(
                t.state,
                TaskState::Completed | TaskState::Failed | TaskState::Cancelled
            )
        }) {
            self.outstanding.remove(&task.task_id);
        }
        match event.payload {
            Payload::CancellationRequested {} => {
                self.ready.retain(|id| self.outstanding.contains(id))
            }
            Payload::CancellationAcknowledged { .. }
            | Payload::CancellationExpired { .. }
            | Payload::RunCancelled {}
            | Payload::RunStarted {}
            | Payload::RetryConfigured { .. }
            | Payload::RetryDecided { .. } => {}
            Payload::OutcomeUnknown { .. }
            | Payload::Reconciled {
                resolution:
                    ak_core::action::Resolution::Completed | ak_core::action::Resolution::Failed,
                ..
            } => {}
            Payload::Reconciled {
                task_id,
                resolution: ak_core::action::Resolution::Retry,
                ..
            }
            | Payload::RetryDue { task_id } => self.ready.push_back(task_id),
            Payload::DeadlineExceeded { task_id } => self.ready.retain(|&id| id != task_id),
            Payload::LeaseRenewed { .. } => {}
            Payload::LeaseExpired { task_id, .. } => self.ready.push_back(task_id),
            Payload::WorkerCheckpointSaved {
                checkpoint_id,
                last_sequence,
                snapshot_digest,
                ..
            }
            | Payload::CheckpointSaved {
                checkpoint_id,
                last_sequence,
                snapshot_digest,
            } => {
                if self.checkpoints.len() >= 256 {
                    return Err(limit("checkpoint count"));
                }
                if self
                    .checkpoints
                    .insert(checkpoint_id, (id, last_sequence, snapshot_digest))
                    .is_some()
                {
                    return Err(damaged());
                }
            }
            Payload::ActionStarted { attempt, .. } => {
                if !self.attempts.insert(attempt) {
                    return Err(StoreError::IdentityConflict);
                }
            }
            Payload::ActionFinished { .. } | Payload::RunCompleted {} | Payload::RunFailed {} => {}
            Payload::ActionProposed {
                task_id, action_id, ..
            }
            | Payload::TaskQueued { task_id, action_id } => {
                if self
                    .keys
                    .insert(super::actions::key(run.workflow_id(), action_id), task_id)
                    .is_some()
                {
                    return Err(StoreError::IdentityConflict);
                }
                if self.outstanding.len() >= TASK_CAPACITY {
                    return Err(StoreError::QueueFull);
                }
                self.outstanding.insert(task_id);
                if self.owners.insert(task_id, id).is_some() {
                    return Err(StoreError::IdentityConflict);
                }
                self.ready.push_back(task_id);
            }
            Payload::RunTaskClaimed { task_id, .. } | Payload::TaskClaimed { task_id, .. } => {
                self.ready.retain(|&id| id != task_id);
            }
            _ => return Err(damaged()),
        }
        Ok(())
    }

    /// Snapshot only the bounded active set. No historical task scan.
    pub(crate) fn active_tasks(&self) -> impl Iterator<Item = Task> + '_ {
        self.outstanding.iter().filter_map(|id| self.task(*id))
    }

    pub(crate) fn settle(
        &mut self,
        tx: &WriteTransaction,
        id: RunId,
        now: OffsetDateTime,
    ) -> Result<(), StoreError> {
        if let Some(payload) = self.run(id).ok_or_else(damaged)?.settlement() {
            self.append(tx, id, now, payload)?;
        }
        Ok(())
    }

    pub(crate) fn append(
        &mut self,
        tx: &WriteTransaction,
        id: RunId,
        now: OffsetDateTime,
        payload: Payload,
    ) -> Result<(), StoreError> {
        let run = self.run(id);
        // Dispatch policy is enforced at admission. Historical v2 journals
        // allowed sibling work while an outcome was unresolved.
        if run.is_some_and(ExecutionProjection::awaiting_reconciliation)
            && matches!(
                payload,
                Payload::TaskClaimed { .. }
                    | Payload::RunTaskClaimed { .. }
                    | Payload::ActionStarted { .. }
                    | Payload::ActionProposed { .. }
                    | Payload::TaskQueued { .. }
            )
        {
            return Err(ak_core::execution::ExecutionError::Transition.into());
        }
        let sequence = run.map_or(1, |r| r.event_count() as u64 + 1);
        let event = ExecutionEvent::new(
            EventId::new(),
            id,
            sequence,
            now,
            run.map(ExecutionProjection::last_event_id),
            payload,
        )?;
        if tx
            .open_table(EVENT_IDS)
            .map_err(backend)?
            .get(event.event_id.to_string().as_str())
            .map_err(backend)?
            .is_some()
        {
            return Err(StoreError::IdentityConflict);
        }
        let data = serde_json::to_string(&event)?;
        if data.len() > MAX_ROW_BYTES {
            return Err(limit("execution event bytes"));
        }
        self.apply(&event)?;
        let ordinal = self.events.len() as u64;
        if tx
            .open_table(JOURNAL)
            .map_err(backend)?
            .insert(ordinal, data.as_str())
            .map_err(backend)?
            .is_some()
        {
            return Err(damaged());
        }
        let mut meta = tx.open_table(METADATA).map_err(backend)?;
        meta.insert("store_schema_version", "2").map_err(backend)?;
        meta.insert(HEAD, ordinal.to_string().as_str())
            .map_err(backend)?;
        Ok(())
    }
}

impl RedbEventStore {
    pub(super) fn queue_lock(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, Option<Queue>>, StoreError> {
        let mut guard = self
            .queue
            .lock()
            .map_err(|_| StoreError::Backend("execution cache poisoned".into()))?;
        if guard.is_none() {
            *guard = Some(Queue::load(&self.snapshot()?)?);
        }
        Ok(guard)
    }

    pub(super) fn verify_queue(&self) -> Result<(), StoreError> {
        drop(self.queue_lock()?);
        Ok(())
    }

    // Caller holds the redb writer, so another schema cannot race this check.
    pub(super) fn exclude_execution_ids(
        &self,
        id: RunId,
        event: EventId,
    ) -> Result<(), StoreError> {
        let guard = self.queue_lock()?;
        let queue = guard.as_ref().ok_or_else(damaged)?;
        if queue.run(id).is_some() || queue.events.contains(&event) {
            return Err(StoreError::IdentityConflict);
        }
        Ok(())
    }

    pub(crate) fn execution_update<T>(
        &self,
        operation: impl FnOnce(&WriteTransaction, &mut Queue) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let Storage::ReadWrite(db) = &self.storage else {
            return Err(StoreError::ReadOnly);
        };
        let mut tx = db.begin_write().map_err(backend)?;
        tx.set_durability(Durability::Immediate).map_err(backend)?;
        let mut cache = self.queue_lock()?;
        let mut queue = cache.take().ok_or_else(damaged)?;
        let result = operation(&tx, &mut queue)?;
        tx.commit().map_err(backend)?;
        *cache = Some(queue);
        Ok(result)
    }

    /// A new run starts a root workflow. Repeating the identical task identity
    /// returns its current state, even if its first response was lost.
    pub fn submit_task(
        &self,
        workflow_id: WorkflowId,
        run_id: RunId,
        task_id: TaskId,
        action_id: ActionId,
    ) -> Result<Task, StoreError> {
        self.execution_update(|tx, queue| {
            if let Some(task) = queue.task(task_id) {
                if (task.workflow_id, task.run_id, task.action_id)
                    == (workflow_id, run_id, action_id)
                    && queue
                        .run(run_id)
                        .and_then(|r| r.action(task_id))
                        .is_some_and(|a| a.input == Default::default())
                {
                    return Ok(task);
                }
                return Err(StoreError::IdentityConflict);
            }
            if queue.outstanding.len() >= TASK_CAPACITY {
                return Err(StoreError::QueueFull);
            }
            let now = self.now();
            if let Some(run) = queue.run(run_id) {
                if run.workflow_id() != workflow_id {
                    return Err(StoreError::IdentityConflict);
                }
            } else {
                if tx
                    .open_table(RUNS)
                    .map_err(backend)?
                    .get(run_id.to_string().as_str())
                    .map_err(backend)?
                    .is_some()
                {
                    return Err(StoreError::IdentityConflict);
                }
                queue.append(
                    tx,
                    run_id,
                    now,
                    Payload::RunCreated {
                        workflow_id,
                        root_run_id: run_id,
                        parent_run_id: None,
                    },
                )?;
                queue.append(tx, run_id, now, Payload::RunStarted {})?;
            }
            queue.append(tx, run_id, now, Payload::TaskQueued { task_id, action_id })?;
            queue.task(task_id).ok_or_else(damaged)
        })
    }

    /// Renew an active lease using the trusted clock after acquiring the writer.
    pub fn renew_lease(&self, task_id: TaskId, lease: Lease) -> Result<Lease, StoreError> {
        self.execution_update(|tx, queue| {
            let now = self.now();
            let task = queue.authorize(task_id, lease, now)?;
            let expires_at = now.checked_add(LEASE_DURATION).ok_or_else(damaged)?;
            if expires_at <= lease.expires_at {
                return Ok(lease);
            }
            queue.append(
                tx,
                task.run_id,
                now,
                Payload::LeaseRenewed {
                    task_id,
                    lease,
                    expires_at,
                },
            )?;
            Ok(Lease {
                expires_at,
                ..lease
            })
        })
    }

    /// Scheduler-only recovery. No action has started in the Leased state.
    pub fn requeue_expired(&self) -> Result<usize, StoreError> {
        self.execution_update(|tx, queue| {
            let now = self.now();
            queue.expire_deadlines(tx, now)?;
            let expired: Vec<_> = queue
                .leased()
                .filter(|(task, lease)| {
                    matches!(task.state, TaskState::Leased(_)) && now >= lease.expires_at
                })
                .collect();
            for &(task, lease) in &expired {
                queue.append(
                    tx,
                    task.run_id,
                    now,
                    Payload::LeaseExpired {
                        task_id: task.task_id,
                        lease,
                    },
                )?;
            }
            Ok(expired.len())
        })
    }

    /// Discover durable run IDs even when the submitter died before seeing
    /// the generated ID. The journal limit bounds this ordered result.
    pub fn execution_ids(&self) -> Result<Vec<RunId>, StoreError> {
        let guard = self.queue_lock()?;
        Ok(guard
            .as_ref()
            .ok_or_else(damaged)?
            .runs
            .keys()
            .copied()
            .collect())
    }

    /// Consume the FIFO head only when a lease commits. Scheduler recovery
    /// releases capacity for abandoned leases.
    pub fn claim_task(&self, worker_id: WorkerId) -> Result<Option<Task>, StoreError> {
        self.claim_scoped(worker_id, None)
    }

    /// A targeted resume never takes an unrelated workflow's lease.
    pub fn claim_run_task(
        &self,
        worker_id: WorkerId,
        id: RunId,
    ) -> Result<Option<Task>, StoreError> {
        self.claim_scoped(worker_id, Some(id))
    }

    fn claim_scoped(
        &self,
        worker_id: WorkerId,
        scope: Option<RunId>,
    ) -> Result<Option<Task>, StoreError> {
        self.execution_update(|tx, queue| {
            let now = self.now();
            queue.expire_deadlines(tx, now)?;
            let Some(task_id) = queue.eligible(scope) else {
                return Ok(None);
            };
            if queue.leased().take(MAX_ACTIVE_LEASES).count() >= MAX_ACTIVE_LEASES {
                return Ok(None);
            }
            let task = queue.task(task_id).ok_or_else(damaged)?;
            if task.state != TaskState::Queued {
                return Err(damaged());
            }
            let lease = Lease {
                worker_id,
                lease_token: LeaseToken::new(),
                fencing_token: queue
                    .run(task.run_id)
                    .ok_or_else(damaged)?
                    .next_fence(task_id)?,
                expires_at: now.checked_add(LEASE_DURATION).ok_or_else(damaged)?,
            };
            queue.append(
                tx,
                task.run_id,
                now,
                if scope.is_some() {
                    Payload::RunTaskClaimed { task_id, lease }
                } else {
                    Payload::TaskClaimed { task_id, lease }
                },
            )?;
            Ok(Some(queue.task(task_id).ok_or_else(damaged)?))
        })
    }

    pub fn task(&self, id: TaskId) -> Result<Option<Task>, StoreError> {
        Ok(self.queue_lock()?.as_ref().ok_or_else(damaged)?.task(id))
    }
}
