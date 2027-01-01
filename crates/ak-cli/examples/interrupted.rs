#![forbid(unsafe_code)]
//! Crash demonstration only. Start a fresh historical workflow, then wait
//! for the parent to kill this process while the attempt is in flight.
use ak_core::{
    ActionId, RunId, WorkerId, WorkflowId, action::MockAction, execution::TaskState,
    retry::RetryConfig,
};
use ak_store::RedbEventStore;
use clap::Parser;
use std::{io::Write, path::PathBuf};
use time::OffsetDateTime;

#[derive(Parser)]
struct Args {
    /// Fresh database in a private demo directory
    database: PathBuf,
    run_id: RunId,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Args { database, run_id } = Args::parse();
    let parent = database.parent().ok_or("expected database file path")?;
    let file = tempfile::NamedTempFile::new_in(parent)?;
    drop(file.persist_noclobber(&database)?);
    // A historical clock makes the lease immediately recoverable under
    // the real CLI clock without waiting for a 30 second live lease.
    let store = RedbEventStore::open_with_clock(database, || OffsetDateTime::UNIX_EPOCH)?;
    let task = store.submit_with_policy(
        WorkflowId::new(),
        run_id,
        ActionId::new(),
        MockAction {
            value: 42,
            ..Default::default()
        },
        RetryConfig {
            policy: Default::default(),
            max_total_retries: 1,
            deadline_utc: None,
        },
    )?;
    let claimed = store.claim_task(WorkerId::new())?.ok_or("no task")?;
    let TaskState::Leased(lease) = claimed.state else {
        return Err("missing lease".into());
    };
    store.save_worker_checkpoint(task.task_id, lease)?;
    store.start_action(task.task_id, lease)?;
    writeln!(std::io::stdout(), "READY")?;
    std::io::stdout().flush()?;
    loop {
        std::thread::park();
    }
}
