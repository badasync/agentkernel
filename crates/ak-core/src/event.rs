use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

use crate::{CorrelationId, EventError, EventId, RunId};

pub const EVENT_SCHEMA_VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum EventType {
    RunStarted,
    ModelRequested,
    ModelResponded,
    ToolProposed,
    ToolStarted,
    ToolCompleted,
    ToolFailed,
    CheckpointSaved,
    RunCompleted,
    RunFailed,
    RunCancelled,
}

impl fmt::Display for EventType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{self:?}")
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum EventPayload {
    RunStarted {
        objective: String,
    },
    ModelRequested {
        provider: String,
        model: String,
        prompt: String,
    },
    ModelResponded {
        provider: String,
        model: String,
        response: String,
    },
    ToolProposed {
        tool: String,
        input: Value,
    },
    ToolStarted {
        tool: String,
        input: Value,
    },
    ToolCompleted {
        tool: String,
        output: Value,
    },
    ToolFailed {
        tool: String,
        error: String,
    },
    CheckpointSaved {
        checkpoint_id: String,
        last_sequence: u64,
    },
    RunCompleted {
        outcome: String,
    },
    RunFailed {
        error: String,
    },
    RunCancelled {
        reason: String,
    },
}

impl EventPayload {
    #[must_use]
    pub const fn event_type(&self) -> EventType {
        match self {
            Self::RunStarted { .. } => EventType::RunStarted,
            Self::ModelRequested { .. } => EventType::ModelRequested,
            Self::ModelResponded { .. } => EventType::ModelResponded,
            Self::ToolProposed { .. } => EventType::ToolProposed,
            Self::ToolStarted { .. } => EventType::ToolStarted,
            Self::ToolCompleted { .. } => EventType::ToolCompleted,
            Self::ToolFailed { .. } => EventType::ToolFailed,
            Self::CheckpointSaved { .. } => EventType::CheckpointSaved,
            Self::RunCompleted { .. } => EventType::RunCompleted,
            Self::RunFailed { .. } => EventType::RunFailed,
            Self::RunCancelled { .. } => EventType::RunCancelled,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EventEnvelope {
    pub schema_version: u16,
    pub event_id: EventId,
    pub run_id: RunId,
    pub sequence: u64,
    #[serde(with = "time::serde::rfc3339")]
    pub timestamp_utc: OffsetDateTime,
    pub event_type: EventType,
    pub correlation_id: CorrelationId,
    pub causation_id: Option<EventId>,
    pub payload: EventPayload,
    pub payload_digest: String,
}

impl EventEnvelope {
    #[must_use]
    pub fn new(
        run_id: RunId,
        sequence: u64,
        timestamp_utc: OffsetDateTime,
        correlation_id: CorrelationId,
        causation_id: Option<EventId>,
        payload: EventPayload,
    ) -> Self {
        let event_type = payload.event_type();
        let payload_digest = digest_payload(&payload);
        Self {
            schema_version: EVENT_SCHEMA_VERSION,
            event_id: EventId::new(),
            run_id,
            sequence,
            timestamp_utc,
            event_type,
            correlation_id,
            causation_id,
            payload,
            payload_digest,
        }
    }

    pub fn validate(&self) -> Result<(), EventError> {
        if self.schema_version != EVENT_SCHEMA_VERSION {
            return Err(EventError::UnsupportedSchema {
                found: self.schema_version,
                supported: EVENT_SCHEMA_VERSION,
            });
        }
        if self.timestamp_utc.offset() != time::UtcOffset::UTC {
            return Err(EventError::NonUtcTimestamp {
                event_id: self.event_id,
            });
        }
        if self.event_type != self.payload.event_type() {
            return Err(EventError::PayloadTypeMismatch {
                event_id: self.event_id,
                event_type: self.event_type,
            });
        }
        let expected = digest_payload(&self.payload);
        if self.payload_digest != expected {
            return Err(EventError::InvalidDigest {
                event_id: self.event_id,
            });
        }
        Ok(())
    }
}

fn digest_payload(payload: &EventPayload) -> String {
    let bytes = serde_json::to_vec(payload).expect("serializing an event payload cannot fail");
    format!("sha256:{:x}", Sha256::digest(bytes))
}
