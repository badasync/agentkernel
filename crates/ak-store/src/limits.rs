//! Admission limits apply to new writes, never retroactively to v1 history.
use ak_core::{EventEnvelope, EventPayload, RunId, StoreError};
use serde_json::Value;
use std::io::{self, Write};

pub(super) const RUN_EVENTS: u64 = 100_000;
pub(super) const RUN_BYTES: usize = 64 << 20;
pub(super) const PAGE_BYTES: usize = 4 << 20;
const EVENT_BYTES: usize = 1 << 20;
const BATCH_EVENTS: usize = 256;
const JSON_DEPTH: usize = 32;
const CHECKPOINT_ID_BYTES: usize = 256;

pub(super) fn limit(name: &str) -> StoreError {
    StoreError::Backend(format!("storage limit exceeded: {name}"))
}

pub(super) fn check_page(count: usize) -> Result<(), StoreError> {
    if !(1..=256).contains(&count) {
        return Err(limit("page count must be 1..=256"));
    }
    Ok(())
}

struct Row(Vec<u8>);

impl Write for Row {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > EVENT_BYTES - self.0.len() {
            return Err(io::Error::other("event exceeds 1 MiB"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// Stop before hashing or serializing a caller-supplied, deeply nested Value.
fn check_depth(value: &Value, depth: usize) -> Result<(), StoreError> {
    if depth > JSON_DEPTH {
        return Err(limit("JSON depth"));
    }
    match value {
        Value::Array(values) => values.iter().try_for_each(|v| check_depth(v, depth + 1)),
        Value::Object(values) => values.values().try_for_each(|v| check_depth(v, depth + 1)),
        _ => Ok(()),
    }
}

pub(super) struct Batch {
    pub id: RunId,
    pub rows: Vec<String>,
    pub bytes: usize,
}

impl Batch {
    pub fn encode(events: &[EventEnvelope]) -> Result<Self, StoreError> {
        let id = events.first().ok_or(StoreError::EmptyAppend)?.run_id;
        if events.len() > BATCH_EVENTS {
            return Err(limit("batch event count"));
        }
        let mut rows = Vec::new();
        let mut bytes = 0;
        for event in events {
            match &event.payload {
                EventPayload::ToolProposed { input, .. }
                | EventPayload::ToolStarted { input, .. } => check_depth(input, 0)?,
                EventPayload::ToolCompleted { output, .. } => check_depth(output, 0)?,
                EventPayload::CheckpointSaved { checkpoint_id, .. }
                    if checkpoint_id.len() > CHECKPOINT_ID_BYTES =>
                {
                    return Err(limit("checkpoint ID"));
                }
                _ => {}
            }
            let mut row = Row(Vec::new());
            serde_json::to_writer(&mut row, event)?;
            bytes += row.0.len();
            if bytes > PAGE_BYTES {
                return Err(limit("batch bytes"));
            }
            rows.push(String::from_utf8(row.0).map_err(super::backend)?);
        }
        Ok(Self { id, rows, bytes })
    }
}
