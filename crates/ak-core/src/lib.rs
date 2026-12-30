#![forbid(unsafe_code)]

mod error;
mod event;
mod id;
mod state;
mod store;

pub use error::{EventError, StoreError};
pub use event::{EVENT_SCHEMA_VERSION, EventEnvelope, EventPayload, EventType};
pub use id::{CorrelationId, EventId, RunId};
pub use state::{ModelExchange, ModelResponse, RunProjection, RunState, ToolCall, ToolCallState};
pub use store::EventStore;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Event(#[from] EventError),
}
