use crate::{EventEnvelope, RunId, StoreError};

pub trait EventStore: Send + Sync {
    fn append(&self, expected_sequence: u64, events: &[EventEnvelope]) -> Result<(), StoreError>;
    fn read(&self, run_id: RunId) -> Result<Vec<EventEnvelope>, StoreError>;
    fn list_run_ids(&self) -> Result<Vec<RunId>, StoreError>;
}
