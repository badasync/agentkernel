use ak_core::{
    CorrelationId, EventEnvelope, EventError, EventId, EventPayload, EventStore, RunId, StoreError,
};
use ak_store::RedbEventStore;
use redb::{Database, ReadableTable, TableDefinition};
use tempfile::TempDir;
use time::OffsetDateTime;

const EVENTS: TableDefinition<&str, &str> = TableDefinition::new("events");
const EVENT_IDS: TableDefinition<&str, &str> = TableDefinition::new("event_ids");
const RUNS: TableDefinition<&str, &str> = TableDefinition::new("runs");
const METADATA: TableDefinition<&str, &str> = TableDefinition::new("metadata");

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

fn started(run_id: RunId) -> EventEnvelope {
    event(
        run_id,
        1,
        None,
        EventPayload::RunStarted {
            objective: "store test".to_owned(),
        },
    )
}

fn completed(run_id: RunId, started: &EventEnvelope) -> EventEnvelope {
    event(
        run_id,
        2,
        Some(started.event_id),
        EventPayload::RunCompleted {
            outcome: "done".to_owned(),
        },
    )
}

fn database_path(directory: &TempDir) -> std::path::PathBuf {
    directory.path().join("events.redb")
}

#[test]
fn committed_events_survive_restart() {
    let directory = TempDir::new().unwrap();
    let path = database_path(&directory);
    let run_id = RunId::new();
    let events = [started(run_id)];
    let second = completed(run_id, &events[0]);
    let events = vec![events[0].clone(), second];

    {
        let store = RedbEventStore::open(&path).unwrap();
        store.append(1, &events).unwrap();
        assert_eq!(store.read(run_id).unwrap(), events);
    }
    let store = RedbEventStore::open(&path).unwrap();
    assert_eq!(store.read(run_id).unwrap(), events);
    assert_eq!(store.list_run_ids().unwrap(), [run_id]);
}

#[test]
fn stale_append_and_invalid_batch_are_atomic() {
    let directory = TempDir::new().unwrap();
    let path = database_path(&directory);
    let store = RedbEventStore::open(&path).unwrap();
    let run_id = RunId::new();
    let first = started(run_id);
    store.append(1, std::slice::from_ref(&first)).unwrap();

    let second = completed(run_id, &first);
    assert!(matches!(
        store.append(1, &[second]),
        Err(StoreError::InvalidEvent(EventError::Sequence {
            expected: 2,
            actual: 1
        }))
    ));
    assert_eq!(store.read(run_id).unwrap(), [first]);

    let invalid_run = RunId::new();
    let start = started(invalid_run);
    let invalid_response = event(
        invalid_run,
        2,
        Some(start.event_id),
        EventPayload::ModelResponded {
            provider: "mock".to_owned(),
            model: "mock".to_owned(),
            response: "invalid".to_owned(),
        },
    );
    assert!(store.append(1, &[start, invalid_response]).is_err());
    assert!(matches!(
        store.read(invalid_run),
        Err(StoreError::RunNotFound(_))
    ));
}

#[test]
fn runs_are_isolated_and_event_ids_are_globally_unique() {
    let directory = TempDir::new().unwrap();
    let store = RedbEventStore::open(database_path(&directory)).unwrap();
    let first_run = RunId::new();
    let second_run = RunId::new();
    let first = started(first_run);
    let mut second = started(second_run);
    second.event_id = first.event_id;

    store.append(1, std::slice::from_ref(&first)).unwrap();
    assert!(matches!(
        store.append(1, &[second]),
        Err(StoreError::InvalidEvent(EventError::DuplicateEvent(_)))
    ));
    assert_eq!(store.read(first_run).unwrap(), [first]);
    assert!(matches!(
        store.read(second_run),
        Err(StoreError::RunNotFound(_))
    ));
}

#[test]
fn second_process_style_open_is_rejected() {
    let directory = TempDir::new().unwrap();
    let path = database_path(&directory);
    let store = RedbEventStore::open(&path).unwrap();
    let error = match RedbEventStore::open(&path) {
        Ok(_) => panic!("second database handle unexpectedly opened"),
        Err(error) => error,
    };
    assert!(matches!(error, StoreError::Backend(_)));
    drop(store);
    RedbEventStore::open(&path).unwrap();
}

#[test]
fn payload_corruption_and_sequence_gaps_fail_closed_on_reopen() {
    for corrupt_with_gap in [false, true] {
        let directory = TempDir::new().unwrap();
        let path = database_path(&directory);
        let run_id = RunId::new();
        let first = started(run_id);
        let second = completed(run_id, &first);
        {
            let store = RedbEventStore::open(&path).unwrap();
            store.append(1, &[first.clone(), second]).unwrap();
        }
        {
            let database = Database::create(&path).unwrap();
            let transaction = database.begin_write().unwrap();
            {
                let mut table = transaction.open_table(EVENTS).unwrap();
                if corrupt_with_gap {
                    table
                        .remove(format!("{run_id}:00000000000000000002").as_str())
                        .unwrap();
                } else {
                    let key = format!("{run_id}:00000000000000000001");
                    let mut event: EventEnvelope =
                        serde_json::from_str(table.get(key.as_str()).unwrap().unwrap().value())
                            .unwrap();
                    event.payload = EventPayload::RunStarted {
                        objective: "tampered".to_owned(),
                    };
                    let json = serde_json::to_string(&event).unwrap();
                    table.insert(key.as_str(), json.as_str()).unwrap();
                }
            }
            transaction.commit().unwrap();
        }
        assert!(
            RedbEventStore::open(&path).is_err(),
            "corruption case {corrupt_with_gap} was accepted"
        );
    }
}

#[test]
fn unknown_database_schema_is_rejected() {
    let directory = TempDir::new().unwrap();
    let path = database_path(&directory);
    drop(RedbEventStore::open(&path).unwrap());
    {
        let database = Database::create(&path).unwrap();
        let transaction = database.begin_write().unwrap();
        {
            let mut table = transaction.open_table(METADATA).unwrap();
            table.insert("store_schema_version", "99").unwrap();
        }
        transaction.commit().unwrap();
    }
    assert!(matches!(
        RedbEventStore::open(&path),
        Err(StoreError::UnsupportedStoreSchema {
            found: 99,
            supported: 1
        })
    ));
}

#[test]
fn orphaned_events_and_damaged_id_indexes_are_rejected() {
    for damage in 0..3 {
        let directory = TempDir::new().unwrap();
        let path = database_path(&directory);
        let run_id = RunId::new();
        let first = started(run_id);
        let second = completed(run_id, &first);
        {
            let store = RedbEventStore::open(&path).unwrap();
            store.append(1, &[first.clone(), second]).unwrap();
        }
        {
            let database = Database::create(&path).unwrap();
            let transaction = database.begin_write().unwrap();
            match damage {
                0 => {
                    transaction
                        .open_table(RUNS)
                        .unwrap()
                        .remove(run_id.to_string().as_str())
                        .unwrap();
                }
                1 => {
                    transaction
                        .open_table(EVENT_IDS)
                        .unwrap()
                        .remove(first.event_id.to_string().as_str())
                        .unwrap();
                }
                2 => {
                    let orphan = started(RunId::new());
                    let key = format!("{}:00000000000000000001", orphan.run_id);
                    let json = serde_json::to_string(&orphan).unwrap();
                    transaction
                        .open_table(EVENTS)
                        .unwrap()
                        .insert(key.as_str(), json.as_str())
                        .unwrap();
                }
                _ => unreachable!(),
            }
            transaction.commit().unwrap();
        }
        assert!(
            RedbEventStore::open(&path).is_err(),
            "index damage {damage} was accepted"
        );
    }
}

#[test]
fn read_only_open_does_not_create_or_append() {
    let directory = TempDir::new().unwrap();
    let path = database_path(&directory);
    let run_id = RunId::new();
    let first = started(run_id);
    {
        let store = RedbEventStore::open(&path).unwrap();
        store.append(1, std::slice::from_ref(&first)).unwrap();
    }
    let store = RedbEventStore::open_read_only(&path).unwrap();
    let second = completed(run_id, &first);
    assert_eq!(store.read(run_id).unwrap(), [first]);
    assert!(matches!(
        store.append(2, &[second]),
        Err(StoreError::ReadOnly)
    ));

    let missing = directory.path().join("missing.redb");
    assert!(RedbEventStore::open_read_only(&missing).is_err());
    assert!(!missing.exists());
}

#[test]
fn truncated_database_returns_an_error_without_panicking() {
    let directory = TempDir::new().unwrap();
    let path = database_path(&directory);
    let run_id = RunId::new();
    {
        let store = RedbEventStore::open(&path).unwrap();
        store.append(1, &[started(run_id)]).unwrap();
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(128)
        .unwrap();
    let result = std::panic::catch_unwind(|| RedbEventStore::open(&path));
    assert!(matches!(result, Ok(Err(_))));
}

#[test]
fn noncanonical_uuid_index_encodings_are_rejected() {
    for damage in 0..3 {
        let directory = TempDir::new().unwrap();
        let path = database_path(&directory);
        let run_id = RunId::new();
        let first = started(run_id);
        let second = completed(run_id, &first);
        {
            let store = RedbEventStore::open(&path).unwrap();
            store.append(1, &[first.clone(), second]).unwrap();
        }
        {
            let database = Database::create(&path).unwrap();
            let transaction = database.begin_write().unwrap();
            match damage {
                0 => {
                    let mut table = transaction.open_table(EVENT_IDS).unwrap();
                    table.remove(first.event_id.to_string().as_str()).unwrap();
                    table
                        .insert(
                            first.event_id.as_uuid().simple().to_string().as_str(),
                            run_id.to_string().as_str(),
                        )
                        .unwrap();
                }
                1 => {
                    let mut table = transaction.open_table(RUNS).unwrap();
                    table.remove(run_id.to_string().as_str()).unwrap();
                    table
                        .insert(run_id.as_uuid().simple().to_string().as_str(), "2")
                        .unwrap();
                }
                2 => {
                    transaction
                        .open_table(EVENT_IDS)
                        .unwrap()
                        .insert(
                            first.event_id.to_string().as_str(),
                            run_id.as_uuid().simple().to_string().as_str(),
                        )
                        .unwrap();
                }
                _ => unreachable!(),
            }
            transaction.commit().unwrap();
        }
        assert!(
            RedbEventStore::open(&path).is_err(),
            "noncanonical index damage {damage} was accepted"
        );
    }
}

#[cfg(unix)]
#[test]
fn newly_created_store_has_private_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().unwrap();
    let dir_path = directory.path().join("private");
    let db_path = dir_path.join("events.redb");
    drop(RedbEventStore::open(&db_path).unwrap());

    assert_eq!(
        std::fs::metadata(&dir_path).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::metadata(&db_path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}
