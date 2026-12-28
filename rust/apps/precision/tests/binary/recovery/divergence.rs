//! Decisions about a saved edit made while a recorded command was waiting for publication.

use std::fs;
use std::path::PathBuf;

use serde_json::Value;

use super::{FIRST_ADDRESS, comment, die_during_a_change, element};
use crate::support::{BinaryProject, DaemonProcess, stderr};

const PENDING: &str = "journal-committed-before-materialization";
const EXTERNAL: &[u8] = b"a manual version\n";
const LATER: &[u8] = b"a later save\n";

fn interrupted_edit() -> (BinaryProject, String, PathBuf) {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let before = project.entity_files();
    comment(&project, &input, FIRST_ADDRESS, "original comment");
    let mut files = project.entity_files();
    files.retain(|file| !before.contains(file));
    let [path] = files.as_slice() else {
        panic!("one changed entity expected, found {files:?}");
    };
    die_during_a_change(&project, &input, PENDING, false);
    fs::write(path, EXTERNAL).unwrap();
    (project, input, path.clone())
}

fn review(project: &BinaryProject) -> Value {
    let review: Value = serde_json::from_str(&project.succeed(&["recover-files"])).unwrap();
    let [file] = review["files"].as_array().unwrap().as_slice() else {
        panic!("one pending file expected, got {review}");
    };
    assert!(file["tree"].is_string());
    assert!(file["recorded"].is_string());
    assert_ne!(file["tree"], file["recorded"]);
    assert_eq!(review["state"], "pending");
    assert!(review["reviewed"].is_string());
    review
}

#[test]
fn a_person_can_compare_and_restore_the_recorded_change_while_the_editor_keeps_saving() {
    let (project, input, path) = interrupted_edit();
    let refused = project.run(&["status"]);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("recover-files"),
        "{}",
        stderr(&refused)
    );
    let first = review(&project);
    let resolve = |token: &str| {
        project.run(&[
            "recover-files",
            "--reviewed",
            token,
            "--choice",
            "keep-recorded",
        ])
    };

    fs::write(&path, LATER).unwrap();
    let stale = resolve(first["reviewed"].as_str().unwrap());
    assert!(!stale.status.success());
    assert_eq!(fs::read(&path).unwrap(), LATER);
    let current = review(&project);
    assert_ne!(first["reviewed"], current["reviewed"]);
    let resolved = resolve(current["reviewed"].as_str().unwrap());
    assert!(resolved.status.success(), "{}", stderr(&resolved));
    let result: Value = serde_json::from_slice(&resolved.stdout).unwrap();
    assert_eq!(result["state"], "resolved");
    let kept = result["kept"][0].as_str().unwrap();
    assert_eq!(fs::read(kept).unwrap(), LATER);
    let mut annotations = vec!["annotations"];
    annotations.extend_from_slice(&element(&input, FIRST_ADDRESS));
    let result = project.succeed(&annotations);
    assert!(result.contains("first comment"), "{result}");
    assert_eq!(fs::read(kept).unwrap(), LATER);
}

#[test]
fn the_next_normal_opening_imports_the_working_version_when_the_person_keeps_it() {
    let (project, input, path) = interrupted_edit();
    let editor = project.clone_project();
    comment(&editor, &input, FIRST_ADDRESS, "other edit");
    let edit = fs::read(
        editor
            .root()
            .join(path.strip_prefix(project.root()).unwrap()),
    )
    .unwrap();
    fs::write(&path, &edit).unwrap();

    let pending = review(&project);
    let id = pending["reviewed"].as_str().unwrap();
    let record = project.succeed(&["recover-files", "--reviewed", id, "--choice", "keep-tree"]);
    let record: Value = serde_json::from_str(&record).unwrap();
    assert_eq!(record["kept"], serde_json::json!([]));
    assert_eq!(fs::read(&path).unwrap(), edit);
    let mut annotations = vec!["annotations"];
    annotations.extend_from_slice(&element(&input, FIRST_ADDRESS));
    let result = project.succeed(&annotations);
    assert!(result.contains("other edit"), "{result}");
    assert_eq!(fs::read(&path).unwrap(), edit);
    let clear: Value = serde_json::from_str(&project.succeed(&["recover-files"])).unwrap();
    assert_eq!(clear["state"], "clear");
}

#[test]
fn an_agent_can_inspect_non_text_bytes_but_cannot_apply_a_choice() {
    let (project, _, path) = interrupted_edit();
    let binary = [0xff, 0x00, 0x1b];
    fs::write(&path, binary).unwrap();
    let mut args = vec![
        "--decision-origin",
        "llm",
        "--model",
        "test-model",
        "recover-files",
    ];
    let pending: Value = serde_json::from_str(&project.succeed(&args)).unwrap();
    assert_eq!(pending["files"][0]["tree"], serde_json::json!(binary));
    let reviewed = pending["reviewed"].as_str().unwrap();
    args.extend_from_slice(&["--reviewed", reviewed, "--choice", "keep-recorded"]);
    let refused = project.run(&args);
    assert!(!refused.status.success());
    assert!(stderr(&refused).contains("person"), "{}", stderr(&refused));
    assert_eq!(fs::read(&path).unwrap(), binary);
    let again: Value = serde_json::from_str(&project.succeed(&["recover-files"])).unwrap();
    assert_eq!(again, pending);
}

#[test]
fn local_inspection_respects_the_daemon_lock_and_never_opens_in_client_mode() {
    let project = BinaryProject::new();
    let client = project.run(&["--mode", "client", "recover-files"]);
    assert!(!client.status.success());
    assert!(
        stderr(&client).contains("exclusive local access"),
        "{}",
        stderr(&client)
    );
    let daemon = DaemonProcess::start(&project, &[]);
    let held = project.run(&["recover-files"]);
    assert!(!held.status.success());
    assert!(
        stderr(&held).contains("exclusive local access"),
        "{}",
        stderr(&held)
    );
    drop(daemon);
    let clear: Value = serde_json::from_str(&project.succeed(&["recover-files"])).unwrap();
    assert_eq!(clear["state"], "clear");
}

#[test]
fn specifying_only_half_of_a_choice_never_reaches_a_project() {
    let project = BinaryProject::unopened();
    for args in [
        ["recover-files", "--choice", "keep-tree"],
        ["recover-files", "--reviewed", &"0".repeat(64)],
    ] {
        let refusal = project.run(&args);
        assert!(!refusal.status.success());
        assert!(
            stderr(&refusal).contains("required"),
            "{}",
            stderr(&refusal)
        );
    }
    assert!(fs::read_dir(project.root()).unwrap().next().is_none());
}

#[test]
fn inspection_shows_a_save_displaced_by_an_interrupted_exchange_without_moving_it() {
    let (project, _, path) = interrupted_edit();
    let pending = review(&project);
    let recorded = pending["files"][0]["recorded"].as_str().unwrap();
    let mut name = path.as_os_str().to_owned();
    name.push(".precision-exchanged");
    let spare = PathBuf::from(name);
    fs::rename(&path, &spare).unwrap();
    fs::write(&path, recorded).unwrap();

    let compared = review(&project);
    assert_eq!(
        compared["files"][0]["tree"].as_str().unwrap().as_bytes(),
        EXTERNAL
    );
    assert_eq!(compared["files"][0]["recorded"], recorded);
    assert_eq!(fs::read(&path).unwrap(), recorded.as_bytes());
    assert_eq!(fs::read(&spare).unwrap(), EXTERNAL);

    project.succeed(&[
        "recover-files",
        "--reviewed",
        compared["reviewed"].as_str().unwrap(),
        "--choice",
        "keep-tree",
    ]);
    assert_eq!(fs::read(path).unwrap(), EXTERNAL);
    assert!(!spare.exists());
}
