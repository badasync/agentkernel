#![forbid(unsafe_code)]

mod actions;
mod checkpoint;
mod limits;
mod queue;
mod recovery;
mod retry;
pub use queue::{MAX_ACTIVE_LEASES, TASK_CAPACITY};
mod worker;

pub use worker::StorageWorker;

use limits::{Batch, check_page, limit};
use std::{
    error::Error as StdError,
    ops::Bound::{Excluded, Unbounded},
    path::Path,
    sync::Mutex,
};

use ak_core::{EventEnvelope, EventError, EventStore, RunId, RunProjection, StoreError};
use redb::{
    Builder, Database, Durability, ReadOnlyDatabase, ReadableDatabase, ReadableTable,
    ReadableTableMetadata, TableDefinition,
};

const STORE_SCHEMA_VERSION: u64 = 2;
const METADATA: TableDefinition<&str, &str> = TableDefinition::new("metadata");
const RUNS: TableDefinition<&str, &str> = TableDefinition::new("runs");
const EVENTS: TableDefinition<&str, &str> = TableDefinition::new("events");
const EVENT_IDS: TableDefinition<&str, &str> = TableDefinition::new("event_ids");

enum Storage {
    ReadWrite(Database),
    ReadOnly(ReadOnlyDatabase),
}

#[derive(Default)]
struct Prefix {
    projection: RunProjection,
    bytes: usize,
}

pub struct RedbEventStore {
    hot: Mutex<Option<Prefix>>,
    queue: Mutex<Option<queue::Queue>>,
    storage: Storage,
    clock: Box<dyn Fn() -> time::OffsetDateTime + Send + Sync>,
}

impl RedbEventStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        Self::open_with_clock(path, time::OffsetDateTime::now_utc)
    }

    /// The single store owner selects a trusted clock, never the individual worker.
    pub fn open_with_clock(
        path: impl AsRef<Path>,
        clock: impl Fn() -> time::OffsetDateTime + Send + Sync + 'static,
    ) -> Result<Self, StoreError> {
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
            hot: Mutex::default(),
            queue: Mutex::default(),
            storage: Storage::ReadWrite(database),
            clock: Box::new(clock),
        };
        store.initialize()?;
        store.verify_all()?;
        store.verify_queue()?;
        Ok(store)
    }

    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let mut builder = Builder::new();
        builder.set_check_integrity_on_open(true);
        let database = builder.open_read_only(path.as_ref()).map_err(backend)?;
        let store = Self {
            hot: Mutex::default(),
            queue: Mutex::default(),
            storage: Storage::ReadOnly(database),
            clock: Box::new(time::OffsetDateTime::now_utc),
        };
        store.verify_all()?;
        store.verify_queue()?;
        Ok(store)
    }

    fn now(&self) -> time::OffsetDateTime {
        (self.clock)().to_offset(time::UtcOffset::UTC)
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

    /// Ascending IDs and committed heads, exclusive of the supplied cursor.
    pub fn runs_page(
        &self,
        after: Option<RunId>,
        limit: usize,
    ) -> Result<Vec<(RunId, u64)>, StoreError> {
        check_page(limit)?;
        let tx = self.snapshot()?;
        let runs = tx.open_table(RUNS).map_err(backend)?;
        let cursor = after.map(|id| id.to_string()).unwrap_or_default();
        runs.range((Excluded(cursor.as_str()), Unbounded))
            .map_err(backend)?
            .take(limit)
            .map(|row| {
                let (k, v) = row.map_err(backend)?;
                let id = parse_run_id(k.value())?;
                Ok((id, parse_head(id, v.value())?))
            })
            .collect()
    }

    /// Events after a sequence (use zero for the first page). Each call reads
    /// one snapshot of a verified, append-only store, not a replayable prefix.
    pub fn events_page(
        &self,
        id: RunId,
        after: u64,
        count: usize,
    ) -> Result<Vec<EventEnvelope>, StoreError> {
        check_page(count)?;
        let tx = self.snapshot()?;
        let runs = tx.open_table(RUNS).map_err(backend)?;
        let head = head_for(&runs, id)?.ok_or(StoreError::RunNotFound(id))?;
        let events = tx.open_table(EVENTS).map_err(backend)?;
        let ids = tx.open_table(EVENT_IDS).map_err(backend)?;
        let mut page = Vec::new();
        let mut bytes = 0;
        for offset in 1..=head.saturating_sub(after).min(count as u64) {
            let sequence = after + offset;
            let key = event_key(id, sequence);
            let row = events
                .get(key.as_str())
                .map_err(backend)?
                .ok_or_else(|| StoreError::Corruption(format!("missing event {key}")))?;
            bytes += row.value().len();
            if bytes > limits::PAGE_BYTES {
                if page.is_empty() {
                    return Err(limit("event exceeds page bytes"));
                }
                break;
            }
            let event = decode(id, &key, row.value(), &ids)?;
            event.validate()?;
            page.push(event);
        }
        Ok(page)
    }

    fn snapshot(&self) -> Result<redb::ReadTransaction, StoreError> {
        match &self.storage {
            Storage::ReadWrite(db) => db.begin_read().map_err(backend),
            Storage::ReadOnly(db) => db.begin_read().map_err(backend),
        }
    }

    fn commit_batch(&self, expected_sequence: u64, batch: Batch) -> Result<(), StoreError> {
        let Storage::ReadWrite(database) = &self.storage else {
            return Err(StoreError::ReadOnly);
        };
        let mut transaction = database.begin_write().map_err(backend)?;
        transaction
            .set_durability(Durability::Immediate)
            .map_err(backend)?;
        // Acquire in writer order. An aborted append drops its speculative
        // projection, including on commit errors. Never clone the whole history.
        let mut cache = self
            .hot
            .lock()
            .map_err(|_| StoreError::Backend("storage cache poisoned".into()))?;
        let mut prefix;
        {
            let mut event_table = transaction.open_table(EVENTS).map_err(backend)?;
            let mut event_ids = transaction.open_table(EVENT_IDS).map_err(backend)?;
            let mut runs = transaction.open_table(RUNS).map_err(backend)?;
            let run_id = batch.id;
            let head = head_for(&runs, run_id)?;
            prefix = match cache.take() {
                Some(p)
                    if p.projection.run_id == Some(run_id)
                        && Some(p.projection.event_count) == head =>
                {
                    p
                }
                _ => scan_run(&event_table, &event_ids, run_id, head, None)?,
            };
            let projection = &mut prefix.projection;
            if projection.next_sequence != expected_sequence {
                return Err(EventError::Sequence {
                    expected: projection.next_sequence,
                    actual: expected_sequence,
                }
                .into());
            }
            if projection
                .event_count
                .saturating_add(batch.rows.len() as u64)
                > limits::RUN_EVENTS
                || prefix.bytes.saturating_add(batch.bytes) > limits::RUN_BYTES
            {
                return Err(limit("run size"));
            }
            prefix.bytes += batch.bytes;
            let run_key = run_id.to_string();
            for json in batch.rows {
                let event: EventEnvelope = serde_json::from_str(&json)?;
                let key = event_key(run_id, event.sequence);
                let id = event.event_id;
                self.exclude_execution_ids(run_id, id)?;
                projection.apply(event)?;
                if event_ids
                    .insert(id.to_string().as_str(), run_key.as_str())
                    .map_err(backend)?
                    .is_some()
                {
                    return Err(EventError::DuplicateEvent(id).into());
                }
                if event_table
                    .insert(key.as_str(), json.as_str())
                    .map_err(backend)?
                    .is_some()
                {
                    return Err(StoreError::Corruption(format!("duplicate event key {key}")));
                }
            }
            runs.insert(
                run_key.as_str(),
                projection.event_count.to_string().as_str(),
            )
            .map_err(backend)?;
        }
        transaction.commit().map_err(backend)?;
        *cache = Some(prefix);
        Ok(())
    }
}

impl EventStore for RedbEventStore {
    fn append(&self, expected_sequence: u64, events: &[EventEnvelope]) -> Result<(), StoreError> {
        if matches!(self.storage, Storage::ReadOnly(_)) && !events.is_empty() {
            return Err(StoreError::ReadOnly);
        }
        self.commit_batch(expected_sequence, Batch::encode(events)?)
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
    let head = head_for(&runs, run_id)?.ok_or(StoreError::RunNotFound(run_id))?;
    let table = transaction.open_table(EVENTS).map_err(backend)?;
    let ids = transaction.open_table(EVENT_IDS).map_err(backend)?;
    let mut events = Vec::new();
    scan_run(&table, &ids, run_id, Some(head), Some(&mut events))?;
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
    let events = transaction.open_table(EVENTS).map_err(backend)?;
    let ids = transaction.open_table(EVENT_IDS).map_err(backend)?;
    let mut total = 0u64;
    for row in runs.iter().map_err(backend)? {
        let (key, value) = row.map_err(backend)?;
        let id = parse_run_id(key.value())?;
        let head = parse_head(id, value.value())?;
        scan_run(&events, &ids, id, Some(head), None)?;
        total = total
            .checked_add(head)
            .ok_or(EventError::SequenceOverflow)?;
    }
    // Every event matched a canonical ID entry. The reducer rejects duplicate
    // IDs within a run, and an ID cannot map to two different runs. Equal
    // cardinality therefore also rules out unreferenced events and ID rows.
    if total != events.len().map_err(backend)? || total != ids.len().map_err(backend)? {
        return Err(StoreError::Corruption("orphaned event or event ID".into()));
    }
    Ok(())
}

fn parse_head(id: RunId, value: &str) -> Result<u64, StoreError> {
    value
        .parse::<u64>()
        .ok()
        .filter(|head| *head != 0)
        .ok_or_else(|| StoreError::Corruption(format!("invalid run head for {id}")))
}

fn head_for(
    runs: &impl ReadableTable<&'static str, &'static str>,
    id: RunId,
) -> Result<Option<u64>, StoreError> {
    runs.get(id.to_string().as_str())
        .map_err(backend)?
        .map(|row| parse_head(id, row.value()))
        .transpose()
}

fn decode(
    id: RunId,
    key: &str,
    json: &str,
    ids: &impl ReadableTable<&'static str, &'static str>,
) -> Result<EventEnvelope, StoreError> {
    let event: EventEnvelope = serde_json::from_str(json)?;
    if event.run_id != id || key != event_key(id, event.sequence) {
        return Err(StoreError::Corruption(format!(
            "event key mismatch for {id}"
        )));
    }
    if ids
        .get(event.event_id.to_string().as_str())
        .map_err(backend)?
        .is_none_or(|row| row.value() != id.to_string())
    {
        return Err(StoreError::Corruption(format!(
            "event ID index mismatch for {}",
            event.event_id
        )));
    }
    Ok(event)
}

fn scan_run(
    table: &impl ReadableTable<&'static str, &'static str>,
    ids: &impl ReadableTable<&'static str, &'static str>,
    run_id: RunId,
    head: Option<u64>,
    mut output: Option<&mut Vec<EventEnvelope>>,
) -> Result<Prefix, StoreError> {
    let start = format!("{run_id}:");
    let end = format!("{run_id};");
    let mut prefix = Prefix::default();
    for row in table.range(start.as_str()..end.as_str()).map_err(backend)? {
        let (key, value) = row.map_err(backend)?;
        let event = decode(run_id, key.value(), value.value(), ids)?;
        prefix.bytes = prefix.bytes.saturating_add(value.value().len());
        if let Some(ref mut events) = output {
            events.push(event.clone());
        }
        prefix.projection.apply(event)?;
    }
    if prefix.projection.event_count != head.unwrap_or(0) {
        return Err(StoreError::Corruption(format!(
            "run head does not match the event log for {run_id}"
        )));
    }
    Ok(prefix)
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

fn validate_store_version(version: &str) -> Result<(), StoreError> {
    let found = version
        .parse::<u64>()
        .map_err(|_| StoreError::Corruption("invalid store schema version".to_owned()))?;
    if !(1..=STORE_SCHEMA_VERSION).contains(&found) {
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
