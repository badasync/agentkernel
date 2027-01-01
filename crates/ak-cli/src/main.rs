#![forbid(unsafe_code)]

mod durable;

#[cfg(test)]
mod output_tests;

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use ak_core::RunId;
use ak_runtime::{FlightRecorder, RunSummary, RuntimeError};
use ak_store::RedbEventStore;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "agent-kernel",
    version,
    about = "The Rust-native execution kernel for autonomous AI agents",
    long_about = "Run durable local mock actions or record a demo. Inspect and replay recorded events offline without API keys or external tools.",
    color = clap::ColorChoice::Never
)]
struct Cli {
    /// Path to the local redb event store
    #[arg(long, global = true, value_name = "PATH")]
    db: Option<PathBuf>,

    /// Reserved for terminal compatibility; output is always uncolored in this milestone
    #[arg(long, global = true, hide = true)]
    no_color: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(flatten)]
    Durable(durable::Commands),
    /// Record a deterministic local mock run; no API key or network is required
    Demo {
        /// Emit the resulting run projection as JSON
        #[arg(long)]
        json: bool,
    },
    /// List flight recorder demos or durable run IDs
    List {
        /// Show durable run IDs in UUID order, including unfinished runs
        #[arg(long)]
        durable: bool,
        /// Emit a JSON array
        #[arg(long)]
        json: bool,
    },
    /// Inspect the authoritative ordered event history for a run
    Inspect {
        /// Full UUID of the run
        run_id: RunId,
        /// Emit the projection and complete event envelopes as JSON
        #[arg(long)]
        json: bool,
    },
    /// Replay recorded events offline without contacting models or executing tools
    Replay {
        /// Full UUID of the run
        run_id: RunId,
        /// Emit the replay projection as JSON
        #[arg(long)]
        json: bool,
    },
    /// Export validated flight recorder events as JSON Lines
    Export {
        /// Full UUID of the run
        run_id: RunId,
        /// Destination file; defaults to stdout and never overwrites an existing file
        #[arg(short, long, value_name = "PATH")]
        output: Option<PathBuf>,
    },
}

#[derive(Debug, thiserror::Error)]
enum CliError {
    #[error(transparent)]
    Store(#[from] ak_core::StoreError),
    #[error("cannot replay execution: {0}")]
    Execution(#[from] ak_core::execution::ExecutionError),
    #[error("invalid workflow script: {0}")]
    Script(String),
    #[error("cannot open database {0}. Check --db or submit a workflow first")]
    MissingDatabase(PathBuf),
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
    #[error("output failed: {0}")]
    Io(#[from] io::Error),
    #[error("JSON output failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("could not persist export without overwriting: {0}")]
    Export(#[from] tempfile::PersistError),
    #[error("recorded projection has no run ID")]
    MissingRunId,
}

fn main() -> ExitCode {
    initialize_tracing();
    match execute(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = write_stderr(format!("error: {error}\n"));
            ExitCode::FAILURE
        }
    }
}

fn execute(cli: Cli) -> Result<(), CliError> {
    let database_path = cli.db.unwrap_or_else(default_database_path);
    match cli.command {
        Command::Durable(cmd) => return durable::execute(cmd, &database_path),
        Command::Demo { json } => {
            let store = RedbEventStore::open(&database_path).map_err(RuntimeError::from)?;
            let recorder = FlightRecorder::new(store);
            let projection = tokio::runtime::Builder::new_current_thread()
                .build()?
                .block_on(recorder.record_demo())?;
            if json {
                write_stdout(serde_json::to_string_pretty(&projection)? + "\n")?;
            } else {
                let run_id = projection.run_id.ok_or(CliError::MissingRunId)?;
                write_stdout(format!(
                    "Recorded run: {run_id}\nState: {}\nEvents: {}\nDatabase: {}\nNext: agent-kernel --db '{}' inspect {run_id}\nReplay performs no live model or tool calls.\n",
                    projection.state,
                    projection.event_count,
                    database_path.display(),
                    database_path.display()
                ))?;
            }
        }
        Command::List { json, durable } => {
            let store =
                RedbEventStore::open_read_only(&database_path).map_err(RuntimeError::from)?;
            if durable {
                let ids = store.execution_ids()?;
                if json {
                    write_stdout(serde_json::to_string_pretty(&ids)? + "\n")?;
                } else {
                    for id in ids {
                        write_stdout(format!("{id}\n"))?;
                    }
                }
                return Ok(());
            }
            let summaries = FlightRecorder::new(store).list()?;
            if json {
                write_stdout(serde_json::to_string_pretty(&summaries)? + "\n")?;
            } else {
                write_stdout(render_list(&summaries))?;
            }
        }
        Command::Inspect { run_id, json } => {
            let store =
                RedbEventStore::open_read_only(&database_path).map_err(RuntimeError::from)?;
            if durable::recorded(&store, run_id, json, true)? {
                return Ok(());
            }
            let inspection = FlightRecorder::new(store).inspect(run_id)?;
            if json {
                write_stdout(serde_json::to_string_pretty(&inspection)? + "\n")?;
            } else {
                write_stdout(render_inspection(&inspection)?)?;
            }
        }
        Command::Replay { run_id, json } => {
            let store =
                RedbEventStore::open_read_only(&database_path).map_err(RuntimeError::from)?;
            if durable::recorded(&store, run_id, json, false)? {
                return Ok(());
            }
            let projection = FlightRecorder::new(store).replay(run_id)?;
            if json {
                write_stdout(serde_json::to_string_pretty(&projection)? + "\n")?;
            } else {
                let outcome = projection
                    .outcome
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?
                    .map(|value| format!("Outcome: {value}\n"))
                    .unwrap_or_default();
                write_stdout(format!(
                    "Offline recorded replay: no live model or tool calls\nRun: {run_id}\nState: {}\nEvents: {}\nModel exchanges: {}\nTool calls: {}\nCheckpoints: {}\n{outcome}",
                    projection.state,
                    projection.event_count,
                    projection.model_exchanges.len(),
                    projection.tool_calls.len(),
                    projection.checkpoints.len()
                ))?;
            }
        }
        Command::Export { run_id, output } => {
            let store =
                RedbEventStore::open_read_only(&database_path).map_err(RuntimeError::from)?;
            let jsonl = FlightRecorder::new(store).export_jsonl(run_id)?;
            match output {
                Some(path) => {
                    export_file(&path, jsonl.as_bytes())?;
                    write_stderr(format!("Exported run {run_id} to {}\n", path.display()))?;
                }
                None => write_stdout(jsonl)?,
            }
        }
    }
    Ok(())
}

fn render_list(summaries: &[RunSummary]) -> String {
    if summaries.is_empty() {
        return "No runs recorded. Run 'agent-kernel demo' to create one.\n".to_owned();
    }
    let mut output = format!(
        "{:<36}  {:<9}  {:>6}  STARTED UTC\n",
        "RUN ID", "STATE", "EVENTS"
    );
    for summary in summaries {
        let started = summary
            .started_at
            .map(|timestamp| timestamp.to_string())
            .unwrap_or_else(|| "-".to_owned());
        output.push_str(&format!(
            "{:<36}  {:<9}  {:>6}  {}\n",
            summary.run_id, summary.state, summary.event_count, started
        ));
    }
    output
}

fn render_inspection(inspection: &ak_runtime::Inspection) -> Result<String, serde_json::Error> {
    let projection = &inspection.projection;
    let mut output = String::new();
    if let Some(run_id) = projection.run_id {
        output.push_str(&format!("Run: {run_id}\n"));
    }
    output.push_str(&format!(
        "State: {}\nEvents: {}\n",
        projection.state, projection.event_count
    ));
    if let Some(objective) = &projection.objective {
        output.push_str(&format!(
            "Objective: {}\n",
            serde_json::to_string(objective)?
        ));
    }
    for event in &inspection.events {
        output.push_str(&format!(
            "\n#{} {} {}\nevent_id: {}\ncorrelation_id: {}\n",
            event.sequence,
            event.timestamp_utc,
            event.event_type,
            event.event_id,
            event.correlation_id
        ));
        match event.causation_id {
            Some(id) => output.push_str(&format!("causation_id: {id}\n")),
            None => output.push_str("causation_id: -\n"),
        }
        output.push_str(&format!(
            "payload: {}\n",
            serde_json::to_string(&event.payload)?
        ));
    }
    Ok(output)
}

fn export_file(path: &Path, contents: &[u8]) -> Result<(), CliError> {
    let parent = path.parent().filter(|path| !path.as_os_str().is_empty());
    let parent = parent.unwrap_or_else(|| Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(contents)?;
    temporary.as_file().sync_all()?;
    temporary.persist_noclobber(path)?;
    #[cfg(unix)]
    {
        std::fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

fn write_stdout(output: impl AsRef<str>) -> Result<(), io::Error> {
    write_output(io::stdout().lock(), output)
}

fn write_stderr(output: impl AsRef<str>) -> Result<(), io::Error> {
    write_output(io::stderr().lock(), output)
}

fn write_output(mut writer: impl Write, output: impl AsRef<str>) -> Result<(), io::Error> {
    writer.write_all(output.as_ref().as_bytes())?;
    writer.flush()
}

fn default_database_path() -> PathBuf {
    if let Some(directory) = std::env::var_os("AGENT_KERNEL_DATA_DIR")
        && !directory.is_empty()
    {
        return PathBuf::from(directory).join("events.redb");
    }
    #[cfg(windows)]
    if let Some(directory) = std::env::var_os("LOCALAPPDATA")
        && !directory.is_empty()
    {
        return PathBuf::from(directory)
            .join("Agent Kernel")
            .join("events.redb");
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join("Library/Application Support/Agent Kernel")
            .join("events.redb");
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(directory) = std::env::var_os("XDG_DATA_HOME") {
            let directory = PathBuf::from(directory);
            if directory.is_absolute() {
                return directory.join("agent-kernel/events.redb");
            }
        }
        if let Some(home) = std::env::var_os("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home).join(".local/share/agent-kernel/events.redb");
        }
    }
    PathBuf::from(".agent-kernel/events.redb")
}

fn initialize_tracing() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(io::stderr)
        .try_init();
}
