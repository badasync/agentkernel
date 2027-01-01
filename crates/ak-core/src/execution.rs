//! ADR 0006 execution history. Each run has exactly one schema. Existing
//! recorders, stores and replay APIs continue to handle v1 directly.
//! New consumers dispatch on the first record, then reduce with the matching
//! projection. Task transitions share the causal history of their run.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    AttemptId,
    action::{ActionRecord, MockAction, Outcome},
    retry::{Decision, Failure, FailureReport, RetryCause, RetryConfig, RetryError},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::{OffsetDateTime, UtcOffset};

use crate::{
    ActionId, CorrelationId, EventEnvelope, EventError, EventId, LeaseToken, RunId, TaskId,
    WorkerId, WorkflowId,
};

pub const EVENT_SCHEMA_VERSION: u16 = 2;
pub const LEASE_DURATION: time::Duration = time::Duration::seconds(30);

#[derive(Debug, thiserror::Error)]
pub enum ExecutionError {
    #[error(transparent)]
    Retry(#[from] RetryError),
    #[error("checkpoint does not describe the current event prefix")]
    InvalidCheckpoint,
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Event(#[from] EventError),
    #[error("unsupported event schema version {0}")]
    UnsupportedSchema(u16),
    #[error("invalid execution lineage")]
    Lineage,
    #[error("execution identifiers must be RFC UUIDv4")]
    Identity,
    #[error("invalid execution causation")]
    Causation,
    #[error("invalid execution lifecycle transition")]
    Transition,
    #[error("incomplete execution log")]
    Incomplete,
    #[error("execution event limit exceeded")]
    Limit,
    #[error("schema changed within a run")]
    MixedSchema,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum VersionedEvent {
    V1(EventEnvelope),
    V2(ExecutionEvent),
}

impl VersionedEvent {
    /// Validate the envelope. Sequence and lifecycle checks require a projection.
    pub fn decode(bytes: &[u8]) -> Result<Self, ExecutionError> {
        #[derive(Deserialize)]
        struct Header {
            schema_version: u16,
        }
        // Parse the original bytes twice. A Value intermediary would silently
        // collapse duplicate fields before the strict typed decoder sees them.
        match serde_json::from_slice::<Header>(bytes)?.schema_version {
            crate::EVENT_SCHEMA_VERSION => {
                let event: EventEnvelope = serde_json::from_slice(bytes)?;
                event.validate()?;
                Ok(Self::V1(event))
            }
            EVENT_SCHEMA_VERSION => {
                let event: ExecutionEvent = serde_json::from_slice(bytes)?;
                event.validate()?;
                Ok(Self::V2(event))
            }
            other => Err(ExecutionError::UnsupportedSchema(other)),
        }
    }

    pub fn run_id(&self) -> RunId {
        match self {
            Self::V1(e) => e.run_id,
            Self::V2(e) => e.run_id,
        }
    }

    pub fn event_id(&self) -> EventId {
        match self {
            Self::V1(e) => e.event_id,
            Self::V2(e) => e.event_id,
        }
    }

    pub fn sequence(&self) -> u64 {
        match self {
            Self::V1(e) => e.sequence,
            Self::V2(e) => e.sequence,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Lease {
    pub worker_id: WorkerId,
    pub lease_token: LeaseToken,
    pub fencing_token: u64,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub enum TaskState {
    Queued,
    Leased(Lease),
    InFlight(Lease),
    WaitingRetry(#[serde(with = "time::serde::rfc3339")] OffsetDateTime),
    Completed,
    Failed,
    Ambiguous,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Task {
    pub workflow_id: WorkflowId,
    pub run_id: RunId,
    pub task_id: TaskId,
    pub action_id: ActionId,
    pub state: TaskState,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum ExecutionPayload {
    RunCreated {
        workflow_id: WorkflowId,
        root_run_id: RunId,
        parent_run_id: Option<RunId>,
    },
    RunStarted {},
    RetryConfigured {
        config: RetryConfig,
        remaining_retries: u32,
    },
    RetryDecided {
        task_id: TaskId,
        report: FailureReport,
        decision: Decision,
    },
    RetryDue {
        task_id: TaskId,
    },
    DeadlineExceeded {
        task_id: TaskId,
    },
    CheckpointSaved {
        checkpoint_id: crate::CheckpointId,
        last_sequence: u64,
        snapshot_digest: [u8; 32],
    },
    ActionProposed {
        task_id: TaskId,
        action_id: ActionId,
        input: MockAction,
        fingerprint: [u8; 32],
    },
    OutcomeUnknown {
        task_id: TaskId,
        lease: Lease,
        attempt: AttemptId,
    },
    Reconciled {
        task_id: TaskId,
        attempt: AttemptId,
        resolution: crate::action::Resolution,
    },
    ActionStarted {
        task_id: TaskId,
        lease: Lease,
        attempt: AttemptId,
    },
    ActionFinished {
        task_id: TaskId,
        lease: Lease,
        attempt: AttemptId,
        outcome: Outcome,
    },
    TaskQueued {
        task_id: TaskId,
        action_id: ActionId,
    },
    RunTaskClaimed {
        task_id: TaskId,
        lease: Lease,
    },
    TaskClaimed {
        task_id: TaskId,
        lease: Lease,
    },
    LeaseRenewed {
        task_id: TaskId,
        lease: Lease,
        #[serde(with = "time::serde::rfc3339")]
        expires_at: OffsetDateTime,
    },
    LeaseExpired {
        task_id: TaskId,
        lease: Lease,
    },
    WorkerCheckpointSaved {
        task_id: TaskId,
        lease: Lease,
        checkpoint_id: crate::CheckpointId,
        last_sequence: u64,
        snapshot_digest: [u8; 32],
    },
    CancellationRequested {},
    CancellationAcknowledged {
        task_id: TaskId,
        lease: Lease,
    },
    CancellationExpired {
        task_id: TaskId,
        lease: Lease,
    },
    RunSuspended {},
    RunReconciled {},
    RunCompleted {},
    RunFailed {},
    RunCancelled {},
}

/// V2 carries the event kind only in the digested payload. All event metadata
/// is supplied by the writer. No generation or clock reads occur on replay.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionEvent {
    pub schema_version: u16,
    pub event_id: EventId,
    pub run_id: RunId,
    pub sequence: u64,
    #[serde(with = "time::serde::rfc3339")]
    pub timestamp_utc: OffsetDateTime,
    pub correlation_id: CorrelationId,
    pub causation_id: Option<EventId>,
    pub payload: ExecutionPayload,
    pub payload_digest: String,
}

fn digest(payload: ExecutionPayload) -> Result<String, serde_json::Error> {
    Ok(format!(
        "sha256:{:x}",
        Sha256::digest(serde_json::to_vec(&payload)?)
    ))
}

impl ExecutionEvent {
    pub fn new(
        event_id: EventId,
        run_id: RunId,
        sequence: u64,
        timestamp_utc: OffsetDateTime,
        causation_id: Option<EventId>,
        payload: ExecutionPayload,
    ) -> Result<Self, ExecutionError> {
        let event = Self {
            schema_version: EVENT_SCHEMA_VERSION,
            event_id,
            run_id,
            sequence,
            timestamp_utc,
            correlation_id: CorrelationId::for_run(run_id),
            causation_id,
            payload,
            payload_digest: digest(payload)?,
        };
        event.validate()?;
        Ok(event)
    }

    pub fn validate(&self) -> Result<(), ExecutionError> {
        if self.schema_version != EVENT_SCHEMA_VERSION {
            return Err(ExecutionError::UnsupportedSchema(self.schema_version));
        }
        let valid_id = |id: uuid::Uuid| {
            id.get_variant() == uuid::Variant::RFC4122 && id.get_version_num() == 4
        };
        if !valid_id(self.event_id.as_uuid())
            || !valid_id(self.run_id.as_uuid())
            || self.causation_id.is_some_and(|id| !valid_id(id.as_uuid()))
        {
            return Err(ExecutionError::Identity);
        }
        if self.timestamp_utc.offset() != UtcOffset::UTC {
            return Err(EventError::NonUtcTimestamp {
                event_id: self.event_id,
            }
            .into());
        }
        if self.correlation_id != CorrelationId::for_run(self.run_id) {
            return Err(EventError::CorrelationMismatch.into());
        }
        if self.payload_digest != digest(self.payload)? {
            return Err(EventError::InvalidDigest {
                event_id: self.event_id,
            }
            .into());
        }
        match self.payload {
            ExecutionPayload::CheckpointSaved { checkpoint_id, .. }
            | ExecutionPayload::WorkerCheckpointSaved { checkpoint_id, .. }
                if !valid_id(checkpoint_id.as_uuid()) =>
            {
                return Err(ExecutionError::Identity);
            }
            ExecutionPayload::ActionProposed {
                input, fingerprint, ..
            } if fingerprint != input.fingerprint() => return Err(ExecutionError::Identity),
            ExecutionPayload::ActionStarted { attempt, .. } if !valid_id(attempt.as_uuid()) => {
                return Err(ExecutionError::Identity);
            }
            ExecutionPayload::ActionProposed {
                task_id, action_id, ..
            }
            | ExecutionPayload::TaskQueued { task_id, action_id }
                if !valid_id(task_id.as_uuid()) || !valid_id(action_id.as_uuid()) =>
            {
                return Err(ExecutionError::Identity);
            }
            ExecutionPayload::RunTaskClaimed { task_id, lease }
            | ExecutionPayload::TaskClaimed { task_id, lease } => {
                if !valid_id(task_id.as_uuid())
                    || !valid_id(lease.worker_id.as_uuid())
                    || !valid_id(lease.lease_token.as_uuid())
                {
                    return Err(ExecutionError::Identity);
                }
                if lease.fencing_token == 0
                    || lease.expires_at.offset() != UtcOffset::UTC
                    || self.timestamp_utc.checked_add(LEASE_DURATION) != Some(lease.expires_at)
                {
                    return Err(ExecutionError::Transition);
                }
            }
            _ => {}
        }
        if let ExecutionPayload::RunCreated {
            root_run_id,
            parent_run_id,
            workflow_id,
        } = self.payload
        {
            if !valid_id(workflow_id.as_uuid())
                || !valid_id(root_run_id.as_uuid())
                || parent_run_id.is_some_and(|id| !valid_id(id.as_uuid()))
            {
                return Err(ExecutionError::Identity);
            }
            if parent_run_id.is_none() != (root_run_id == self.run_id)
                || parent_run_id == Some(self.run_id)
            {
                return Err(ExecutionError::Lineage);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionState {
    Created,
    Running,
    Cancelling,
    Suspended,
    Completed,
    Failed,
    Cancelled,
}

impl ExecutionState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CancellationState {
    None,
    Requested,
    Acknowledged,
    Superseded,
}

/// A validated v2 prefix. The store must additionally verify parent ownership,
/// exclusive dispatch and reconciliation authority inside the write transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExecutionProjection {
    workflow_id: WorkflowId,
    run_id: RunId,
    root_run_id: RunId,
    parent_run_id: Option<RunId>,
    state: ExecutionState,
    cancellation: CancellationState,
    seen: BTreeSet<EventId>,
    tasks: BTreeMap<TaskId, Task>,
    actions: BTreeMap<TaskId, ActionRecord>,
    attempts: BTreeSet<AttemptId>,
    fences: BTreeMap<TaskId, u64>,
    retry_config: Option<RetryConfig>,
    remaining_retries: u32,
    checkpoints: BTreeSet<crate::CheckpointId>,
    last_event_id: EventId,
    max_events: usize,
}

impl ExecutionProjection {
    pub fn start(event: &ExecutionEvent, max_events: usize) -> Result<Self, ExecutionError> {
        event.validate()?;
        if max_events == 0 {
            return Err(ExecutionError::Limit);
        }
        if event.sequence != 1 {
            return Err(EventError::Sequence {
                expected: 1,
                actual: event.sequence,
            }
            .into());
        }
        if event.causation_id.is_some() {
            return Err(ExecutionError::Causation);
        }
        let ExecutionPayload::RunCreated {
            workflow_id,
            root_run_id,
            parent_run_id,
        } = event.payload
        else {
            return Err(ExecutionError::Transition);
        };
        Ok(Self {
            workflow_id,
            run_id: event.run_id,
            root_run_id,
            parent_run_id,
            state: ExecutionState::Created,
            cancellation: CancellationState::None,
            seen: BTreeSet::from([event.event_id]),
            tasks: BTreeMap::new(),
            actions: BTreeMap::new(),
            attempts: BTreeSet::new(),
            fences: BTreeMap::new(),
            retry_config: None,
            remaining_retries: 0,
            checkpoints: BTreeSet::new(),
            last_event_id: event.event_id,
            max_events,
        })
    }

    pub fn tasks(&self) -> impl ExactSizeIterator<Item = &Task> {
        self.tasks.values()
    }
    pub fn task(&self, id: TaskId) -> Option<Task> {
        self.tasks.get(&id).copied()
    }

    pub fn action(&self, id: TaskId) -> Option<ActionRecord> {
        self.actions.get(&id).copied()
    }
    pub fn retry_config(&self) -> Option<RetryConfig> {
        self.retry_config
    }
    pub fn remaining_retries(&self) -> u32 {
        self.remaining_retries
    }
    pub fn deadline_reached(&self, now: OffsetDateTime) -> bool {
        self.retry_config
            .and_then(|c| c.deadline_utc)
            .is_some_and(|d| now >= d)
    }

    /// Recompute the decision for the exact in-flight attempt. The replay path
    /// checks the recorded decision against these same inputs.
    pub fn failure_decision(
        &self,
        task_id: TaskId,
        now: OffsetDateTime,
        report: FailureReport,
    ) -> Result<Decision, ExecutionError> {
        let record = self.action(task_id).ok_or(ExecutionError::Transition)?;
        if self.task(task_id).map(|t| t.state) != Some(TaskState::InFlight(report.lease))
            || record.latest != Some(report.attempt)
            || report.lease.expires_at.offset() != UtcOffset::UTC
        {
            return Err(ExecutionError::Transition);
        }
        let failure = match report.cause {
            RetryCause::Failed(f) if self.owns(task_id, report.lease, now) => f,
            RetryCause::Interrupted
                if self.state == ExecutionState::Running
                    && !record.input.non_idempotent
                    && now >= report.lease.expires_at =>
            {
                Failure::Retryable {
                    retry_after_ms: None,
                }
            }
            _ => return Err(ExecutionError::Transition),
        };
        if self.state == ExecutionState::Cancelling {
            use crate::retry::StopReason;
            return Ok(Decision::Stop(match failure {
                Failure::Permanent => StopReason::Permanent,
                Failure::Retryable { .. } => StopReason::CancellationRequested,
            }));
        }
        let policy = self.retry_config.map(|c| c.policy).unwrap_or_default();
        Ok(policy.decide(
            failure,
            record.attempts,
            self.remaining_retries,
            now,
            self.retry_config.and_then(|c| c.deadline_utc),
            report.sample,
        )?)
    }

    pub fn awaiting_reconciliation(&self) -> bool {
        self.tasks().any(|t| t.state == TaskState::Ambiguous)
    }

    pub fn settlement(&self) -> Option<ExecutionPayload> {
        if self.tasks.is_empty()
            || !self.tasks().all(|t| {
                matches!(
                    t.state,
                    TaskState::Completed | TaskState::Failed | TaskState::Cancelled
                )
            })
        {
            return None;
        }
        Some(if self.tasks().any(|t| t.state == TaskState::Failed) {
            ExecutionPayload::RunFailed {}
        } else if self.tasks().any(|t| t.state == TaskState::Cancelled) {
            ExecutionPayload::RunCancelled {}
        } else {
            ExecutionPayload::RunCompleted {}
        })
    }
    pub fn next_fence(&self, task_id: TaskId) -> Result<u64, ExecutionError> {
        self.fences
            .get(&task_id)
            .copied()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(ExecutionError::Limit)
    }

    /// Recheck the authoritative credential, including its current expiry.
    pub fn owns(&self, task_id: TaskId, lease: Lease, now: OffsetDateTime) -> bool {
        lease.expires_at.offset() == UtcOffset::UTC
            && now < lease.expires_at
            && self.task(task_id).is_some_and(
                |t| matches!(t.state,TaskState::Leased(l)|TaskState::InFlight(l) if l==lease),
            )
    }

    pub fn workflow_id(&self) -> WorkflowId {
        self.workflow_id
    }
    pub fn run_id(&self) -> RunId {
        self.run_id
    }
    pub fn root_run_id(&self) -> RunId {
        self.root_run_id
    }
    pub fn parent_run_id(&self) -> Option<RunId> {
        self.parent_run_id
    }
    pub fn state(&self) -> ExecutionState {
        self.state
    }
    pub fn last_event_id(&self) -> EventId {
        self.last_event_id
    }
    pub fn event_count(&self) -> usize {
        self.seen.len()
    }
    pub fn cancellation(&self) -> CancellationState {
        self.cancellation
    }

    /// Run-level events form a linear chain. Rejected events leave no changes.
    pub fn apply(&mut self, event: &ExecutionEvent) -> Result<(), ExecutionError> {
        event.validate()?;
        if self.seen.len() >= self.max_events {
            return Err(ExecutionError::Limit);
        }
        if event.run_id != self.run_id {
            return Err(EventError::RunMismatch {
                expected: self.run_id,
                actual: event.run_id,
            }
            .into());
        }
        let expected = (self.seen.len() as u64)
            .checked_add(1)
            .ok_or(EventError::SequenceOverflow)?;
        if event.sequence != expected {
            return Err(EventError::Sequence {
                expected,
                actual: event.sequence,
            }
            .into());
        }
        if self.seen.contains(&event.event_id) {
            return Err(EventError::DuplicateEvent(event.event_id).into());
        }
        if event.causation_id != Some(self.last_event_id) {
            return Err(ExecutionError::Causation);
        }

        use ExecutionPayload::*;
        use ExecutionState::*;
        if !self.tasks.is_empty()
            && matches!(
                event.payload,
                RunCompleted {}
                    | RunFailed {}
                    | RunCancelled {}
                    | RunSuspended {}
                    | RunReconciled {}
            )
            && self.settlement() != Some(event.payload)
        {
            return Err(ExecutionError::Transition);
        }
        if let WorkerCheckpointSaved { task_id, lease, .. } = event.payload
            && !self.owns(task_id, lease, event.timestamp_utc)
        {
            return Err(ExecutionError::Transition);
        }
        let overdue = self.deadline_reached(event.timestamp_utc);
        if overdue
            && matches!(
                event.payload,
                RunTaskClaimed { .. }
                    | TaskClaimed { .. }
                    | ActionStarted { .. }
                    | LeaseExpired { .. }
                    | RetryDue { .. }
            )
        {
            return Err(ExecutionError::Transition);
        }
        let next = match (self.state, event.payload) {
            (
                Running | Cancelling,
                OutcomeUnknown {
                    task_id,
                    lease,
                    attempt,
                },
            ) => {
                let action = self.action(task_id).ok_or(ExecutionError::Transition)?;
                let t = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                if t.state != TaskState::InFlight(lease)
                    || !action.input.non_idempotent
                    || action.latest != Some(attempt)
                    || event.timestamp_utc < lease.expires_at
                {
                    return Err(ExecutionError::Transition);
                }
                t.state = TaskState::Ambiguous;
                self.state
            }
            (
                Running | Cancelling,
                Reconciled {
                    task_id,
                    attempt,
                    resolution,
                },
            ) => {
                use crate::action::Resolution;
                let action = self
                    .actions
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                let t = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                if t.state != TaskState::Ambiguous || action.latest != Some(attempt) {
                    return Err(ExecutionError::Transition);
                }
                t.state = match resolution {
                    Resolution::Completed => {
                        action.completion = Some(event.event_id);
                        TaskState::Completed
                    }
                    Resolution::Failed => TaskState::Failed,
                    Resolution::Retry => {
                        if self.state == Cancelling
                            || overdue
                            || self
                                .retry_config
                                .is_none_or(|c| action.attempts >= c.policy.max_attempts)
                        {
                            return Err(ExecutionError::Transition);
                        }
                        self.remaining_retries = self
                            .remaining_retries
                            .checked_sub(1)
                            .ok_or(ExecutionError::Transition)?;
                        TaskState::Queued
                    }
                };
                self.state
            }
            (
                Running,
                RetryConfigured {
                    config,
                    remaining_retries,
                },
            ) if event.sequence == 3
                && remaining_retries <= config.max_total_retries
                && (self.parent_run_id.is_some()
                    || remaining_retries == config.max_total_retries) =>
            {
                config.validate()?;
                self.retry_config = Some(config);
                self.remaining_retries = remaining_retries;
                Running
            }
            (
                Running | Cancelling,
                RetryDecided {
                    task_id,
                    report,
                    decision,
                },
            ) => {
                if self.failure_decision(task_id, event.timestamp_utc, report)? != decision {
                    return Err(ExecutionError::Transition);
                }
                let task = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                task.state = match decision {
                    Decision::RetryAt(at) if at.offset() == UtcOffset::UTC => {
                        self.remaining_retries = self
                            .remaining_retries
                            .checked_sub(1)
                            .ok_or(ExecutionError::Transition)?;
                        TaskState::WaitingRetry(at)
                    }
                    Decision::Stop(_) => TaskState::Failed,
                    _ => return Err(ExecutionError::Transition),
                };
                self.state
            }
            (Running, RetryDue { task_id }) => {
                let task = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                if !matches!(task.state, TaskState::WaitingRetry(at) if event.timestamp_utc >= at) {
                    return Err(ExecutionError::Transition);
                }
                task.state = TaskState::Queued;
                Running
            }
            (Running, DeadlineExceeded { task_id }) if overdue => {
                let task = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                if !matches!(
                    task.state,
                    TaskState::Queued | TaskState::Leased(_) | TaskState::WaitingRetry(_)
                ) {
                    return Err(ExecutionError::Transition);
                }
                task.state = TaskState::Failed;
                Running
            }
            (
                Running | Cancelling,
                WorkerCheckpointSaved {
                    checkpoint_id,
                    last_sequence,
                    snapshot_digest,
                    ..
                }
                | CheckpointSaved {
                    checkpoint_id,
                    last_sequence,
                    snapshot_digest,
                },
            ) => {
                if last_sequence != self.event_count() as u64
                    || self.snapshot(checkpoint_id).digest()? != snapshot_digest
                    || !self.checkpoints.insert(checkpoint_id)
                {
                    return Err(ExecutionError::InvalidCheckpoint);
                }
                self.state
            }
            (
                Running,
                ActionProposed {
                    task_id, action_id, ..
                }
                | TaskQueued { task_id, action_id },
            ) if self.tasks.len() < crate::checkpoint::MAX_RUN_STEPS
                && !self.tasks.contains_key(&task_id)
                && !self.tasks.values().any(|t| t.action_id == action_id) =>
            {
                let input = match event.payload {
                    ActionProposed { input, .. } => input,
                    _ => MockAction::default(),
                };
                self.actions.insert(
                    task_id,
                    ActionRecord {
                        input,
                        ..Default::default()
                    },
                );
                self.tasks.insert(
                    task_id,
                    Task {
                        workflow_id: self.workflow_id,
                        run_id: self.run_id,
                        task_id,
                        action_id,
                        state: TaskState::Queued,
                    },
                );
                Running
            }
            (
                Running,
                ActionStarted {
                    task_id,
                    lease,
                    attempt,
                },
            ) if self.owns(task_id, lease, event.timestamp_utc) => {
                let t = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                let a = self
                    .actions
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                let count = a.attempts.checked_add(1).ok_or(ExecutionError::Limit)?;
                if t.state != TaskState::Leased(lease)
                    || count
                        > self
                            .retry_config
                            .map_or(1, |config| config.policy.max_attempts)
                    || !self.attempts.insert(attempt)
                {
                    return Err(ExecutionError::Transition);
                }
                a.latest = Some(attempt);
                a.attempts = count;
                t.state = TaskState::InFlight(lease);
                Running
            }
            (
                Running | Cancelling,
                ActionFinished {
                    task_id,
                    lease,
                    attempt,
                    outcome,
                },
            ) if self.owns(task_id, lease, event.timestamp_utc) => {
                let t = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                let a = self
                    .actions
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                if t.state != TaskState::InFlight(lease) || a.latest != Some(attempt) {
                    return Err(ExecutionError::Transition);
                }
                t.state = match outcome {
                    Outcome::Completed => {
                        a.completion = Some(event.event_id);
                        TaskState::Completed
                    }
                    Outcome::Failed => TaskState::Failed,
                    Outcome::Ambiguous => TaskState::Ambiguous,
                };
                self.state
            }
            (Running, RunTaskClaimed { task_id, lease } | TaskClaimed { task_id, lease }) => {
                let next = self.next_fence(task_id)?;
                let task = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                if task.state != TaskState::Queued || lease.fencing_token != next {
                    return Err(ExecutionError::Transition);
                }
                self.fences.insert(task_id, next);
                task.state = TaskState::Leased(lease);
                Running
            }
            (
                Running,
                LeaseRenewed {
                    task_id,
                    lease,
                    expires_at,
                },
            ) if self.owns(task_id, lease, event.timestamp_utc)
                && expires_at.offset() == UtcOffset::UTC
                && event.timestamp_utc.checked_add(LEASE_DURATION) == Some(expires_at)
                && expires_at > lease.expires_at =>
            {
                let task = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                let renewed = Lease {
                    expires_at,
                    ..lease
                };
                task.state = if matches!(task.state, TaskState::InFlight(_)) {
                    TaskState::InFlight(renewed)
                } else {
                    TaskState::Leased(renewed)
                };
                Running
            }
            (Running, LeaseExpired { task_id, lease })
                if lease.expires_at.offset() == UtcOffset::UTC
                    && event.timestamp_utc >= lease.expires_at =>
            {
                let task = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                if task.state != TaskState::Leased(lease) {
                    return Err(ExecutionError::Transition);
                }
                task.state = TaskState::Queued;
                Running
            }
            (Created, RunStarted {}) => Running,
            (Created | Cancelling | Suspended, RunCancelled {}) => Cancelled,
            (Running, CancellationRequested {}) => {
                for task in self.tasks.values_mut() {
                    if matches!(
                        task.state,
                        TaskState::Queued | TaskState::Leased(_) | TaskState::WaitingRetry(_)
                    ) {
                        task.state = TaskState::Cancelled;
                    }
                }
                Cancelling
            }
            (
                Cancelling,
                CancellationAcknowledged { task_id, lease }
                | CancellationExpired { task_id, lease },
            ) => {
                let expired = event.timestamp_utc >= lease.expires_at;
                if expired != matches!(event.payload, CancellationExpired { .. })
                    || (expired && self.action(task_id).is_none_or(|a| a.input.non_idempotent))
                {
                    return Err(ExecutionError::Transition);
                }
                let task = self
                    .tasks
                    .get_mut(&task_id)
                    .ok_or(ExecutionError::Transition)?;
                if task.state != TaskState::InFlight(lease) {
                    return Err(ExecutionError::Transition);
                }
                task.state = TaskState::Cancelled;
                Cancelling
            }
            (Suspended, CancellationRequested {})
                if self.cancellation == CancellationState::None =>
            {
                Suspended
            }
            (Running | Cancelling, RunSuspended {}) => Suspended,
            (Suspended, RunReconciled {}) if self.cancellation == CancellationState::None => {
                Running
            }
            (Running | Cancelling, RunCompleted {}) => Completed,
            (Running | Cancelling, RunFailed {}) => Failed,
            _ => return Err(ExecutionError::Transition),
        };
        self.cancellation = match event.payload {
            CancellationRequested {} => CancellationState::Requested,
            RunCancelled {} => CancellationState::Acknowledged,
            RunCompleted {} | RunFailed {} if self.cancellation == CancellationState::Requested => {
                CancellationState::Superseded
            }
            _ => self.cancellation,
        };
        self.seen.insert(event.event_id);
        self.last_event_id = event.event_id;
        self.state = next;
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
pub enum RecordedRun {
    V1(Box<crate::RunProjection>),
    V2(Box<ExecutionProjection>),
}

impl RecordedRun {
    /// Pure terminal replay of a bounded stream. Callers decoding untrusted
    /// input must also bound individual record sizes before decoding.
    pub fn replay(
        events: impl IntoIterator<Item = VersionedEvent>,
        max_events: usize,
    ) -> Result<Self, ExecutionError> {
        let mut events = events.into_iter();
        let first = events.next().ok_or(EventError::EmptyLog)?;
        if max_events == 0 {
            return Err(ExecutionError::Limit);
        }
        match first {
            VersionedEvent::V1(first) => {
                let mut run = crate::RunProjection::from_events([first])?;
                for event in events {
                    if run.event_count >= max_events as u64 {
                        return Err(ExecutionError::Limit);
                    }
                    let VersionedEvent::V1(event) = event else {
                        return Err(ExecutionError::MixedSchema);
                    };
                    run.apply(event)?;
                }
                use crate::RunState::*;
                if !matches!(run.state, Completed | Failed | Cancelled) {
                    return Err(ExecutionError::Incomplete);
                }
                Ok(Self::V1(Box::new(run)))
            }
            VersionedEvent::V2(first) => {
                let mut run = ExecutionProjection::start(&first, max_events)?;
                for event in events {
                    let VersionedEvent::V2(event) = event else {
                        return Err(ExecutionError::MixedSchema);
                    };
                    run.apply(&event)?;
                }
                if !run.state.is_terminal() {
                    return Err(ExecutionError::Incomplete);
                }
                Ok(Self::V2(Box::new(run)))
            }
        }
    }
}
