//! Snapshot rows are validated against their journal prefixes during open.
//! They never replace the queue projection reconstructed from the entire journal.
use super::{RedbEventStore, backend};
use ak_core::{
    CheckpointId, RunId, StoreError, checkpoint::CheckpointSnapshot, execution::ExecutionPayload,
};
use redb::ReadableTable;
use redb::{ReadTransaction, TableDefinition, TableError};
use time::OffsetDateTime;

const SNAPSHOTS: TableDefinition<&str, &[u8]> = TableDefinition::new("execution_checkpoints");

fn corrupt() -> StoreError {
    StoreError::Corruption("checkpoint disagrees with execution history".into())
}

pub(super) fn verify(
    tx: &ReadTransaction,
    expected: &std::collections::BTreeMap<CheckpointId, (RunId, u64, [u8; 32])>,
) -> Result<(), StoreError> {
    use redb::ReadableTableMetadata;
    let table = match tx.open_table(SNAPSHOTS) {
        Ok(table) => table,
        Err(TableError::TableDoesNotExist(_)) if expected.is_empty() => return Ok(()),
        Err(e) => return Err(backend(e)),
    };
    if table.len().map_err(backend)? != expected.len() as u64 {
        return Err(corrupt());
    }
    for (id, (_, _, digest)) in expected {
        let bytes = table
            .get(id.to_string().as_str())
            .map_err(backend)?
            .ok_or_else(corrupt)?;
        if CheckpointSnapshot::decode(bytes.value())?.digest()? != *digest {
            return Err(corrupt());
        }
    }
    Ok(())
}

impl RedbEventStore {
    /// Scheduler snapshot of committed data only. Workers cannot supply state.
    pub fn save_checkpoint(&self, run_id: RunId) -> Result<CheckpointId, StoreError> {
        self.execution_update(|tx, queue| {
            let checkpoint_id = CheckpointId::new();
            let snapshot = queue
                .run(run_id)
                .ok_or(StoreError::RunNotFound(run_id))?
                .snapshot(checkpoint_id);
            let bytes = snapshot.encode()?;
            if tx
                .open_table(SNAPSHOTS)
                .map_err(backend)?
                .insert(checkpoint_id.to_string().as_str(), bytes.as_slice())
                .map_err(backend)?
                .is_some()
            {
                return Err(StoreError::IdentityConflict);
            }
            queue.append(
                tx,
                run_id,
                OffsetDateTime::now_utc(),
                ExecutionPayload::CheckpointSaved {
                    checkpoint_id,
                    last_sequence: snapshot.last_committed_sequence,
                    snapshot_digest: snapshot.digest()?,
                },
            )?;
            Ok(checkpoint_id)
        })
    }
}

impl RedbEventStore {
    pub fn checkpoints(&self, run: RunId) -> Result<Vec<(u64, CheckpointId)>, StoreError> {
        let guard = self.queue_lock()?;
        let queue = guard.as_ref().ok_or_else(corrupt)?;
        queue.run(run).ok_or(StoreError::RunNotFound(run))?;
        let mut entries: Vec<_> = queue
            .checkpoints
            .iter()
            .filter_map(|(id, (owner, seq, _))| (*owner == run).then_some((*seq, *id)))
            .collect();
        entries.sort_unstable();
        Ok(entries)
    }

    pub fn checkpoint(&self, id: CheckpointId) -> Result<CheckpointSnapshot, StoreError> {
        let guard = self.queue_lock()?;
        let (_, _, expected) = guard
            .as_ref()
            .ok_or_else(corrupt)?
            .checkpoints
            .get(&id)
            .ok_or(StoreError::CheckpointNotFound(id))?;
        let table = self.snapshot()?.open_table(SNAPSHOTS).map_err(backend)?;
        let bytes = table
            .get(id.to_string().as_str())
            .map_err(backend)?
            .ok_or_else(corrupt)?;
        let snapshot = CheckpointSnapshot::decode(bytes.value())?;
        if snapshot.digest()? != *expected {
            return Err(corrupt());
        }
        Ok(snapshot)
    }
}
