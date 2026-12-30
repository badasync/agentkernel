#![forbid(unsafe_code)]

mod redaction;

use ak_core::{
    CorrelationId, EventEnvelope, EventError, EventId, EventPayload, EventStore, RunId,
    RunProjection, RunState, StoreError,
};
use serde::Serialize;
use serde_json::json;
use time::OffsetDateTime;
use tracing::info;

pub use redaction::{REDACTION_MARKER, SecretRedactor};

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Event(#[from] EventError),
    #[error("event serialization failed: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("secret values must not be empty")]
    EmptySecret,
    #[error("redacting JSON object keys would create a duplicate key {0:?}")]
    RedactionCollision(String),
    #[error("run {0} has no terminal event; inspect can read this valid prefix")]
    IncompleteRun(RunId),
}

#[derive(Clone, Debug)]
pub struct MockRun {
    pub objective: String,
    pub prompt: String,
    pub model_response: String,
    pub tool_input: serde_json::Value,
    pub tool_output: serde_json::Value,
    pub outcome: String,
    pub secrets: Vec<String>,
}

impl MockRun {
    #[must_use]
    pub fn demo() -> Self {
        let secret = format!("AK-DEMO-{}", uuid::Uuid::new_v4().simple());
        Self {
            objective: "Demonstrate a persistent, redacted Agent Kernel flight recording"
                .to_owned(),
            prompt: format!(
                "Local mock request. The registered canary is {secret}; acknowledge without external calls."
            ),
            model_response: format!("Mock response: acknowledged locally with canary {secret}."),
            tool_input: json!({
                "message": "in-memory mock echo",
                "nested": {
                    "canary": format!("Bearer {secret}"),
                    (secret.clone()): "secret used as an object key"
                }
            }),
            tool_output: json!({
                "echo": "in-memory mock echo",
                "canary": secret
            }),
            outcome: "Mock agent completed; no external model or tool was contacted".to_owned(),
            secrets: vec![secret],
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Inspection {
    pub projection: RunProjection,
    pub events: Vec<EventEnvelope>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunSummary {
    pub run_id: RunId,
    pub state: RunState,
    #[serde(with = "time::serde::rfc3339::option")]
    pub started_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
    pub event_count: u64,
    pub objective: Option<String>,
}

pub struct FlightRecorder<S> {
    store: S,
}

impl<S: EventStore> FlightRecorder<S> {
    #[must_use]
    pub const fn new(store: S) -> Self {
        Self { store }
    }

    pub async fn record_demo(&self) -> Result<RunProjection, RuntimeError> {
        self.record_mock(MockRun::demo()).await
    }

    pub async fn record_mock(&self, script: MockRun) -> Result<RunProjection, RuntimeError> {
        let redactor = SecretRedactor::new(script.secrets)?;
        let run_id = RunId::new();
        let correlation_id = CorrelationId::for_run(run_id);
        let mut projection = RunProjection::default();
        let mut previous = None;

        let started = self.append(
            run_id,
            correlation_id,
            &mut projection,
            previous,
            EventPayload::RunStarted {
                objective: script.objective,
            },
            &redactor,
        )?;
        previous = Some(started);

        let requested = self.append(
            run_id,
            correlation_id,
            &mut projection,
            previous,
            EventPayload::ModelRequested {
                provider: "mock".to_owned(),
                model: "mock-deterministic-v1".to_owned(),
                prompt: script.prompt,
            },
            &redactor,
        )?;
        previous = Some(requested);

        let responded = self.append(
            run_id,
            correlation_id,
            &mut projection,
            previous,
            EventPayload::ModelResponded {
                provider: "mock".to_owned(),
                model: "mock-deterministic-v1".to_owned(),
                response: script.model_response,
            },
            &redactor,
        )?;
        previous = Some(responded);

        let proposed = self.append(
            run_id,
            correlation_id,
            &mut projection,
            previous,
            EventPayload::ToolProposed {
                tool: "mock.echo".to_owned(),
                input: script.tool_input.clone(),
            },
            &redactor,
        )?;
        previous = Some(proposed);

        let tool_started = self.append(
            run_id,
            correlation_id,
            &mut projection,
            previous,
            EventPayload::ToolStarted {
                tool: "mock.echo".to_owned(),
                input: script.tool_input,
            },
            &redactor,
        )?;
        previous = Some(tool_started);

        let completed = self.append(
            run_id,
            correlation_id,
            &mut projection,
            previous,
            EventPayload::ToolCompleted {
                tool: "mock.echo".to_owned(),
                output: script.tool_output,
            },
            &redactor,
        )?;
        previous = Some(completed);

        let last_sequence = projection.next_sequence - 1;
        let checkpoint = self.append(
            run_id,
            correlation_id,
            &mut projection,
            previous,
            EventPayload::CheckpointSaved {
                checkpoint_id: uuid::Uuid::new_v4().to_string(),
                last_sequence,
            },
            &redactor,
        )?;
        previous = Some(checkpoint);

        self.append(
            run_id,
            correlation_id,
            &mut projection,
            previous,
            EventPayload::RunCompleted {
                outcome: script.outcome,
            },
            &redactor,
        )?;
        info!(%run_id, "recorded mock run");
        Ok(projection)
    }

    pub fn inspect(&self, run_id: RunId) -> Result<Inspection, RuntimeError> {
        let events = self.store.read(run_id)?;
        let projection = RunProjection::from_events(events.clone())?;
        Ok(Inspection { projection, events })
    }

    pub fn replay(&self, run_id: RunId) -> Result<RunProjection, RuntimeError> {
        let events = self.store.read(run_id)?;
        replay_events(run_id, &events)
    }

    pub fn list(&self) -> Result<Vec<RunSummary>, RuntimeError> {
        let mut summaries = Vec::new();
        for run_id in self.store.list_run_ids()? {
            let projection = self
                .store
                .read(run_id)
                .and_then(|events| RunProjection::from_events(events).map_err(StoreError::from))?;
            summaries.push(RunSummary {
                run_id,
                state: projection.state,
                started_at: projection.started_at,
                ended_at: projection.ended_at,
                event_count: projection.event_count,
                objective: projection.objective,
            });
        }
        summaries.sort_by(|left, right| {
            left.started_at
                .cmp(&right.started_at)
                .then_with(|| left.run_id.cmp(&right.run_id))
        });
        Ok(summaries)
    }

    pub fn export_jsonl(&self, run_id: RunId) -> Result<String, RuntimeError> {
        let inspection = self.inspect(run_id)?;
        let mut output = String::new();
        for event in inspection.events {
            output.push_str(&serde_json::to_string(&event)?);
            output.push('\n');
        }
        Ok(output)
    }

    fn append(
        &self,
        run_id: RunId,
        correlation_id: CorrelationId,
        projection: &mut RunProjection,
        causation_id: Option<EventId>,
        payload: EventPayload,
        redactor: &SecretRedactor,
    ) -> Result<EventId, RuntimeError> {
        let payload = redactor.redact_payload(&payload)?;
        let event = EventEnvelope::new(
            run_id,
            projection.next_sequence,
            OffsetDateTime::now_utc(),
            correlation_id,
            causation_id,
            payload,
        );
        let event_id = event.event_id;
        self.store
            .append(projection.next_sequence, std::slice::from_ref(&event))?;
        projection.apply(event)?;
        Ok(event_id)
    }
}

pub fn replay_events(
    run_id: RunId,
    events: &[EventEnvelope],
) -> Result<RunProjection, RuntimeError> {
    let projection = RunProjection::from_events(events.to_vec())?;
    if projection.run_id != Some(run_id) {
        return Err(EventError::RunMismatch {
            expected: run_id,
            actual: projection
                .run_id
                .expect("a non-empty projection has a run ID"),
        }
        .into());
    }
    if matches!(
        projection.state,
        RunState::Completed | RunState::Failed | RunState::Cancelled
    ) {
        Ok(projection)
    } else {
        Err(RuntimeError::IncompleteRun(run_id))
    }
}
