use ak_core::{
    CorrelationId, EventId, IdempotencyKey, RunId, VersionedEvent, WorkflowId,
    execution::{
        ExecutionError, ExecutionEvent,
        ExecutionPayload::{self, *},
        ExecutionProjection, ExecutionState, RecordedRun,
    },
};
use time::OffsetDateTime;

const LEGACY: &str = include_str!("fixtures/legacy.jsonl.fixture");

fn history(tail: &[ExecutionPayload]) -> Vec<ExecutionEvent> {
    let run = RunId::new();
    let first = RunCreated {
        workflow_id: WorkflowId::new(),
        root_run_id: run,
        parent_run_id: None,
    };
    let mut cause = None;
    std::iter::once(first)
        .chain(tail.iter().copied())
        .enumerate()
        .map(|(index, payload)| {
            let id = EventId::new();
            let event = ExecutionEvent::new(
                id,
                run,
                index as u64 + 1,
                OffsetDateTime::UNIX_EPOCH,
                cause,
                payload,
            )
            .unwrap();
            cause = Some(id);
            event
        })
        .collect()
}

#[test]
fn frozen_v1_log_replays_without_rewriting() {
    let events: Vec<_> = LEGACY
        .lines()
        .map(|line| {
            let event = VersionedEvent::decode(line.as_bytes()).unwrap();
            assert_eq!(serde_json::to_string(&event).unwrap(), line);
            event
        })
        .collect();
    assert!(matches!(
        RecordedRun::replay(events.clone(), 1),
        Err(ExecutionError::Limit)
    ));
    let RecordedRun::V1(run) = RecordedRun::replay(events, 2).unwrap() else {
        panic!()
    };
    assert_eq!(run.outcome.as_deref(), Some("ok"));
}

#[test]
fn strict_decoding_rejects_unknown_duplicate_and_inconsistent_fields() {
    let first = LEGACY.lines().next().unwrap();
    for header in [
        r#""schema_version":0"#,
        r#""schema_version":2"#,
        r#""schema_version":3"#,
        r#""schema_version":1,"schema_version":1"#,
        r#""schema_version":1,"extra":1"#,
    ] {
        assert!(
            VersionedEvent::decode(first.replace(r#""schema_version":1"#, header).as_bytes())
                .is_err()
        );
    }
    assert!(VersionedEvent::decode(first.replace("legacy", "tampered").as_bytes()).is_err());
    let events = history(&[RunStarted {}]);
    let text = serde_json::to_string(&events[1]).unwrap();
    for invalid in [
        text.replace(r#""schema_version":2"#, r#""schema_version":1"#),
        text.replace(r#""kind":"RunStarted""#, r#""kind":"RunStarted","extra":1"#),
        text.replace("RunStarted", "RunFailed"),
        text.replace("RunStarted", "Unknown"),
        text.replace("00:00:00Z", "00:00:00+01:00"),
    ] {
        assert!(
            VersionedEvent::decode(invalid.as_bytes()).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn deterministic_terminal_replay_requires_one_schema() {
    let events = history(&[
        RunStarted {},
        RunSuspended {},
        RunReconciled {},
        RunCompleted {},
    ]);
    let records: Vec<_> = events
        .iter()
        .map(|event| {
            let bytes = serde_json::to_vec(event).unwrap();
            let decoded = VersionedEvent::decode(&bytes).unwrap();
            assert_eq!(decoded.run_id(), event.run_id);
            assert_eq!(decoded.event_id(), event.event_id);
            assert_eq!(decoded.sequence(), event.sequence);
            assert_eq!(serde_json::to_vec(&decoded).unwrap(), bytes);
            decoded
        })
        .collect();
    let run = RecordedRun::replay(records.clone(), 5).unwrap();
    assert_eq!(run, RecordedRun::replay(records.clone(), 5).unwrap());
    assert!(matches!(
        RecordedRun::replay(records[..4].iter().cloned(), 5),
        Err(ExecutionError::Incomplete)
    ));
    assert!(matches!(
        RecordedRun::replay(records.clone(), 4),
        Err(ExecutionError::Limit)
    ));
    let legacy = VersionedEvent::decode(LEGACY.lines().next().unwrap().as_bytes()).unwrap();
    for pair in [
        [legacy.clone(), records[0].clone()],
        [records[0].clone(), legacy],
    ] {
        assert!(matches!(
            RecordedRun::replay(pair, 2),
            Err(ExecutionError::MixedSchema)
        ));
    }
}

#[test]
fn rejected_operations_are_atomic() {
    let events = history(&[RunStarted {}, RunCompleted {}, RunFailed {}]);
    let mut run = ExecutionProjection::start(&events[0], 10).unwrap();
    let before = run.clone();
    for change in 0..6 {
        let mut bad = events[1].clone();
        match change {
            0 => bad.sequence = 3,
            1 => bad.causation_id = None,
            2 => bad.event_id = events[0].event_id,
            3 => bad.correlation_id = CorrelationId::new(),
            4 => {
                bad.run_id = RunId::new();
                bad.correlation_id = CorrelationId::for_run(bad.run_id);
            }
            _ => bad.schema_version = 1,
        }
        assert!(run.apply(&bad).is_err());
        assert_eq!(before, run);
    }
    run.apply(&events[1]).unwrap();
    run.apply(&events[2]).unwrap();
    assert!(matches!(
        run.apply(&events[3]),
        Err(ExecutionError::Transition)
    ));
    assert_eq!(run.event_count(), 3);
    assert_eq!(run.state(), ExecutionState::Completed);
}

#[test]
fn cancellation_cannot_resume_dispatch_or_overwrite_outcome() {
    for tail in [
        vec![RunCancelled {}],
        vec![RunStarted {}, CancellationRequested {}, RunCancelled {}],
        vec![RunStarted {}, CancellationRequested {}, RunCompleted {}],
        vec![RunStarted {}, CancellationRequested {}, RunFailed {}],
        vec![
            RunStarted {},
            RunSuspended {},
            CancellationRequested {},
            RunCancelled {},
        ],
    ] {
        RecordedRun::replay(history(&tail).into_iter().map(VersionedEvent::V2), 10).unwrap();
    }
    for tail in [
        vec![RunStarted {}, RunCancelled {}],
        vec![RunStarted {}, RunSuspended {}, RunStarted {}],
        vec![
            RunStarted {},
            CancellationRequested {},
            RunSuspended {},
            RunReconciled {},
        ],
        vec![RunCompleted {}],
    ] {
        assert!(matches!(
            RecordedRun::replay(history(&tail).into_iter().map(VersionedEvent::V2), 10),
            Err(ExecutionError::Transition)
        ));
    }
}

#[test]
fn continuation_has_distinct_identity_and_workflow_scoped_keys() {
    let workflow_id = WorkflowId::new();
    let root = RunId::new();
    let child = RunId::new();
    let create = |root_run_id, parent_run_id| {
        ExecutionEvent::new(
            EventId::new(),
            child,
            1,
            OffsetDateTime::UNIX_EPOCH,
            None,
            RunCreated {
                workflow_id,
                root_run_id,
                parent_run_id,
            },
        )
    };
    for event in [
        create(root, None),
        create(child, Some(root)),
        create(root, Some(child)),
    ] {
        assert!(matches!(event, Err(ExecutionError::Lineage)));
    }
    let run = ExecutionProjection::start(&create(root, Some(root)).unwrap(), 1).unwrap();
    assert_eq!(run.parent_run_id(), Some(root));
    assert_eq!(run.root_run_id(), root);
    assert_eq!(run.run_id(), child);
    let key = IdempotencyKey::new(workflow_id, b"step");
    assert_eq!(key, IdempotencyKey::new(run.workflow_id(), b"step"));
    assert_ne!(key, IdempotencyKey::new(WorkflowId::new(), b"step"));
}

#[test]
fn v2_rejects_non_v4_identifiers() {
    let mut event = history(&[]).remove(0);
    event.event_id = EventId::from_uuid(uuid::Uuid::nil());
    assert!(matches!(event.validate(), Err(ExecutionError::Identity)));
}

#[test]
fn cancellation_records_the_winning_terminal_event() {
    use ak_core::execution::CancellationState;
    for (event, expected) in [
        (RunCancelled {}, CancellationState::Acknowledged),
        (RunCompleted {}, CancellationState::Superseded),
        (RunFailed {}, CancellationState::Superseded),
    ] {
        let events = history(&[RunStarted {}, CancellationRequested {}, event]);
        let RecordedRun::V2(run) =
            RecordedRun::replay(events.into_iter().map(VersionedEvent::V2), 4).unwrap()
        else {
            panic!()
        };
        assert_eq!(run.cancellation(), expected);
    }
}

#[test]
fn task_reducer_rejects_skipped_and_repeated_claims_without_mutation() {
    use ak_core::{ActionId, LeaseToken, TaskId, WorkerId, execution::Lease};
    let task_id = TaskId::new();
    let queue = TaskQueued {
        task_id,
        action_id: ActionId::new(),
    };
    let lease = Lease {
        worker_id: WorkerId::new(),
        lease_token: LeaseToken::new(),
        fencing_token: 1,
        expires_at: OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(30),
    };
    let claim = TaskClaimed { task_id, lease };
    for tail in [
        vec![claim],
        vec![queue, queue],
        vec![
            queue,
            TaskClaimed {
                task_id,
                lease: Lease {
                    fencing_token: 2,
                    ..lease
                },
            },
        ],
        vec![queue, claim, claim],
        vec![queue, claim, RunCompleted {}],
    ] {
        let mut events = history(&[vec![RunStarted {}], tail].concat());
        let last = events.pop().unwrap();
        let mut run = ExecutionProjection::start(&events[0], 16).unwrap();
        for event in &events[1..] {
            run.apply(event).unwrap();
        }
        let before = run.clone();
        assert!(matches!(run.apply(&last), Err(ExecutionError::Transition)));
        assert_eq!(run, before);
    }
}

#[test]
fn checkpoint_marker_requires_the_actual_prefix_even_with_valid_envelope_digest() {
    let log = history(&[RunStarted {}]);
    let mut run = ExecutionProjection::start(&log[0], 20).unwrap();
    run.apply(&log[1]).unwrap();
    let checkpoint_id = ak_core::CheckpointId::new();
    let marker = |prefix: &ExecutionProjection, last_sequence, snapshot_digest| {
        ExecutionEvent::new(
            EventId::new(),
            prefix.run_id(),
            prefix.event_count() as u64 + 1,
            OffsetDateTime::UNIX_EPOCH,
            Some(prefix.last_event_id()),
            CheckpointSaved {
                checkpoint_id,
                last_sequence,
                snapshot_digest,
            },
        )
        .unwrap()
    };
    let before = run.clone();
    let digest = run.snapshot(checkpoint_id).digest().unwrap();
    for bad in [marker(&run, 3, digest), marker(&run, 2, [0; 32])] {
        assert!(run.apply(&bad).is_err());
        assert_eq!(run, before);
    }
    run.apply(&marker(&run, 2, digest)).unwrap();
    let repeated = marker(&run, 3, run.snapshot(checkpoint_id).digest().unwrap());
    assert!(run.apply(&repeated).is_err());
}
