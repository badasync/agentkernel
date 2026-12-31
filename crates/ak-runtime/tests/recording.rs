use ak_core::{
    CorrelationId, EventEnvelope, EventPayload, EventStore, RunId, RunState, StoreError,
};
use ak_runtime::{FlightRecorder, MockRun, REDACTION_MARKER, RuntimeError, SecretRedactor};
use ak_store::RedbEventStore;
use proptest::prelude::*;
use serde_json::json;
use tempfile::TempDir;
use time::OffsetDateTime;

#[tokio::test]
async fn recording_restart_export_and_replay_preserve_projection() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("events.redb");
    let script = MockRun::demo();
    let secret = script.secrets[0].clone();
    let recorded = {
        let store = RedbEventStore::open(&path).unwrap();
        FlightRecorder::new(store)
            .record_mock(script)
            .await
            .unwrap()
    };

    let store = RedbEventStore::open(&path).unwrap();
    let recorder = FlightRecorder::new(store);
    let run_id = recorded.run_id.unwrap();
    let inspected = recorder.inspect(run_id).unwrap();
    assert_eq!(inspected.events.len(), 8);
    assert_eq!(inspected.projection, recorded);
    assert_eq!(recorder.replay(run_id).unwrap(), recorded);
    assert_eq!(recorder.replay(run_id).unwrap(), recorded);
    assert_eq!(recorder.list().unwrap().len(), 1);

    let export = recorder.export_jsonl(run_id).unwrap();
    assert_eq!(export.lines().count(), 8);
    assert!(!export.contains(&secret));
    assert!(export.contains(REDACTION_MARKER));
    for (index, line) in export.lines().enumerate() {
        let event: EventEnvelope = serde_json::from_str(line).unwrap();
        assert_eq!(event.sequence, index as u64 + 1);
        event.validate().unwrap();
    }
    drop(recorder);
    let raw_database = std::fs::read(path).unwrap();
    assert!(
        !raw_database
            .windows(secret.len())
            .any(|window| window == secret.as_bytes())
    );
}

#[test]
fn redaction_is_recursive_literal_and_leftmost_longest() {
    let redactor = SecretRedactor::new(vec![
        "short".to_owned(),
        "short-long".to_owned(),
        "κρυφό".to_owned(),
    ])
    .unwrap();
    assert_eq!(
        redactor.redact_text("short-long short κρυφό"),
        "[REDACTED] [REDACTED] [REDACTED]"
    );
    let mut value = json!({
        "authorization": "Bearer short-long",
        "nested": ["short", {"unicode": "κρυφό"}]
    });
    redactor.redact_value(&mut value).unwrap();
    let text = value.to_string();
    assert!(!text.contains("short"));
    assert!(!text.contains("κρυφό"));
    assert!(SecretRedactor::new(vec![String::new()]).is_err());

    let mut keyed = json!({"short-long": "value", "nested": {"κρυφό": true}});
    redactor.redact_value(&mut keyed).unwrap();
    assert!(!keyed.to_string().contains("short-long"));
    assert!(!keyed.to_string().contains("κρυφό"));

    let mut collision = json!({"short": 1, "[REDACTED]": 2});
    assert!(matches!(
        redactor.redact_value(&mut collision),
        Err(RuntimeError::RedactionCollision(_))
    ));
}

#[tokio::test]
async fn replay_rejects_valid_but_incomplete_history() {
    let directory = TempDir::new().unwrap();
    let store = RedbEventStore::open(directory.path().join("events.redb")).unwrap();
    let run_id = RunId::new();
    let started = EventEnvelope::new(
        run_id,
        1,
        OffsetDateTime::UNIX_EPOCH,
        CorrelationId::for_run(run_id),
        None,
        EventPayload::RunStarted {
            objective: "incomplete".to_owned(),
        },
    );
    store.append(1, &[started]).unwrap();
    let recorder = FlightRecorder::new(store);
    assert!(matches!(
        recorder.replay(run_id),
        Err(RuntimeError::IncompleteRun(id)) if id == run_id
    ));
    assert_eq!(
        recorder.inspect(run_id).unwrap().projection.state,
        RunState::Running
    );
}

#[test]
fn replay_uses_only_the_supplied_recorded_events() {
    let run_id = RunId::new();
    let started = EventEnvelope::new(
        run_id,
        1,
        OffsetDateTime::UNIX_EPOCH,
        CorrelationId::for_run(run_id),
        None,
        EventPayload::RunStarted {
            objective: "pure replay".to_owned(),
        },
    );
    let completed = EventEnvelope::new(
        run_id,
        2,
        OffsetDateTime::UNIX_EPOCH,
        CorrelationId::for_run(run_id),
        Some(started.event_id),
        EventPayload::RunCompleted {
            outcome: "recorded outcome".to_owned(),
        },
    );
    let events = [started, completed];
    let first = ak_runtime::replay_events(run_id, &events).unwrap();
    let second = ak_runtime::replay_events(run_id, &events).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.outcome.as_deref(), Some("recorded outcome"));
    assert!(matches!(
        ak_runtime::replay_events(RunId::new(), &events),
        Err(RuntimeError::Event(ak_core::EventError::RunMismatch { .. }))
    ));
}

proptest! {
    #[test]
    fn arbitrary_registered_secrets_are_removed(
        secret in "[a-z0-9]{4,12}[0-9]{4}",
        prefix in "[a-z ]{0,20}",
        suffix in "[a-z ]{0,20}"
    ) {
        let redactor = SecretRedactor::new(vec![secret.clone()]).unwrap();
        let output = redactor.redact_text(&format!("{prefix}{secret}{suffix}{secret}"));
        prop_assert!(!output.contains(&secret));
        prop_assert_eq!(output.matches(REDACTION_MARKER).count(), 2);
    }
}

#[test]
fn store_errors_remain_typed() {
    let error = RuntimeError::from(StoreError::RunNotFound(RunId::new()));
    assert!(matches!(
        error,
        RuntimeError::Store(StoreError::RunNotFound(_))
    ));
}

#[test]
fn redaction_preserves_schema_tags_merges_overlaps_and_keeps_object_on_collision() {
    let redactor = SecretRedactor::new(vec![
        "kind".to_owned(),
        "Run".to_owned(),
        "tool".to_owned(),
        "prefix_mid".to_owned(),
        "mid_secret_suffix".to_owned(),
    ])
    .unwrap();
    let payload = EventPayload::RunStarted {
        objective: "kind Run tool prefix_mid_secret_suffix".to_owned(),
    };
    let redacted = redactor.redact_payload(&payload).unwrap();
    assert_eq!(
        redacted,
        EventPayload::RunStarted {
            objective: "[REDACTED] [REDACTED] [REDACTED] [REDACTED]".to_owned(),
        }
    );

    let collision_redactor = SecretRedactor::new(vec!["secret".to_owned()]).unwrap();
    let mut obj = json!({"secret": 1, "[REDACTED]": 2});
    let before = obj.clone();
    assert!(matches!(
        collision_redactor.redact_value(&mut obj),
        Err(RuntimeError::RedactionCollision(_))
    ));
    assert_eq!(obj, before);
}

#[tokio::test]
async fn mid_run_redaction_collision_leaves_no_partial_run() {
    let directory = TempDir::new().unwrap();
    let store = RedbEventStore::open(directory.path().join("events.redb")).unwrap();
    let script = MockRun {
        objective: "atomic mock".to_owned(),
        prompt: "ok".to_owned(),
        model_response: "ok".to_owned(),
        tool_input: json!({"ok": true}),
        tool_output: json!({"secret": 1, "[REDACTED]": 2}),
        outcome: "done".to_owned(),
        secrets: vec!["secret".to_owned()],
    };
    let recorder = FlightRecorder::new(store);
    assert!(matches!(
        recorder.record_mock(script).await,
        Err(RuntimeError::RedactionCollision(_))
    ));
    assert!(recorder.list().unwrap().is_empty());
}
