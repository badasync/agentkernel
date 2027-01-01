use thiserror::Error;

use crate::{EventId, EventType, RunId, RunState};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EventError {
    #[error("event log is empty")]
    EmptyLog,
    #[error("unsupported event schema version {found}; supported version is {supported}")]
    UnsupportedSchema { found: u16, supported: u16 },
    #[error("event {event_id} has an invalid payload digest")]
    InvalidDigest { event_id: EventId },
    #[error("event {event_id} has type {event_type} but a mismatched payload")]
    PayloadTypeMismatch {
        event_id: EventId,
        event_type: EventType,
    },
    #[error("event {event_id} timestamp is not UTC")]
    NonUtcTimestamp { event_id: EventId },
    #[error("expected sequence {expected}, found {actual}")]
    Sequence { expected: u64, actual: u64 },
    #[error("event sequence overflow")]
    SequenceOverflow,
    #[error("event belongs to run {actual}, expected {expected}")]
    RunMismatch { expected: RunId, actual: RunId },
    #[error("event has a different correlation ID from its run")]
    CorrelationMismatch,
    #[error("duplicate event ID {0}")]
    DuplicateEvent(EventId),
    #[error("{event_type} has invalid causation: expected {expected:?}, found {actual:?}")]
    InvalidCausation {
        event_type: EventType,
        expected: Option<EventId>,
        actual: Option<EventId>,
    },
    #[error("cannot apply {event_type} while run is {state}")]
    InvalidTransition {
        state: RunState,
        event_type: EventType,
    },
    #[error("{event_type} is invalid while another model or tool operation is pending")]
    PendingOperation { event_type: EventType },
    #[error("{event_type} tool or input does not match its proposal")]
    ToolMismatch { event_type: EventType },
    #[error("ModelResponded provider or model does not match its request")]
    ModelMismatch,
    #[error("checkpoint refers to invalid sequence {0}")]
    InvalidCheckpoint(u64),
    #[error("recorded model exchange is missing")]
    MissingModelExchange,
    #[error("recorded tool call is missing")]
    MissingToolCall,
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Retry(#[from] crate::retry::RetryError),
    #[error("worker lease expired or ownership changed")]
    StaleFencingToken,
    #[error("checkpoint {0} was not found")]
    CheckpointNotFound(crate::CheckpointId),
    #[error(transparent)]
    Execution(#[from] crate::execution::ExecutionError),
    #[error("durable task capacity exhausted")]
    QueueFull,
    #[error("task or execution identity conflict")]
    IdentityConflict,
    #[error(transparent)]
    InvalidEvent(#[from] EventError),
    #[error("run {0} was not found")]
    RunNotFound(RunId),
    #[error("cannot append an empty event batch")]
    EmptyAppend,
    #[error("cannot append through a read-only event store")]
    ReadOnly,
    #[error("event store is corrupt: {0}")]
    Corruption(String),
    #[error("unsupported store schema version {found}; supported version is {supported}")]
    UnsupportedStoreSchema { found: u64, supported: u64 },
    #[error("event store backend error: {0}")]
    Backend(String),
    #[error("event store path error: {0}")]
    Io(#[from] std::io::Error),
    #[error("event serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}
