//! The operations run through the command line: the same bytes however the project is reached, and the changes
//! they make are attributed claim lines in the tree.

use serde_json::Value;

use crate::support::{BinaryProject, DaemonProcess, text_address};

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn the_linear_disassembly_is_the_same_bytes_run_directly_and_through_the_daemon() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let arguments = [
        "--output",
        "json",
        "disassemble-linear",
        "--input",
        &input,
        "--section",
        ".text",
    ];
    let direct = project.succeed(&arguments);
    assert!(direct.contains("push"), "{direct}");

    let daemon = DaemonProcess::start(&project, &[]);
    let mut through_daemon = vec!["--mode", "client"];
    through_daemon.extend_from_slice(&arguments);
    let served = project.succeed(&through_daemon);
    daemon.kill();

    assert_eq!(direct, served);
}

#[test]
fn a_rename_through_the_command_line_is_an_attributed_claim_line_that_undo_retracts() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let address = text_address();
    let element = [
        "--element-input",
        &input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &address,
    ];

    let mut rename = vec!["--author", "alice", "rename-function"];
    rename.extend_from_slice(&element);
    rename.extend_from_slice(&["--new-name", "entry_main"]);
    let receipt = json(&project.succeed(&rename));
    let sequence = receipt["receipt"]["sequence"].as_str().unwrap().to_owned();

    let mut annotations = vec!["annotations"];
    annotations.extend_from_slice(&element);
    let read = json(&project.succeed(&annotations));
    assert_eq!(read["primary"]["name"], "entry_main", "{read}");

    let files = project.entity_files();
    assert_eq!(files.len(), 1, "{files:?}");
    let line = std::fs::read_to_string(&files[0]).unwrap();
    let claim: Value = serde_json::from_str(line.lines().next().unwrap()).unwrap();
    assert_eq!(claim["content"]["attribution"]["author"], "alice");
    assert_eq!(claim["content"]["attribution"]["client"], "cli");
    assert_eq!(claim["content"]["source"], "human_decision");
    assert_eq!(claim["content"]["value"]["name"], "entry_main");

    project.succeed(&["undo", "--sequence", &sequence]);
    let after = json(&project.succeed(&annotations));
    assert_eq!(after["nameState"], "PRIMARY_NAME_STATE_ABSENT", "{after}");
    assert_eq!(project.entity_files().len(), 0);
}

#[test]
fn a_comment_by_a_model_carries_the_model_and_the_decision_origin_of_the_command_line() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let address = text_address();
    project.succeed(&[
        "--client",
        "agent",
        "--author",
        "bob",
        "--model",
        "model-test",
        "--decision-origin",
        "llm",
        "comment-address",
        "--element-input",
        &input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &address,
        "--text",
        "prologue of the entry",
    ]);

    let files = project.entity_files();
    assert_eq!(files.len(), 1, "{files:?}");
    let text = std::fs::read_to_string(&files[0]).unwrap();
    let claim: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(claim["content"]["source"], "llm_decision", "{claim}");
    assert_eq!(claim["content"]["attribution"]["client"], "agent");
    assert_eq!(claim["content"]["attribution"]["author"], "bob");
    assert_eq!(
        claim["content"]["attribution"]["llm"]["model"],
        "model-test"
    );
}

#[test]
fn the_tracking_level_of_the_command_line_decides_how_much_attribution_the_claim_keeps() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let address = text_address();
    project.succeed(&[
        "--tracking-level",
        "minimal",
        "--author",
        "alice",
        "comment-address",
        "--element-input",
        &input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &address,
        "--text",
        "kept short",
    ]);

    let files = project.entity_files();
    let text = std::fs::read_to_string(&files[0]).unwrap();
    let claim: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(
        claim["content"]["attribution"]["level"], "minimal",
        "{claim}"
    );
    assert!(
        claim["content"]["attribution"]["author"].is_null(),
        "{claim}"
    );
}
