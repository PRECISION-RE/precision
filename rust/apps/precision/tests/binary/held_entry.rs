//! An entry that a one-shot command records and cannot write is told as recorded, and never as refused.

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::process::Output;

use crate::support::{BinaryProject, stderr, text_address};

/// The share mode that lets others read a file and neither write nor remove it.
const FILE_SHARE_READ: u32 = 0x1;

fn comment(project: &BinaryProject, input: &str, text: &str) -> Output {
    project.run(&[
        "comment-address",
        "--element-input",
        input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &text_address(),
        "--text",
        text,
    ])
}

#[test]
fn a_one_shot_command_whose_entry_waits_is_told_as_recorded_to_its_end() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let first = comment(&project, &input, "first words");
    assert!(first.status.success(), "{}", stderr(&first));
    let file = project
        .entity_files()
        .into_iter()
        .find(|file| fs::read_to_string(file).unwrap().contains("first words"))
        .unwrap();
    let holder = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&file)
        .unwrap();

    let waiting = comment(&project, &input, "second words");

    drop(holder);
    let diagnostics = stderr(&waiting);
    assert_eq!(waiting.status.code(), Some(1), "{diagnostics}");
    assert!(
        diagnostics.contains("do not give it again"),
        "{diagnostics}"
    );
    assert!(
        diagnostics.contains("the next command on the project writes it first"),
        "{diagnostics}"
    );
    assert!(
        diagnostics.contains("no checkpoint was made"),
        "{diagnostics}"
    );
    assert!(
        !diagnostics.contains("this command is not recorded"),
        "{diagnostics}"
    );
    assert!(!diagnostics.contains("before retrying"), "{diagnostics}");
    let status = project.run(&["status"]);
    assert!(status.status.success(), "{}", stderr(&status));
    assert!(fs::read_to_string(&file).unwrap().contains("second words"));
}
