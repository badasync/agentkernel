//! A checkpoint describes the validated prefix immediately before its marker.
//! Only the reducer constructs a snapshot. No external cursor or task data is trusted.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    ActionId, CheckpointId, EventId, RunId, TaskId, WorkflowId,
    execution::{ExecutionError, ExecutionProjection, TaskState},
};

pub const MAX_RUN_STEPS: usize = 256;
pub const MAX_CHECKPOINT_BYTES: usize = 1 << 20;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionBudget {
    pub remaining_steps: u64,
    pub remaining_retries: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointSnapshot {
    pub checkpoint_schema_version: u16,
    pub checkpoint_id: CheckpointId,
    pub workflow_id: WorkflowId,
    pub run_id: RunId,
    pub last_committed_sequence: u64,
    pub cursor: EventId,
    pub completed_actions: BTreeMap<ActionId, EventId>,
    pub pending_actions: BTreeMap<ActionId, (TaskId, TaskState)>,
    pub remaining_budget: ExecutionBudget,
    pub retry_states: BTreeMap<ActionId, u32>,
}

impl ExecutionProjection {
    pub fn snapshot(&self, id: CheckpointId) -> CheckpointSnapshot {
        let pending_actions = self
            .tasks()
            .filter(|t| t.state != TaskState::Completed)
            .map(|task| (task.action_id, (task.task_id, task.state)))
            .collect();
        CheckpointSnapshot {
            checkpoint_schema_version: 1,
            checkpoint_id: id,
            workflow_id: self.workflow_id(),
            run_id: self.run_id(),
            last_committed_sequence: self.event_count() as u64,
            cursor: self.last_event_id(),
            completed_actions: self
                .tasks()
                .filter_map(|t| Some((t.action_id, self.action(t.task_id)?.completion?)))
                .collect(),
            pending_actions,
            remaining_budget: ExecutionBudget {
                remaining_steps: MAX_RUN_STEPS.saturating_sub(self.tasks().len()) as u64,
                remaining_retries: self.remaining_retries(),
            },
            retry_states: self
                .tasks()
                .filter_map(|t| {
                    self.retry_config()?;
                    let count = self.action(t.task_id)?.attempts;
                    (count != 0).then_some((t.action_id, count))
                })
                .collect(),
        }
    }
}

impl CheckpointSnapshot {
    /// The journal marker commits to these exact canonical bytes.
    pub fn encode(&self) -> Result<Vec<u8>, ExecutionError> {
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > MAX_CHECKPOINT_BYTES {
            return Err(ExecutionError::Limit);
        }
        Ok(bytes)
    }

    pub fn digest(&self) -> Result<[u8; 32], ExecutionError> {
        Ok(Sha256::digest(self.encode()?).into())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ExecutionError> {
        if bytes.len() > MAX_CHECKPOINT_BYTES {
            return Err(ExecutionError::Limit);
        }
        let value: Self = serde_json::from_slice(bytes)?;
        if value.checkpoint_schema_version != 1 || value.encode()? != bytes {
            return Err(ExecutionError::InvalidCheckpoint);
        }
        Ok(value)
    }
}
