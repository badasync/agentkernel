#![forbid(unsafe_code)]

use std::{collections::BTreeMap, error::Error as StdError, path::Path};

use ak_core::{EventEnvelope, EventError, EventId, EventStore, RunId, RunProjection, StoreError};
use redb::{
    Builder, Database, Durability, ReadOnlyDatabase, ReadableDatabase, ReadableTable,
    TableDefinition,
};

const STORE_SCHEMA_VERSION: u64 = 1;
const METADATA: TableDefinition<&str, &str> = TableDefinition::new("metadata");
const RUNS: TableDefinition<&str, &str> = TableDefinition::new("runs");
const EVENTS: TableDefinition<&str, &str> = TableDefinition::new("events");
const EVENT_IDS: TableDefinition<&str, &str> = TableDefinition::new("event_ids");

enum Storage {
    ReadWrite(Database),
    ReadOnly(ReadOnlyDatabase),
}

pub struct RedbEventStore {
    storage: Storage,
}

impl RedbEventStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            create_private_directories(parent)?;
        }
        drop(open_or_create_private_file(path)?);
        let mut builder = Builder::new();
        builder.set_check_integrity_on_open(true);
        let database = builder.create(path).map_err(backend)?;
        let store = Self {
            storage: Storage::ReadWrite(database),
        };
        store.initialize()?;
        store.verify_all()?;
        Ok(store)
    }

    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let mut builder = Builder::new();
        builder.set_check_integrity_on_open(true);
        let database = builder.open_read_only(path.as_ref()).map_err(backend)?;
        let store = Self {
            storage: Storage::ReadOnly(database),
        };
        store.verify_all()?;
        Ok(store)
    }

    fn initialize(&self) -> Result<(), StoreError> {
        let Storage::ReadWrite(database) = &self.storage else {
            return Err(StoreError::ReadOnly);
        };
        let mut transaction = database.begin_write().map_err(backend)?;
        transaction
            .set_durability(Durability::Immediate)
            .map_err(backend)?;
        {
            let mut metadata = transaction.open_table(METADATA).map_err(backend)?;
            let version = metadata
                .get("store_schema_version")
                .map_err(backend)?
                .map(|value| value.value().to_owned());
            match version {
                Some(version) => validate_store_version(&version)?,
                None => {
                    metadata
                        .insert("store_schema_version", "1")
                        .map_err(backend)?;
                }
            }
            transaction.open_table(RUNS).map_err(backend)?;
            transaction.open_table(EVENTS).map_err(backend)?;
            transaction.open_table(EVENT_IDS).map_err(backend)?;
        }
        transaction.commit().map_err(backend)
    }

    fn verify_all(&self) -> Result<(), StoreError> {
        match &self.storage {
            Storage::ReadWrite(database) => verify_database(database),
            Storage::ReadOnly(database) => verify_database(database),
        }
    }
}

impl EventStore for RedbEventStore {
    fn append(&self, expected_sequence: u64, events: &[EventEnvelope]) -> Result<(), StoreError> {
        if events.is_empty() {
            return Err(StoreError::EmptyAppend);
        }
        let Storage::ReadWrite(database) = &self.storage else {
            return Err(StoreError::ReadOnly);
        };
        let mut transaction = database.begin_write().map_err(backend)?;
        transaction
            .set_durability(Durability::Immediate)
            .map_err(backend)?;
        {
            let mut event_table = transaction.open_table(EVENTS).map_err(backend)?;
            let mut event_ids = transaction.open_table(EVENT_IDS).map_err(backend)?;
            let mut runs = transaction.open_table(RUNS).map_err(backend)?;
            let run_id = events[0].run_id;
            let existing = read_events(&event_table, run_id)?;
            let recorded_head = runs
                .get(run_id.to_string().as_str())
                .map_err(backend)?
                .map(|value| value.value().to_owned());
            let recorded_head = recorded_head
                .map(|value| {
                    value.parse::<u64>().map_err(|_| {
                        StoreError::Corruption(format!("invalid run head for {run_id}"))
                    })
                })
                .transpose()?;
            let run_exists = recorded_head.is_some();
            if existing.is_empty() == run_exists {
                return Err(StoreError::Corruption(format!(
                    "run index and event log disagree for {run_id}"
                )));
            }

            let mut projection = if existing.is_empty() {
                RunProjection::default()
            } else {
                RunProjection::from_events(existing)?
            };
            if recorded_head.is_some_and(|head| head != projection.event_count) {
                return Err(StoreError::Corruption(format!(
                    "run head does not match the event log for {run_id}"
                )));
            }
            if projection.next_sequence != expected_sequence {
                return Err(EventError::Sequence {
                    expected: projection.next_sequence,
                    actual: expected_sequence,
                }
                .into());
            }

            for event in events {
                let event_id_key = event.event_id.to_string();
                if event_ids
                    .get(event_id_key.as_str())
                    .map_err(backend)?
                    .is_some()
                {
                    return Err(EventError::DuplicateEvent(event.event_id).into());
                }
                projection.apply(event.clone())?;
            }

            for event in events {
                let key = event_key(event.run_id, event.sequence);
                let json = serde_json::to_string(event)?;
                if event_table
                    .insert(key.as_str(), json.as_str())
                    .map_err(backend)?
                    .is_some()
                {
                    return Err(StoreError::Corruption(format!("duplicate event key {key}")));
                }
                let event_id_key = event.event_id.to_string();
                let run_id_value = event.run_id.to_string();
                if event_ids
                    .insert(event_id_key.as_str(), run_id_value.as_str())
                    .map_err(backend)?
                    .is_some()
                {
                    return Err(EventError::DuplicateEvent(event.event_id).into());
                }
            }
            let run_id_value = run_id.to_string();
            let head = (projection.next_sequence - 1).to_string();
            runs.insert(run_id_value.as_str(), head.as_str())
                .map_err(backend)?;
        }
        transaction.commit().map_err(backend)
    }

    fn read(&self, run_id: RunId) -> Result<Vec<EventEnvelope>, StoreError> {
        match &self.storage {
            Storage::ReadWrite(database) => read_run(database, run_id),
            Storage::ReadOnly(database) => read_run(database, run_id),
        }
    }

    fn list_run_ids(&self) -> Result<Vec<RunId>, StoreError> {
        match &self.storage {
            Storage::ReadWrite(database) => list_runs(database),
            Storage::ReadOnly(database) => list_runs(database),
        }
    }
}

fn read_run(
    database: &impl ReadableDatabase,
    run_id: RunId,
) -> Result<Vec<EventEnvelope>, StoreError> {
    let transaction = database.begin_read().map_err(backend)?;
    let runs = transaction.open_table(RUNS).map_err(backend)?;
    let recorded_head = runs
        .get(run_id.to_string().as_str())
        .map_err(backend)?
        .map(|value| value.value().to_owned())
        .ok_or(StoreError::RunNotFound(run_id))?;
    let recorded_head = recorded_head
        .parse::<u64>()
        .map_err(|_| StoreError::Corruption(format!("invalid run head for {run_id}")))?;
    let events = transaction.open_table(EVENTS).map_err(backend)?;
    let events = read_events(&events, run_id)?;
    let event_ids = transaction.open_table(EVENT_IDS).map_err(backend)?;
    for event in &events {
        let indexed_run = event_ids
            .get(event.event_id.to_string().as_str())
            .map_err(backend)?
            .map(|value| value.value().to_owned())
            .ok_or_else(|| {
                StoreError::Corruption(format!("missing event ID index for {}", event.event_id))
            })?;
        if indexed_run != run_id.to_string() {
            return Err(StoreError::Corruption(format!(
                "event ID index mismatch for {}",
                event.event_id
            )));
        }
    }
    let projection = RunProjection::from_events(events.clone())?;
    if projection.event_count != recorded_head {
        return Err(StoreError::Corruption(format!(
            "run head does not match the event log for {run_id}"
        )));
    }
    Ok(events)
}

fn list_runs(database: &impl ReadableDatabase) -> Result<Vec<RunId>, StoreError> {
    let transaction = database.begin_read().map_err(backend)?;
    let runs = transaction.open_table(RUNS).map_err(backend)?;
    let mut run_ids = Vec::new();
    for row in runs.iter().map_err(backend)? {
        let (key, _) = row.map_err(backend)?;
        run_ids.push(parse_run_id(key.value())?);
    }
    Ok(run_ids)
}

fn verify_database(database: &impl ReadableDatabase) -> Result<(), StoreError> {
    let transaction = database.begin_read().map_err(backend)?;
    let metadata = transaction.open_table(METADATA).map_err(backend)?;
    let version = metadata
        .get("store_schema_version")
        .map_err(backend)?
        .map(|value| value.value().to_owned())
        .ok_or_else(|| StoreError::Corruption("missing store schema version".to_owned()))?;
    validate_store_version(&version)?;

    let runs = transaction.open_table(RUNS).map_err(backend)?;
    let mut run_heads = BTreeMap::new();
    for row in runs.iter().map_err(backend)? {
        let (key, value) = row.map_err(backend)?;
        let run_id = parse_run_id(key.value())?;
        let head = value
            .value()
            .parse::<u64>()
            .map_err(|_| StoreError::Corruption(format!("invalid run head for {run_id}")))?;
        if run_heads.insert(run_id, head).is_some() {
            return Err(StoreError::Corruption(format!(
                "duplicate run index for {run_id}"
            )));
        }
    }

    let events = transaction.open_table(EVENTS).map_err(backend)?;
    let mut events_by_run: BTreeMap<RunId, Vec<EventEnvelope>> = BTreeMap::new();
    let mut run_by_event_id = BTreeMap::new();
    for row in events.iter().map_err(backend)? {
        let (key, value) = row.map_err(backend)?;
        let event: EventEnvelope = serde_json::from_str(value.value())?;
        let expected_key = event_key(event.run_id, event.sequence);
        if key.value() != expected_key {
            return Err(StoreError::Corruption(format!(
                "event key {} does not match its envelope",
                key.value()
            )));
        }
        if run_by_event_id
            .insert(event.event_id, event.run_id)
            .is_some()
        {
            return Err(EventError::DuplicateEvent(event.event_id).into());
        }
        events_by_run.entry(event.run_id).or_default().push(event);
    }

    for (run_id, head) in run_heads {
        let events = events_by_run
            .remove(&run_id)
            .ok_or_else(|| StoreError::Corruption(format!("run {run_id} has no event history")))?;
        let projection = RunProjection::from_events(events)?;
        if projection.event_count != head {
            return Err(StoreError::Corruption(format!(
                "run head does not match the event log for {run_id}"
            )));
        }
    }
    if let Some(run_id) = events_by_run.keys().next() {
        return Err(StoreError::Corruption(format!(
            "event history for {run_id} has no run index"
        )));
    }

    let event_ids = transaction.open_table(EVENT_IDS).map_err(backend)?;
    let mut index_count = 0_u64;
    for row in event_ids.iter().map_err(backend)? {
        let (key, value) = row.map_err(backend)?;
        let event_id = parse_event_id(key.value())?;
        let indexed_run = parse_run_id(value.value())?;
        if run_by_event_id.get(&event_id) != Some(&indexed_run) {
            return Err(StoreError::Corruption(format!(
                "event ID index mismatch for {event_id}"
            )));
        }
        index_count = index_count
            .checked_add(1)
            .ok_or(EventError::SequenceOverflow)?;
    }
    if index_count != run_by_event_id.len() as u64 {
        return Err(StoreError::Corruption(
            "event ID index and event log have different sizes".to_owned(),
        ));
    }
    Ok(())
}

fn read_events(
    table: &impl ReadableTable<&'static str, &'static str>,
    run_id: RunId,
) -> Result<Vec<EventEnvelope>, StoreError> {
    let start = format!("{run_id}:");
    let end = format!("{run_id};");
    let mut events = Vec::new();
    for row in table.range(start.as_str()..end.as_str()).map_err(backend)? {
        let (key, value) = row.map_err(backend)?;
        let event: EventEnvelope = serde_json::from_str(value.value())?;
        let expected_key = event_key(run_id, event.sequence);
        if key.value() != expected_key {
            return Err(StoreError::Corruption(format!(
                "event key {} does not match envelope sequence {}",
                key.value(),
                event.sequence
            )));
        }
        if event.run_id != run_id {
            return Err(StoreError::Corruption(format!(
                "event key {expected_key} contains run {}",
                event.run_id
            )));
        }
        events.push(event);
    }
    Ok(events)
}

fn parse_run_id(value: &str) -> Result<RunId, StoreError> {
    let run_id: RunId = value
        .parse()
        .map_err(|error| StoreError::Corruption(format!("invalid run ID in index: {error}")))?;
    if run_id.to_string() != value {
        return Err(StoreError::Corruption(format!(
            "non-canonical run ID in index: {value}"
        )));
    }
    Ok(run_id)
}

fn parse_event_id(value: &str) -> Result<EventId, StoreError> {
    let event_id: EventId = value
        .parse()
        .map_err(|error| StoreError::Corruption(format!("invalid event ID in index: {error}")))?;
    if event_id.to_string() != value {
        return Err(StoreError::Corruption(format!(
            "non-canonical event ID in index: {value}"
        )));
    }
    Ok(event_id)
}

fn validate_store_version(version: &str) -> Result<(), StoreError> {
    let found = version
        .parse::<u64>()
        .map_err(|_| StoreError::Corruption("invalid store schema version".to_owned()))?;
    if found != STORE_SCHEMA_VERSION {
        return Err(StoreError::UnsupportedStoreSchema {
            found,
            supported: STORE_SCHEMA_VERSION,
        });
    }
    Ok(())
}

fn event_key(run_id: RunId, sequence: u64) -> String {
    format!("{run_id}:{sequence:020}")
}

fn backend(error: impl StdError) -> StoreError {
    StoreError::Backend(error.to_string())
}

#[cfg(unix)]
fn create_private_directories(path: &Path) -> Result<(), StoreError> {
    use std::os::unix::fs::DirBuilderExt;

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    Ok(())
}

#[cfg(not(unix))]
fn create_private_directories(path: &Path) -> Result<(), StoreError> {
    std::fs::create_dir_all(path)?;
    Ok(())
}

#[cfg(unix)]
fn open_or_create_private_file(path: &Path) -> Result<Option<std::fs::File>, StoreError> {
    use std::os::unix::fs::OpenOptionsExt;

    match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(None),
        Err(error) => Err(StoreError::Io(error)),
    }
}

#[cfg(not(unix))]
fn open_or_create_private_file(_path: &Path) -> Result<Option<std::fs::File>, StoreError> {
    Ok(None)
}
