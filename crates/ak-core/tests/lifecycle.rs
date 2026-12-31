use ak_core::{
    CorrelationId, EVENT_SCHEMA_VERSION, EventEnvelope, EventError, EventId, EventPayload,
    EventType, RunId, RunProjection, RunState, ToolCallState,
};
use proptest::prelude::*;
use serde_json::json;
use time::OffsetDateTime;

fn event(
    run_id: RunId,
    sequence: u64,
    causation_id: Option<EventId>,
    payload: EventPayload,
) -> EventEnvelope {
    EventEnvelope::new(
        run_id,
        sequence,
        OffsetDateTime::UNIX_EPOCH,
        CorrelationId::for_run(run_id),
        causation_id,
        payload,
    )
}

fn with_payload(event: &EventEnvelope, payload: EventPayload) -> EventEnvelope {
    let mut replacement = EventEnvelope::new(
        event.run_id,
        event.sequence,
        event.timestamp_utc,
        event.correlation_id,
        event.causation_id,
        payload,
    );
    replacement.event_id = event.event_id;
    replacement
}

fn successful_run() -> Vec<EventEnvelope> {
    let run_id = RunId::new();
    let mut events = Vec::new();
    let mut previous = None;
    let payloads = [
        EventPayload::RunStarted {
            objective: "test".to_owned(),
        },
        EventPayload::ModelRequested {
            provider: "mock".to_owned(),
            model: "mock-v1".to_owned(),
            prompt: "prompt".to_owned(),
        },
        EventPayload::ModelResponded {
            provider: "mock".to_owned(),
            model: "mock-v1".to_owned(),
            response: "response".to_owned(),
        },
        EventPayload::ToolProposed {
            tool: "mock.echo".to_owned(),
            input: json!({"message": "hello"}),
        },
        EventPayload::ToolStarted {
            tool: "mock.echo".to_owned(),
            input: json!({"message": "hello"}),
        },
        EventPayload::ToolCompleted {
            tool: "mock.echo".to_owned(),
            output: json!({"message": "hello"}),
        },
        EventPayload::CheckpointSaved {
            checkpoint_id: "checkpoint-1".to_owned(),
            last_sequence: 6,
        },
        EventPayload::RunCompleted {
            outcome: "done".to_owned(),
        },
    ];
    for (index, payload) in payloads.into_iter().enumerate() {
        let next = event(run_id, index as u64 + 1, previous, payload);
        previous = Some(next.event_id);
        events.push(next);
    }
    events
}

#[test]
fn envelope_round_trip_preserves_schema_and_digest() {
    let event = successful_run().remove(0);
    let json = serde_json::to_string(&event).unwrap();
    assert!(json.contains("\"timestamp_utc\":\"1970-01-01T00:00:00Z\""));
    let decoded: EventEnvelope = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, event);
    assert_eq!(decoded.schema_version, EVENT_SCHEMA_VERSION);
    decoded.validate().unwrap();
}

#[test]
fn successful_history_projects_recorded_results() {
    let projection = RunProjection::from_events(successful_run()).unwrap();
    assert_eq!(projection.state, RunState::Completed);
    assert_eq!(projection.event_count, 8);
    assert_eq!(projection.next_sequence, 9);
    assert_eq!(projection.model_exchanges.len(), 1);
    assert_eq!(
        projection.model_exchanges[0]
            .response
            .as_ref()
            .unwrap()
            .response,
        "response"
    );
    assert_eq!(projection.tool_calls[0].state, ToolCallState::Completed);
    assert_eq!(projection.checkpoints, ["checkpoint-1"]);
}

#[test]
fn payload_tampering_is_rejected() {
    let mut events = successful_run();
    events[2].payload = EventPayload::ModelResponded {
        provider: "mock".to_owned(),
        model: "mock-v1".to_owned(),
        response: "tampered".to_owned(),
    };
    assert!(matches!(
        RunProjection::from_events(events),
        Err(EventError::InvalidDigest { .. })
    ));
}

#[test]
fn schema_type_and_timestamp_validation_fail_closed() {
    let original = successful_run().remove(0);
    let mut event = original.clone();
    event.schema_version = 99;
    assert_eq!(
        event.validate(),
        Err(EventError::UnsupportedSchema {
            found: 99,
            supported: 1
        })
    );

    let mut event = original.clone();
    event.event_type = EventType::RunFailed;
    assert!(matches!(
        event.validate(),
        Err(EventError::PayloadTypeMismatch { .. })
    ));

    let mut event = original.clone();
    event.timestamp_utc =
        OffsetDateTime::UNIX_EPOCH.to_offset(time::UtcOffset::from_hms(2, 0, 0).unwrap());
    assert!(matches!(
        event.validate(),
        Err(EventError::NonUtcTimestamp { .. })
    ));

    let invalid_json = serde_json::to_string(&original).unwrap();
    assert!(invalid_json.contains("RunStarted"));
}

#[test]
fn first_event_and_terminal_transitions_are_enforced() {
    let run_id = RunId::new();
    let invalid_first = event(
        run_id,
        1,
        None,
        EventPayload::RunCompleted {
            outcome: "too early".to_owned(),
        },
    );
    assert!(matches!(
        RunProjection::from_events([invalid_first]),
        Err(EventError::InvalidTransition { .. })
    ));

    let mut events = successful_run();
    let run_id = events[0].run_id;
    let last = events.last().unwrap();
    let extra = event(
        run_id,
        9,
        Some(last.event_id),
        EventPayload::CheckpointSaved {
            checkpoint_id: "late".to_owned(),
            last_sequence: 8,
        },
    );
    events.push(extra);
    assert!(matches!(
        RunProjection::from_events(events),
        Err(EventError::InvalidTransition {
            state: RunState::Completed,
            ..
        })
    ));
}

#[test]
fn run_correlation_causation_and_duplicate_ids_are_enforced() {
    let mut events = successful_run();
    events[3].run_id = RunId::new();
    assert!(matches!(
        RunProjection::from_events(events),
        Err(EventError::RunMismatch { .. })
    ));

    let mut events = successful_run();
    events[3].correlation_id = CorrelationId::new();
    assert_eq!(
        RunProjection::from_events(events),
        Err(EventError::CorrelationMismatch)
    );

    let mut events = successful_run();
    events[3].causation_id = Some(EventId::new());
    assert!(matches!(
        RunProjection::from_events(events),
        Err(EventError::InvalidCausation { .. })
    ));

    let mut events = successful_run();
    events[3].event_id = events[0].event_id;
    assert!(matches!(
        RunProjection::from_events(events),
        Err(EventError::DuplicateEvent(_))
    ));
}

#[test]
fn operation_order_and_causation_are_enforced() {
    let mut events = successful_run();
    events[2].causation_id = Some(events[0].event_id);
    assert!(matches!(
        RunProjection::from_events(events),
        Err(EventError::InvalidCausation {
            event_type: EventType::ModelResponded,
            ..
        })
    ));

    let mut events = successful_run();
    events[5].causation_id = Some(events[3].event_id);
    assert!(matches!(
        RunProjection::from_events(events),
        Err(EventError::InvalidCausation {
            event_type: EventType::ToolCompleted,
            ..
        })
    ));

    let mut events = successful_run();
    let terminal = events.pop().unwrap();
    events.truncate(5);
    let mut terminal = terminal;
    terminal.sequence = 6;
    terminal.causation_id = Some(events[4].event_id);
    events.push(terminal);
    assert!(matches!(
        RunProjection::from_events(events),
        Err(EventError::PendingOperation {
            event_type: EventType::RunCompleted
        })
    ));
}

#[test]
fn failed_and_cancelled_histories_are_valid_terminal_projections() {
    let run_id = RunId::new();
    let started = event(
        run_id,
        1,
        None,
        EventPayload::RunStarted {
            objective: "failure test".to_owned(),
        },
    );
    let failed = event(
        run_id,
        2,
        Some(started.event_id),
        EventPayload::RunFailed {
            error: "recorded failure".to_owned(),
        },
    );
    let projection = RunProjection::from_events([started, failed]).unwrap();
    assert_eq!(projection.state, RunState::Failed);

    let run_id = RunId::new();
    let started = event(
        run_id,
        1,
        None,
        EventPayload::RunStarted {
            objective: "cancel test".to_owned(),
        },
    );
    let cancelled = event(
        run_id,
        2,
        Some(started.event_id),
        EventPayload::RunCancelled {
            reason: "recorded cancellation".to_owned(),
        },
    );
    let projection = RunProjection::from_events([started, cancelled]).unwrap();
    assert_eq!(projection.state, RunState::Cancelled);
}

#[test]
fn contradictory_tool_names_and_inputs_are_rejected() {
    let mut events = successful_run();
    events[4] = with_payload(
        &events[4],
        EventPayload::ToolStarted {
            tool: "different.tool".to_owned(),
            input: json!({"message": "different"}),
        },
    );
    assert!(matches!(
        RunProjection::from_events(events),
        Err(EventError::ToolMismatch {
            event_type: EventType::ToolStarted
        })
    ));

    let mut events = successful_run();
    events[5] = with_payload(
        &events[5],
        EventPayload::ToolCompleted {
            tool: "different.tool".to_owned(),
            output: json!({}),
        },
    );
    assert!(matches!(
        RunProjection::from_events(events),
        Err(EventError::ToolMismatch {
            event_type: EventType::ToolCompleted
        })
    ));
}

#[test]
fn projection_timestamps_are_rfc3339_strings() {
    let projection = RunProjection::from_events(successful_run()).unwrap();
    let value = serde_json::to_value(projection).unwrap();
    assert_eq!(value["started_at"], "1970-01-01T00:00:00Z");
    assert_eq!(value["ended_at"], "1970-01-01T00:00:00Z");
}

#[test]
fn model_responded_must_match_requested_provider_and_model() {
    let mut events = successful_run();
    events[2] = with_payload(
        &events[2],
        EventPayload::ModelResponded {
            provider: "other".to_owned(),
            model: "mock-v1".to_owned(),
            response: "response".to_owned(),
        },
    );
    assert_eq!(
        RunProjection::from_events(events),
        Err(EventError::ModelMismatch)
    );
}

#[test]
fn invalid_causation_reports_previous_sequence_event_id() {
    let mut events = successful_run();
    let expected_prev = events[2].event_id;
    events[3].causation_id = Some(EventId::new());
    match RunProjection::from_events(events) {
        Err(EventError::InvalidCausation { expected, .. }) => {
            assert_eq!(expected, Some(expected_prev));
        }
        other => panic!("expected InvalidCausation, got {other:?}"),
    }
}

#[test]
fn unknown_fields_in_stored_envelopes_are_rejected() {
    let mut value = serde_json::to_value(successful_run().remove(0)).unwrap();
    value["extra_field"] = json!("injected");
    assert!(serde_json::from_value::<EventEnvelope>(value).is_err());

    let mut value = serde_json::to_value(successful_run().remove(0)).unwrap();
    value["payload"]["extra_payload_field"] = json!(true);
    assert!(serde_json::from_value::<EventEnvelope>(value).is_err());
}

proptest! {
    #[test]
    fn sequence_gaps_are_rejected(gap in 3_u64..1_000) {
        let run_id = RunId::new();
        let started = event(run_id, 1, None, EventPayload::RunStarted {
            objective: "property".to_owned(),
        });
        let second = event(run_id, gap, Some(started.event_id), EventPayload::RunFailed {
            error: "gap".to_owned(),
        });
        prop_assert_eq!(
            RunProjection::from_events([started, second]),
            Err(EventError::Sequence { expected: 2, actual: gap })
        );
    }
}
