//! Synchronous commands for local mock workflows. Only submission creates a database.
use super::{CliError, write_stdout};
use ak_core::{
    ActionId, AttemptId, RunId, StoreError, TaskId, VersionedEvent, WorkflowId,
    action::{MockAction, Resolution},
    execution::{ExecutionEvent, ExecutionProjection, RecordedRun},
    retry::{RetryConfig, RetryPolicy},
};
use ak_runtime::timing::{RngSource, SystemRng};
use ak_store::RedbEventStore;
use clap::{Subcommand, ValueEnum};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Subcommand)]
pub(super) enum Commands {
    /// Submit one local mock action and execute immediately available work
    Run {
        /// JSON workflow (up to 64 KiB). Reuse explicit IDs for safe resubmission
        #[arg(long)]
        script: PathBuf,
        /// Persist the action without dispatching it
        #[arg(long)]
        enqueue_only: bool,
        #[arg(long)]
        json: bool,
    },
    /// Read durable workflow progress without dispatching work
    Status {
        run_id: RunId,
        #[arg(long)]
        json: bool,
    },
    /// Execute ready local work for this run without waiting for future retries
    Resume {
        run_id: RunId,
        #[arg(long)]
        json: bool,
    },
    /// Request durable cooperative cancellation without reversing completed actions
    Cancel {
        run_id: RunId,
        #[arg(long)]
        json: bool,
    },
    /// Recover unfinished work or explicitly resolve one ambiguous attempt
    Recover {
        #[arg(long, value_name = "TASK_ID",requires_all=["attempt","outcome"])]
        reconcile: Option<TaskId>,
        #[arg(long, value_name = "ATTEMPT_ID", requires = "reconcile")]
        attempt: Option<AttemptId>,
        /// Retry explicitly authorizes another attempt
        #[arg(long, value_enum, requires = "reconcile")]
        outcome: Option<Decision>,
        #[arg(long)]
        json: bool,
    },
    /// Inspect validated durable snapshots
    Checkpoint {
        #[command(subcommand)]
        command: Checkpoint,
    },
}

#[derive(Subcommand)]
pub(super) enum Checkpoint {
    /// List snapshot IDs and committed prefix sequences
    List {
        run_id: RunId,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Decision {
    Completed,
    Failed,
    Retry,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Script {
    #[serde(default)]
    workflow_id: WorkflowId,
    #[serde(default)]
    run_id: RunId,
    parent_run_id: Option<RunId>,
    #[serde(default)]
    action_id: ActionId,
    input: MockAction,
    retry: Option<RetryConfig>,
}

fn read_script(path: &Path) -> Result<Script, CliError> {
    const MAX_BYTES: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| CliError::Script(format!("{}: {e}", path.display())))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(CliError::Script("maximum size is 64 KiB".into()));
    }
    let script: Script = serde_json::from_slice(&bytes).map_err(|e| {
        CliError::Script(format!(
            "expected a JSON object with input at line {}, column {}",
            e.line(),
            e.column()
        ))
    })?;
    if script.parent_run_id.is_some() && script.retry.is_some() {
        return Err(CliError::Script(
            "continuations inherit the parent retry policy. Remove retry".into(),
        ));
    }
    if let Some(config) = script.retry {
        config
            .validate()
            .map_err(|e| CliError::Script(e.to_string()))?;
    }
    Ok(script)
}

fn writer(path: &Path) -> Result<RedbEventStore, CliError> {
    if !path.try_exists()? {
        return Err(CliError::MissingDatabase(path.to_path_buf()));
    }
    Ok(RedbEventStore::open(path)?)
}

pub(super) fn execute(command: Commands, path: &Path) -> Result<(), CliError> {
    match command {
        Commands::Run {
            script,
            enqueue_only,
            json,
        } => {
            let script = read_script(&script)?;
            let db = RedbEventStore::open(path)?;
            let task = if let Some(parent) = script.parent_run_id {
                db.submit_action(
                    script.workflow_id,
                    script.run_id,
                    Some(parent),
                    script.action_id,
                    script.input,
                )?
            } else {
                let policy = RetryPolicy::default();
                let config = script.retry.unwrap_or(RetryConfig {
                    policy,
                    max_total_retries: policy.max_attempts - 1,
                    deadline_utc: None,
                });
                db.submit_with_policy(
                    script.workflow_id,
                    script.run_id,
                    script.action_id,
                    script.input,
                    config,
                )?
            };
            // A duplicate-only continuation points at the original committed result.
            if !enqueue_only
                && task.run_id == script.run_id
                && !db.execution(task.run_id)?.state().is_terminal()
            {
                drive(&db, task.run_id)?;
            }
            display(&db.execution(task.run_id)?, json, None)
        }
        Commands::Status { run_id, json } => {
            let db = RedbEventStore::open_read_only(path)?;
            display(&db.execution(run_id)?, json, None)
        }
        Commands::Resume { run_id, json } => {
            let db = writer(path)?;
            db.execution(run_id)?;
            drive(&db, run_id)?;
            display(&db.execution(run_id)?, json, None)
        }
        Commands::Cancel { run_id, json } => {
            let db = writer(path)?;
            db.cancel_run(run_id)?;
            display(&db.execution(run_id)?, json, None)
        }
        Commands::Recover {
            reconcile,
            attempt,
            outcome,
            json,
        } => {
            let db = writer(path)?;
            if let (Some(task), Some(attempt), Some(decision)) = (reconcile, attempt, outcome) {
                let resolution = match decision {
                    Decision::Completed => Resolution::Completed,
                    Decision::Failed => Resolution::Failed,
                    Decision::Retry => Resolution::Retry,
                };
                let run = db.task(task)?.ok_or(StoreError::IdentityConflict)?.run_id;
                db.reconcile(task, attempt, resolution)?;
                display(&db.execution(run)?, json, None)
            } else {
                let count = db.recover(|| SystemRng.next_u64())?;
                if json {
                    write_stdout(format!("{}\n", json!({"recovered":count})))?;
                } else {
                    write_stdout(format!(
                        "Applied {count} lease recoveries, interrupted attempt decisions or retry promotions. Deadline expirations are excluded. Use resume RUN_ID to execute ready work.\n"
                    ))?;
                }
                Ok(())
            }
        }
        Commands::Checkpoint {
            command: Checkpoint::List { run_id, json },
        } => {
            let db = RedbEventStore::open_read_only(path)?;
            let entries = db.checkpoints(run_id)?;
            if json {
                let rows: Vec<_> = entries.iter().map(|(sequence,id)| {
                    json!({"last_committed_sequence": sequence, "checkpoint_id": id})
                }).collect();
                write_stdout(serde_json::to_string_pretty(&rows)? + "\n")?;
            } else {
                write_stdout(format!("Run {run_id} has {} checkpoints\n", entries.len()))?;
                for (sequence, id) in entries {
                    write_stdout(format!("{id}  after event {sequence}\n"))?;
                }
            }
            Ok(())
        }
    }
}

fn summary(run: &ExecutionProjection) -> Value {
    let tasks: Vec<_> = run
        .tasks()
        .map(|t| {
            json!({
                "task_id": t.task_id, "action_id": t.action_id,
                "state": t.state, "action": run.action(t.task_id),
            })
        })
        .collect();
    json!({
        "workflow_id": run.workflow_id(),
        "run_id": run.run_id(),
        "parent_run_id": run.parent_run_id(),
        "root_run_id": run.root_run_id(),
        "state": format!("{:?}", run.state()),
        "awaiting_reconciliation":run.awaiting_reconciliation(),
        "cancellation": format!("{:?}", run.cancellation()),
        "event_count": run.event_count(),
        "remaining_retries": run.remaining_retries(),
        "retry": run.retry_config(),
        "tasks": tasks,
    })
}

fn display(
    run: &ExecutionProjection,
    json: bool,
    events: Option<&[ExecutionEvent]>,
) -> Result<(), CliError> {
    if json {
        let projection = summary(run);
        if let Some(events) = events {
            #[derive(serde::Serialize)]
            struct Inspection<'a> {
                projection: Value,
                events: &'a [ExecutionEvent],
            }
            let mut out = std::io::stdout().lock();
            serde_json::to_writer_pretty(&mut out, &Inspection { projection, events })?;
            writeln!(out)?;
            out.flush()?;
        } else {
            write_stdout(serde_json::to_string_pretty(&projection)? + "\n")?;
        }
    } else {
        write_stdout(format!(
            "Run {}  {:?}\nWorkflow {}  {} events  cancellation {:?}\n",
            run.run_id(),
            run.state(),
            run.workflow_id(),
            run.event_count(),
            run.cancellation()
        ))?;
        write_stdout(format!("Remaining retries {}\n", run.remaining_retries()))?;
        for task in run.tasks() {
            write_stdout(format!(
                "Task {}  {:?}\nAction {}\n",
                task.task_id, task.state, task.action_id
            ))?;
            if let Some(action) = run.action(task.task_id) {
                write_stdout(format!("Attempts {}\n", action.attempts))?;
                if let Some(attempt) = action.latest {
                    write_stdout(format!("Latest attempt {attempt}\n"))?;
                }
                if action.completion.is_some() {
                    write_stdout(format!("Result {}\n", action.input.value))?;
                }
            }
        }
        if let Some(events) = events {
            for event in events {
                write_stdout(format!(
                    "#{} {} {}\n",
                    event.sequence,
                    event.timestamp_utc,
                    serde_json::to_string(&event.payload)?
                ))?;
            }
        }
    }
    Ok(())
}

/// Only a missing v2 run permits the caller to try the flight recorder.
pub(super) fn recorded(
    db: &RedbEventStore,
    id: RunId,
    json: bool,
    inspect: bool,
) -> Result<bool, CliError> {
    let projection = match db.execution(id) {
        Err(StoreError::RunNotFound(_)) => return Ok(false),
        other => other?,
    };
    let events = db.execution_events(id)?;
    if inspect {
        display(&projection, json, Some(&events))?;
    } else {
        let count = events.len();
        let RecordedRun::V2(run) =
            RecordedRun::replay(events.into_iter().map(VersionedEvent::V2), count)?
        else {
            return Err(StoreError::Corruption("unexpected replay schema".into()).into());
        };
        display(&run, json, None)?;
    }
    Ok(true)
}

use ak_core::{
    WorkerId,
    action::Outcome,
    execution::{CancellationState, TaskState},
    retry::{Decision as RetryDecision, Failure},
};
use ak_runtime::durable::{MockStore, Started, drive_ready};

struct LocalStore<'a>(&'a RedbEventStore);

impl MockStore for LocalStore<'_> {
    fn claim_and_start(&self, worker: WorkerId, run: RunId) -> Result<Option<Started>, StoreError> {
        let db = self.0;
        let Some(task) = db.claim_run_task(worker, run)? else {
            return Ok(None);
        };
        let TaskState::Leased(lease) = task.state else {
            return Err(StoreError::Corruption("claim missing lease".into()));
        };
        let id = task.task_id;
        let attempt = db.start_action(id, lease)?;
        Ok(Some(Started {
            task: id,
            lease,
            attempt,
            record: db.action_record(id)?,
        }))
    }

    fn acknowledge_if_cancelled(&self, run: RunId, started: Started) -> Result<bool, StoreError> {
        if self.0.execution(run)?.cancellation() == CancellationState::Requested {
            self.0.acknowledge_cancel(started.task, started.lease)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn complete(&self, started: Started) -> Result<(), StoreError> {
        self.0.finish_with_checkpoint(
            started.task,
            started.lease,
            started.attempt,
            Outcome::Completed,
        )
    }

    fn fail(
        &self,
        started: Started,
        failure: Failure,
        draw: u64,
    ) -> Result<RetryDecision, StoreError> {
        self.0
            .fail_action(started.task, started.lease, started.attempt, failure, draw)
    }

    fn checkpoint_retry(&self, run: RunId) -> Result<(), StoreError> {
        self.0.try_save_checkpoint(run)?;
        self.0.promote_due()?;
        Ok(())
    }
}

fn drive(db: &RedbEventStore, run: RunId) -> Result<(), CliError> {
    if !db.execution(run)?.state().is_terminal() {
        db.recover(|| SystemRng.next_u64())?;
        drive_ready(&LocalStore(db), run, &mut SystemRng)?;
    }
    Ok(())
}
