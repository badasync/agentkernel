use std::{path::Path, process::Command, str::FromStr};

use ak_core::{EventEnvelope, RunId, RunState};
use serde_json::Value;
use tempfile::TempDir;

fn command(database: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agent-kernel"));
    command.arg("--db").arg(database);
    command
}

fn output(database: &Path, arguments: &[&str]) -> std::process::Output {
    command(database).args(arguments).output().unwrap()
}

fn success_json(database: &Path, arguments: &[&str]) -> Value {
    let output = output(database, arguments);
    assert!(
        output.status.success(),
        "command {arguments:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn complete_cli_workflow_survives_process_restarts() {
    let directory = TempDir::new().unwrap();
    let database = directory.path().join("events.redb");

    let recorded = success_json(&database, &["demo", "--json"]);
    assert_eq!(recorded["state"], "Completed");
    assert!(recorded["started_at"].is_string());
    assert!(recorded["ended_at"].is_string());
    let run_id = recorded["run_id"].as_str().unwrap();
    RunId::from_str(run_id).unwrap();

    let list = success_json(&database, &["list", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["run_id"], run_id);
    assert_eq!(list[0]["event_count"], 8);
    assert!(list[0]["started_at"].is_string());

    let inspected = success_json(&database, &["inspect", run_id, "--json"]);
    assert_eq!(inspected["projection"], recorded);
    let events = inspected["events"].as_array().unwrap();
    assert_eq!(events.len(), 8);
    for (index, event) in events.iter().enumerate() {
        assert_eq!(event["sequence"], index + 1);
    }

    let replayed = success_json(&database, &["replay", run_id, "--json"]);
    assert_eq!(replayed, recorded);
    assert_eq!(replayed["state"], RunState::Completed.to_string());

    let first_export = output(&database, &["export", run_id]);
    assert!(first_export.status.success());
    assert!(first_export.stderr.is_empty());
    let second_export = output(&database, &["export", run_id]);
    assert!(second_export.status.success());
    assert_eq!(first_export.stdout, second_export.stdout);
    let exported_text = std::str::from_utf8(&first_export.stdout).unwrap();
    let exported: Vec<EventEnvelope> = exported_text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(exported.len(), 8);
    assert!(
        exported
            .windows(2)
            .all(|pair| pair[0].sequence + 1 == pair[1].sequence)
    );

    let destination = directory.path().join("run.jsonl");
    let file_export = output(
        &database,
        &["export", run_id, "--output", destination.to_str().unwrap()],
    );
    assert!(file_export.status.success());
    assert!(file_export.stdout.is_empty());
    assert_eq!(std::fs::read(&destination).unwrap(), first_export.stdout);
}

#[test]
fn export_never_overwrites_and_invalid_runs_fail_cleanly() {
    let directory = TempDir::new().unwrap();
    let database = directory.path().join("events.redb");
    let destination = directory.path().join("existing.jsonl");
    std::fs::write(&destination, "keep").unwrap();
    let recorded = success_json(&database, &["demo", "--json"]);
    let run_id = recorded["run_id"].as_str().unwrap().to_owned();

    let export = output(
        &database,
        &["export", &run_id, "--output", destination.to_str().unwrap()],
    );
    assert!(!export.status.success());
    assert_eq!(std::fs::read(&destination).unwrap(), b"keep");
    assert!(String::from_utf8_lossy(&export.stderr).contains("error:"));

    let missing_run_id = RunId::new().to_string();
    let replay = output(&database, &["replay", &missing_run_id]);
    assert!(!replay.status.success());
    assert!(String::from_utf8_lossy(&replay.stderr).contains("was not found"));

    let invalid = output(&database, &["inspect", "not-a-uuid"]);
    assert!(!invalid.status.success());
}

#[test]
fn read_commands_do_not_create_a_missing_database() {
    let directory = TempDir::new().unwrap();
    let database = directory.path().join("missing.redb");
    let list = output(&database, &["list"]);
    assert!(!list.status.success());
    assert!(!database.exists());
}
