//! Drive the deterministic local mock through a transactional store adapter.
//! The journal owns every lifecycle decision. A worker retains only the
//! credential of its current attempt and never sleeps holding a lease.
use crate::timing::RngSource;
use ak_core::{
    AttemptId, RunId, StoreError, TaskId, WorkerId,
    action::ActionRecord,
    execution::Lease,
    retry::{Decision, Failure, RetryError},
};

#[derive(Clone, Copy)]
pub struct Started {
    pub task: TaskId,
    pub lease: Lease,
    pub attempt: AttemptId,
    pub record: ActionRecord,
}

/// All mutations must revalidate the lease and attempt in the transaction.
/// A returned error stops the worker. Recovery reads the committed journal
/// before the caller tries to execute more work.
pub trait MockStore {
    fn claim_and_start(&self, worker: WorkerId, run: RunId) -> Result<Option<Started>, StoreError>;
    fn acknowledge_if_cancelled(&self, run: RunId, started: Started) -> Result<bool, StoreError>;
    fn complete(&self, started: Started) -> Result<(), StoreError>;
    fn fail(&self, started: Started, failure: Failure, draw: u64) -> Result<Decision, StoreError>;
    fn checkpoint_retry(&self, run: RunId) -> Result<(), StoreError>;
}

fn evaluate(record: ActionRecord) -> Result<(), Failure> {
    if record.input.permanent_failure {
        Err(Failure::Permanent)
    } else if record.attempts <= u32::from(record.input.transient_failures) {
        Err(Failure::Retryable {
            retry_after_ms: None,
        })
    } else {
        Ok(())
    }
}

/// Drain immediately available attempts in one run. A future retry remains
/// durable until a subsequent scheduler pass. RNG is live input, never replayed.
pub fn drive_ready(
    store: &impl MockStore,
    run: RunId,
    rng: &mut impl RngSource,
) -> Result<(), StoreError> {
    let worker = WorkerId::new();
    while let Some(started) = store.claim_and_start(worker, run)? {
        if store.acknowledge_if_cancelled(run, started)? {
            continue;
        }
        match evaluate(started.record) {
            Ok(()) => store.complete(started)?,
            Err(failure) => {
                // A rejected draw never commits a failure or debits a budget.
                for draw in 1..=16 {
                    match store.fail(started, failure, rng.next_u64()) {
                        Err(StoreError::Retry(RetryError::Resample)) if draw < 16 => continue,
                        outcome => {
                            if matches!(outcome?, Decision::RetryAt(_)) {
                                store.checkpoint_retry(run)?;
                            }
                            break;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
