//! An operation reply and the local writer's final checkpoint are independent outcomes.

use std::fs;
use std::process::Output;

use precision_binary_model::InputIdentity;
use precision_fixtures::small_image;
use serde_json::{Value, json};

use crate::support::{BinaryProject, stderr, text_address};

fn session_notices(diagnostics: &str) -> Vec<Value> {
    diagnostics
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|value| value["event"] == "sessionCheckpoint")
        .collect()
}

fn response(output: &Output) -> Value {
    // A second document on stdout, even a valid diagnostic, breaks a single-answer client.
    serde_json::from_slice(&output.stdout).unwrap()
}

fn require_checkpoint_failure(output: &Output, command: &str) {
    let diagnostics = stderr(output);
    assert_eq!(output.status.code(), Some(1), "{diagnostics}");
    assert_eq!(
        session_notices(&diagnostics),
        [json!({"event": "sessionCheckpoint", "command": command, "checkpoint": "failed"})],
        "{diagnostics}"
    );
    assert!(
        diagnostics.contains("the project checkpoint failed"),
        "{diagnostics}"
    );
    assert!(diagnostics.contains("sign the commit"), "{diagnostics}");
}

#[test]
fn an_unavailable_signer_preserves_the_load_and_status_answers_without_an_unsigned_commit() {
    let project = BinaryProject::new();
    let path = project.small_image_path();
    let identity = InputIdentity::of_content(&small_image()).to_string();
    let signer = project.root().join("unavailable-signer");
    assert!(!signer.exists());
    project.git(&["config", "--local", "gpg.format", "openpgp"]);
    project.git(&[
        "config",
        "--local",
        "gpg.openpgp.program",
        &signer.to_string_lossy(),
    ]);
    project.git(&["config", "--local", "commit.gpgsign", "true"]);

    let load = project.run(&[
        "--mode",
        "direct",
        "--output",
        "json",
        "load",
        "--path",
        &path.to_string_lossy(),
    ]);
    require_checkpoint_failure(&load, "completed");
    assert_eq!(response(&load)["input"], identity);

    let status = project.run(&["--mode", "direct", "--output", "json", "status"]);
    require_checkpoint_failure(&status, "completed");
    let state = response(&status);
    assert_eq!(state["inputs"], json!([identity]));
    assert_eq!(state["checkpointPending"], true);
    assert!(state["branchTip"].is_null(), "{state}");

    let missing = project.root().join("missing-image");
    let rejected = project.run(&[
        "--output",
        "json",
        "load",
        "--path",
        &missing.to_string_lossy(),
    ]);
    require_checkpoint_failure(&rejected, "failed");
    assert!(
        stderr(&rejected).contains("the call failed"),
        "{}",
        stderr(&rejected)
    );
    assert_eq!(rejected.stdout.as_slice(), b"");
    let again = project.run(&["--output", "json", "status"]);
    require_checkpoint_failure(&again, "completed");
    assert_eq!(response(&again), state);
    assert_eq!(project.git(&["rev-list", "--all", "--count"]).trim(), "0");
}

fn stop_merge(project: &BinaryProject) {
    let collaborator = project.clone_project();
    fs::write(collaborator.root().join("note.txt"), "collaborator\n").unwrap();
    collaborator.git(&["add", "note.txt"]);
    collaborator.git(&["commit", "--quiet", "-m", "add a note"]);
    project.git(&[
        "fetch",
        "--quiet",
        &collaborator.root().to_string_lossy(),
        "HEAD",
    ]);
    project.git(&["merge", "--quiet", "--no-commit", "--no-ff", "FETCH_HEAD"]);
}

fn comment_during_merge(project: &BinaryProject, input: &str) -> Output {
    let pending = project.run(&[
        "--output",
        "json",
        "comment-address",
        "--element-input",
        input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &text_address(),
        "--text",
        "pending during merge",
    ]);
    assert!(pending.status.success(), "{}", stderr(&pending));
    pending
}

#[test]
fn a_merge_leaves_an_answer_and_a_visible_postponement_until_the_entries_can_be_committed() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let tip = project.git(&["rev-parse", "HEAD"]);
    stop_merge(&project);
    let merge = project.git(&["rev-parse", "MERGE_HEAD"]);
    let pending = comment_during_merge(&project, &input);
    let sequence = response(&pending)["receipt"]["sequence"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        session_notices(&stderr(&pending)),
        [json!({
            "event": "sessionCheckpoint", "command": "completed", "checkpoint": "postponed",
            "postponedBy": "merge"
        })]
    );

    let status = project.run(&["status"]);
    assert!(status.status.success(), "{}", stderr(&status));
    let message = stderr(&status);
    assert!(
        message.contains("postponed") && message.contains("merge"),
        "{message}"
    );
    assert!(message.contains("journal"), "{message}");
    assert_eq!(project.git(&["rev-parse", "HEAD"]), tip);
    assert_eq!(project.git(&["rev-parse", "MERGE_HEAD"]), merge);
    assert_eq!(
        project.git(&["diff", "--cached", "--name-only"]).trim(),
        "note.txt"
    );

    project.git(&["commit", "--quiet", "--no-edit"]);
    let saved = project.run(&["--output", "json", "checkpoint"]);
    assert!(saved.status.success(), "{}", stderr(&saved));
    let receipt = response(&saved);
    assert_eq!(receipt["lastSequence"], sequence);
    assert_eq!(
        receipt["revision"],
        project.git(&["rev-parse", "HEAD"]).trim()
    );
    assert_eq!(session_notices(&stderr(&saved)), Vec::<Value>::new());
    let clean = project.run(&["--output", "json", "status"]);
    assert!(clean.status.success(), "{}", stderr(&clean));
    assert_ne!(response(&clean)["checkpointPending"], true);
    assert_eq!(session_notices(&stderr(&clean)), Vec::<Value>::new());
}

#[test]
fn a_daemon_client_does_not_report_a_local_checkpoint() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    stop_merge(&project);
    comment_during_merge(&project, &input);
    let daemon = crate::support::DaemonProcess::start(&project, &[]);
    let status = project.run(&["--mode", "client", "--output", "json", "status"]);
    daemon.kill();
    assert!(status.status.success(), "{}", stderr(&status));
    assert_eq!(response(&status)["checkpointPending"], true);
    assert_eq!(session_notices(&stderr(&status)), Vec::<Value>::new());
}

#[cfg(feature = "mcp")]
#[tokio::test(flavor = "multi_thread")]
async fn a_local_mcp_session_reports_the_postponement_on_its_diagnostic_stream() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    stop_merge(&project);
    comment_during_merge(&project, &input);
    let session = crate::support::McpSession::start(&project, &["--output", "json"]).await;
    let status = session.call("status", json!({})).await;
    assert_eq!(status.is_error, Some(false), "{status:?}");
    let diagnostics = session.finish_with_diagnostics().await;
    assert_eq!(
        session_notices(&diagnostics),
        [json!({
            "event": "sessionCheckpoint", "command": "completed", "checkpoint": "postponed",
            "postponedBy": "merge"
        })],
        "{diagnostics}"
    );
}
