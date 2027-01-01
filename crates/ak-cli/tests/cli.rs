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

#[test]
fn durable_commands_persist_across_processes_and_keep_v1_accessible() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("db");
    let path = dir.path().join("workflow.json");
    let script = path.to_str().unwrap();
    let legacy = success_json(&db, &["demo", "--json"]);
    let definition = serde_json::json!({
        "workflow_id": ak_core::WorkflowId::new(), "run_id":RunId::new(),
        "action_id":ak_core::ActionId::new(), "input":{"value":42},
    });
    std::fs::write(&path, definition.to_string()).unwrap();
    let queued = success_json(
        &db,
        &["run", "--script", script, "--enqueue-only", "--json"],
    );
    let run = queued["run_id"].as_str().unwrap();
    assert_eq!(queued["tasks"][0]["state"], "Queued");
    assert_eq!(
        success_json(&db, &["list", "--durable", "--json"]),
        serde_json::json!([run])
    );
    assert_eq!(queued, success_json(&db, &["status", run, "--json"]));
    assert!(!output(&db, &["replay", run]).status.success());
    let completed = success_json(&db, &["resume", run, "--json"]);
    assert_eq!(completed["state"], "Completed");
    assert_eq!(completed["tasks"][0]["action"]["attempts"], 1);
    assert_eq!(
        completed,
        success_json(&db, &["run", "--script", script, "--json"])
    );
    assert_eq!(completed, success_json(&db, &["replay", run, "--json"]));
    let inspected = success_json(&db, &["inspect", run, "--json"]);
    assert_eq!(inspected["projection"], completed);
    assert_eq!(
        inspected["events"].as_array().unwrap().len() as u64,
        completed["event_count"]
    );
    let checkpoints = success_json(&db, &["checkpoint", "list", run, "--json"]);
    assert!(!checkpoints.as_array().unwrap().is_empty());
    assert_eq!(success_json(&db, &["recover", "--json"])["recovered"], 0);
    let id = legacy["run_id"].as_str().unwrap();
    assert_eq!(legacy, success_json(&db, &["replay", id, "--json"]));
    std::fs::write(&path, r#"{"input":{}}"#).unwrap();
    let second = success_json(
        &db,
        &["run", "--script", script, "--enqueue-only", "--json"],
    );
    let run = second["run_id"].as_str().unwrap();
    let cancelled = success_json(&db, &["cancel", run, "--json"]);
    assert_eq!(cancelled["state"], "Cancelled");
    assert_eq!(cancelled, success_json(&db, &["replay", run, "--json"]));
}

#[test]
fn reject_invalid_requests_before_creating_a_store() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("missing");
    let path = dir.path().join("invalid.json");
    for text in [
        r#"{"input":{"shell":"unsupported"}}"#.to_owned(),
        r#"{"input":{},"input":{}}"#.to_owned(),
        " ".repeat(65_537),
    ] {
        std::fs::write(&path, text).unwrap();
        let result = output(&db, &["run", "--script", path.to_str().unwrap()]);
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        assert!(!db.exists());
    }
    let id = RunId::new().to_string();
    for args in [
        vec!["recover", "--reconcile", &id],
        vec!["recover", "--outcome", "retry"],
    ] {
        assert_eq!(output(&db, &args).status.code(), Some(2));
    }
    for args in [
        vec!["status", &id],
        vec!["resume", &id],
        vec!["cancel", &id],
        vec!["recover"],
    ] {
        assert_eq!(output(&db, &args).status.code(), Some(1));
        assert!(!db.exists());
    }
}

#[test]
fn targeted_resume_retries_without_claiming_other_workflows() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("test.redb");
    let path = dir.path().join("script.json");
    let script = path.to_str().unwrap();
    std::fs::write(&path, r#"{"input":{}}"#).unwrap();
    let first = success_json(
        &db,
        &["run", "--script", script, "--enqueue-only", "--json"],
    );
    let other_run = first["run_id"].as_str().unwrap();

    let input = serde_json::json!({
        "workflow_id": ak_core::WorkflowId::new(), "run_id": RunId::new(),
        "action_id": ak_core::ActionId::new(), "input": {"transient_failures":1},
        "retry": {
            "policy":{"max_attempts":2,"initial_delay_ms":1,"max_delay_ms":1,"multiplier":1},
            "max_total_retries":1
        }
    });
    std::fs::write(&path, input.to_string()).unwrap();
    let run = input["run_id"].as_str().unwrap();
    let queued = success_json(
        &db,
        &["run", "--script", script, "--enqueue-only", "--json"],
    );
    let mut result = success_json(&db, &["resume", run, "--json"]);
    if result["state"] == "Running" {
        // Delay is uniformly sampled in [0, 1] ms, including immediate retry.
        std::thread::sleep(std::time::Duration::from_millis(2));
        result = success_json(&db, &["resume", run, "--json"]);
    }
    assert_eq!(result["state"], "Completed");
    assert_eq!(result["remaining_retries"], 0);
    assert_eq!(queued["tasks"][0]["task_id"], result["tasks"][0]["task_id"]);
    assert_eq!(result["tasks"][0]["action"]["attempts"], 2);
    assert_eq!(result, success_json(&db, &["replay", run, "--json"]));
    assert_eq!(first, success_json(&db, &["status", other_run, "--json"]));
    // A continuation referencing exactly the same action receives the prior result.
    let mut continuation = input.clone();
    continuation["parent_run_id"] = input["run_id"].clone();
    continuation["run_id"] = serde_json::json!(RunId::new());
    continuation.as_object_mut().unwrap().remove("retry");
    std::fs::write(&path, continuation.to_string()).unwrap();
    assert_eq!(
        result,
        success_json(&db, &["run", "--script", script, "--json"])
    );
    continuation["input"]["value"] = serde_json::json!(41);
    std::fs::write(&path, continuation.to_string()).unwrap();
    assert_eq!(
        output(&db, &["run", "--script", script]).status.code(),
        Some(1)
    );
}

#[test]
fn permanent_failure_and_expired_submission_replay_without_spending_retries() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("test.redb");
    let path = dir.path().join("script.json");
    let script = path.to_str().unwrap();
    for (definition, attempts) in [
        (serde_json::json!({"input":{"permanent_failure":true}}), 1),
        (
            serde_json::json!({
                "input":{},
                "retry":{
                    "policy":{"max_attempts":3,"initial_delay_ms":1,"max_delay_ms":1,"multiplier":1},
                    "max_total_retries":2,"deadline_utc":"1970-01-01T00:00:00Z"
                }
            }),
            0,
        ),
    ] {
        std::fs::write(&path, definition.to_string()).unwrap();
        let result = success_json(&db, &["run", "--script", script, "--json"]);
        let run = result["run_id"].as_str().unwrap();
        assert_eq!(result["state"], "Failed");
        assert_eq!(result["remaining_retries"], 2);
        assert_eq!(result["tasks"][0]["action"]["attempts"], attempts);
        assert_eq!(result, success_json(&db, &["replay", run, "--json"]));
    }
}

#[test]
fn unknown_effect_requires_operator_confirmation_of_exact_attempt() {
    use ak_core::{AttemptId, WorkerId, execution::TaskState};
    use ak_store::RedbEventStore;

    let dir = TempDir::new().unwrap();
    let db = dir.path().join("unknown.redb");
    let path = dir.path().join("script.json");
    std::fs::write(&path, r#"{"input":{"non_idempotent":true}}"#).unwrap();
    let queued = success_json(
        &db,
        &[
            "run",
            "--script",
            path.to_str().unwrap(),
            "--enqueue-only",
            "--json",
        ],
    );
    let run = queued["run_id"].as_str().unwrap();
    let task = queued["tasks"][0]["task_id"].as_str().unwrap();
    let attempt = {
        let store =
            RedbEventStore::open_with_clock(&db, || time::OffsetDateTime::UNIX_EPOCH).unwrap();
        let claimed = store.claim_task(WorkerId::new()).unwrap().unwrap();
        let TaskState::Leased(lease) = claimed.state else {
            panic!()
        };
        store
            .start_action(claimed.task_id, lease)
            .unwrap()
            .to_string()
    };

    assert_eq!(success_json(&db, &["recover", "--json"])["recovered"], 1);
    let blocked = success_json(&db, &["resume", run, "--json"]);
    assert_eq!(blocked["awaiting_reconciliation"], true);
    assert_eq!(blocked["tasks"][0]["action"]["attempts"], 1);
    assert_eq!(blocked["tasks"][0]["action"]["latest"], attempt);
    let mut args = [
        "recover",
        "--reconcile",
        task,
        "--attempt",
        &attempt,
        "--outcome",
        "completed",
        "--json",
    ];
    let stale = AttemptId::new().to_string();
    args[4] = &stale;
    assert!(!output(&db, &args).status.success());
    args[4] = &attempt;
    let completed = success_json(&db, &args);
    assert_eq!(completed["state"], "Completed");
    assert_eq!(completed["tasks"][0]["action"]["attempts"], 1);
    assert_eq!(completed, success_json(&db, &["replay", run, "--json"]));
    assert!(!output(&db, &args).status.success());
}

#[test]
fn deadline_expiration_is_distinct_from_recovered_work() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("test.redb");
    let path = dir.path().join("script.json");
    std::fs::write(&path,r#"{"input":{},"retry":{"policy":{"max_attempts":3,"initial_delay_ms":1,"max_delay_ms":1,"multiplier":1},"max_total_retries":2,"deadline_utc":"1970-01-01T00:00:00Z"}}"#).unwrap();
    let queued = success_json(
        &db,
        &[
            "run",
            "--script",
            path.to_str().unwrap(),
            "--enqueue-only",
            "--json",
        ],
    );
    let run = queued["run_id"].as_str().unwrap();
    assert_eq!(success_json(&db, &["recover", "--json"])["recovered"], 0);
    let status = success_json(&db, &["status", run, "--json"]);
    assert_eq!(status["state"], "Failed");
    assert_eq!(status["tasks"][0]["action"]["attempts"], 0);
}
