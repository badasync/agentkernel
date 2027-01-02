#![forbid(unsafe_code)]

pub mod action;
pub mod checkpoint;
mod error;
mod event;
pub mod execution;
mod id;
pub mod provider;
pub mod retry;
mod state;
mod store;

pub use error::{EventError, StoreError};
pub use event::{EVENT_SCHEMA_VERSION, EventEnvelope, EventPayload, EventType};
pub use execution::VersionedEvent;
pub use id::{
    ActionId, AttemptId, CheckpointId, CorrelationId, EventId, IdempotencyKey, LeaseToken, RunId,
    TaskId, WorkerId, WorkflowId,
};
pub use state::{ModelExchange, ModelResponse, RunProjection, RunState, ToolCall, ToolCallState};
pub use store::EventStore;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Event(#[from] EventError),
}
