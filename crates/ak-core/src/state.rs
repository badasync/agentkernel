use std::{collections::BTreeSet, fmt};

use serde::Serialize;
use serde_json::Value;
use time::OffsetDateTime;

use crate::{CorrelationId, EventEnvelope, EventError, EventId, EventPayload, EventType, RunId};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum RunState {
    #[default]
    Created,
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl fmt::Display for RunState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{self:?}")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelResponse {
    pub provider: String,
    pub model: String,
    pub response: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelExchange {
    pub request_event_id: EventId,
    pub provider: String,
    pub model: String,
    pub prompt: String,
    pub response: Option<ModelResponse>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum ToolCallState {
    Proposed,
    Started,
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ToolCall {
    pub proposed_event_id: EventId,
    pub started_event_id: Option<EventId>,
    pub tool: String,
    pub input: Value,
    pub state: ToolCallState,
    pub output: Option<Value>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RunProjection {
    pub run_id: Option<RunId>,
    pub correlation_id: Option<CorrelationId>,
    pub state: RunState,
    pub next_sequence: u64,
    pub event_count: u64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub started_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
    pub objective: Option<String>,
    pub outcome: Option<String>,
    pub error: Option<String>,
    pub cancellation_reason: Option<String>,
    pub model_exchanges: Vec<ModelExchange>,
    pub tool_calls: Vec<ToolCall>,
    pub checkpoints: Vec<String>,
    #[serde(skip)]
    seen_event_ids: BTreeSet<EventId>,
    #[serde(skip)]
    last_event_id: Option<EventId>,
    #[serde(skip)]
    pending_model: Option<EventId>,
    #[serde(skip)]
    pending_tool: Option<PendingTool>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PendingTool {
    proposed: EventId,
    started: Option<EventId>,
}

impl Default for RunProjection {
    fn default() -> Self {
        Self {
            run_id: None,
            correlation_id: None,
            state: RunState::Created,
            next_sequence: 1,
            event_count: 0,
            started_at: None,
            ended_at: None,
            objective: None,
            outcome: None,
            error: None,
            cancellation_reason: None,
            model_exchanges: Vec::new(),
            tool_calls: Vec::new(),
            checkpoints: Vec::new(),
            seen_event_ids: BTreeSet::new(),
            last_event_id: None,
            pending_model: None,
            pending_tool: None,
        }
    }
}

impl RunProjection {
    pub fn from_events(
        events: impl IntoIterator<Item = EventEnvelope>,
    ) -> Result<Self, EventError> {
        let mut projection = Self::default();
        let mut count = 0_u64;
        for event in events {
            projection.apply(event)?;
            count += 1;
        }
        if count == 0 {
            return Err(EventError::EmptyLog);
        }
        Ok(projection)
    }

    pub fn apply(&mut self, event: EventEnvelope) -> Result<(), EventError> {
        event.validate()?;
        if event.sequence != self.next_sequence {
            return Err(EventError::Sequence {
                expected: self.next_sequence,
                actual: event.sequence,
            });
        }
        if self.seen_event_ids.contains(&event.event_id) {
            return Err(EventError::DuplicateEvent(event.event_id));
        }

        match self.run_id {
            None => {
                if event.event_type != EventType::RunStarted {
                    return Err(EventError::InvalidTransition {
                        state: self.state,
                        event_type: event.event_type,
                    });
                }
                if event.causation_id.is_some() {
                    return Err(EventError::InvalidCausation {
                        event_type: event.event_type,
                        expected: None,
                        actual: event.causation_id,
                    });
                }
                if event.correlation_id != CorrelationId::for_run(event.run_id) {
                    return Err(EventError::CorrelationMismatch);
                }
            }
            Some(run_id) => {
                if event.run_id != run_id {
                    return Err(EventError::RunMismatch {
                        expected: run_id,
                        actual: event.run_id,
                    });
                }
                if Some(event.correlation_id) != self.correlation_id {
                    return Err(EventError::CorrelationMismatch);
                }
                if !event
                    .causation_id
                    .is_some_and(|id| self.seen_event_ids.contains(&id))
                {
                    return Err(EventError::InvalidCausation {
                        event_type: event.event_type,
                        expected: self.last_event_id,
                        actual: event.causation_id,
                    });
                }
            }
        }

        self.validate_transition(&event)?;
        let next_sequence = self
            .next_sequence
            .checked_add(1)
            .ok_or(EventError::SequenceOverflow)?;
        let event_count = self
            .event_count
            .checked_add(1)
            .ok_or(EventError::SequenceOverflow)?;
        self.apply_payload(&event);
        self.seen_event_ids.insert(event.event_id);
        self.last_event_id = Some(event.event_id);
        self.next_sequence = next_sequence;
        self.event_count = event_count;
        Ok(())
    }

    fn validate_transition(&self, event: &EventEnvelope) -> Result<(), EventError> {
        let event_type = event.event_type;
        if event_type == EventType::RunStarted {
            return if self.state == RunState::Created {
                Ok(())
            } else {
                Err(self.invalid_transition(event_type))
            };
        }
        if self.state != RunState::Running {
            return Err(self.invalid_transition(event_type));
        }

        match event_type {
            EventType::ModelRequested | EventType::ToolProposed => {
                self.require_quiescent(event_type)?;
            }
            EventType::ModelResponded => {
                self.expect_causation(event_type, self.pending_model, event.causation_id)?;
                let exchange = self
                    .model_exchanges
                    .last()
                    .filter(|exchange| Some(exchange.request_event_id) == self.pending_model)
                    .ok_or(EventError::MissingModelExchange)?;
                let EventPayload::ModelResponded {
                    provider, model, ..
                } = &event.payload
                else {
                    return Err(EventError::ModelMismatch);
                };
                if provider != &exchange.provider || model != &exchange.model {
                    return Err(EventError::ModelMismatch);
                }
            }
            EventType::ToolStarted => {
                let pending = self.pending_tool.filter(|tool| tool.started.is_none());
                self.expect_causation(
                    event_type,
                    pending.map(|tool| tool.proposed),
                    event.causation_id,
                )?;
                let call = self
                    .tool_calls
                    .last()
                    .filter(|call| {
                        Some(call.proposed_event_id) == pending.map(|tool| tool.proposed)
                    })
                    .ok_or(EventError::MissingToolCall)?;
                let EventPayload::ToolStarted { tool, input } = &event.payload else {
                    return Err(EventError::ToolMismatch { event_type });
                };
                if tool != &call.tool || input != &call.input {
                    return Err(EventError::ToolMismatch { event_type });
                }
            }
            EventType::ToolCompleted | EventType::ToolFailed => {
                let pending = self.pending_tool.and_then(|tool| tool.started);
                self.expect_causation(event_type, pending, event.causation_id)?;
                let proposed = self.pending_tool.map(|tool| tool.proposed);
                let call = self
                    .tool_calls
                    .last()
                    .filter(|call| Some(call.proposed_event_id) == proposed)
                    .ok_or(EventError::MissingToolCall)?;
                let tool = match &event.payload {
                    EventPayload::ToolCompleted { tool, .. }
                    | EventPayload::ToolFailed { tool, .. } => tool,
                    _ => return Err(EventError::ToolMismatch { event_type }),
                };
                if tool != &call.tool {
                    return Err(EventError::ToolMismatch { event_type });
                }
            }
            EventType::CheckpointSaved => {
                self.require_quiescent(event_type)?;
                let EventPayload::CheckpointSaved { last_sequence, .. } = &event.payload else {
                    return Err(EventError::PayloadTypeMismatch {
                        event_id: event.event_id,
                        event_type,
                    });
                };
                if *last_sequence == 0 || *last_sequence >= event.sequence {
                    return Err(EventError::InvalidCheckpoint(*last_sequence));
                }
            }
            EventType::RunCompleted => self.require_quiescent(event_type)?,
            EventType::RunFailed | EventType::RunCancelled => {}
            EventType::RunStarted => unreachable!(),
        }
        Ok(())
    }

    fn apply_payload(&mut self, event: &EventEnvelope) {
        match &event.payload {
            EventPayload::RunStarted { objective } => {
                self.run_id = Some(event.run_id);
                self.correlation_id = Some(event.correlation_id);
                self.state = RunState::Running;
                self.started_at = Some(event.timestamp_utc);
                self.objective = Some(objective.clone());
            }
            EventPayload::ModelRequested {
                provider,
                model,
                prompt,
            } => {
                self.pending_model = Some(event.event_id);
                self.model_exchanges.push(ModelExchange {
                    request_event_id: event.event_id,
                    provider: provider.clone(),
                    model: model.clone(),
                    prompt: prompt.clone(),
                    response: None,
                });
            }
            EventPayload::ModelResponded {
                provider,
                model,
                response,
            } => {
                if let Some(exchange) = self.model_exchanges.last_mut() {
                    exchange.response = Some(ModelResponse {
                        provider: provider.clone(),
                        model: model.clone(),
                        response: response.clone(),
                    });
                }
                self.pending_model = None;
            }
            EventPayload::ToolProposed { tool, input } => {
                self.pending_tool = Some(PendingTool {
                    proposed: event.event_id,
                    started: None,
                });
                self.tool_calls.push(ToolCall {
                    proposed_event_id: event.event_id,
                    started_event_id: None,
                    tool: tool.clone(),
                    input: input.clone(),
                    state: ToolCallState::Proposed,
                    output: None,
                    error: None,
                });
            }
            EventPayload::ToolStarted { .. } => {
                if let Some(pending) = self.pending_tool.as_mut() {
                    pending.started = Some(event.event_id);
                }
                if let Some(call) = self.tool_calls.last_mut() {
                    call.started_event_id = Some(event.event_id);
                    call.state = ToolCallState::Started;
                }
            }
            EventPayload::ToolCompleted { output, .. } => {
                if let Some(call) = self.tool_calls.last_mut() {
                    call.state = ToolCallState::Completed;
                    call.output = Some(output.clone());
                }
                self.pending_tool = None;
            }
            EventPayload::ToolFailed { error, .. } => {
                if let Some(call) = self.tool_calls.last_mut() {
                    call.state = ToolCallState::Failed;
                    call.error = Some(error.clone());
                }
                self.pending_tool = None;
            }
            EventPayload::CheckpointSaved { checkpoint_id, .. } => {
                self.checkpoints.push(checkpoint_id.clone());
            }
            EventPayload::RunCompleted { outcome } => {
                self.state = RunState::Completed;
                self.outcome = Some(outcome.clone());
                self.ended_at = Some(event.timestamp_utc);
            }
            EventPayload::RunFailed { error } => {
                self.state = RunState::Failed;
                self.error = Some(error.clone());
                self.ended_at = Some(event.timestamp_utc);
                self.pending_model = None;
                self.pending_tool = None;
            }
            EventPayload::RunCancelled { reason } => {
                self.state = RunState::Cancelled;
                self.cancellation_reason = Some(reason.clone());
                self.ended_at = Some(event.timestamp_utc);
                self.pending_model = None;
                self.pending_tool = None;
            }
        }
    }

    fn require_quiescent(&self, event_type: EventType) -> Result<(), EventError> {
        if self.pending_model.is_some() || self.pending_tool.is_some() {
            Err(EventError::PendingOperation { event_type })
        } else {
            Ok(())
        }
    }

    fn expect_causation(
        &self,
        event_type: EventType,
        expected: Option<EventId>,
        actual: Option<EventId>,
    ) -> Result<(), EventError> {
        if expected == actual && expected.is_some() {
            Ok(())
        } else {
            Err(EventError::InvalidCausation {
                event_type,
                expected,
                actual,
            })
        }
    }

    fn invalid_transition(&self, event_type: EventType) -> EventError {
        EventError::InvalidTransition {
            state: self.state,
            event_type,
        }
    }
}
