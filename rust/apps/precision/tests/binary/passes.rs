//! Passes: safe mode runs the passes that are asked for, and a pass a dead process left in flight is disabled once.

use precision_operations::FileInFlightRecord;
use precision_pass_host::{InFlightRecord, PassIdentity};

use crate::support::{BinaryProject, stderr};

#[test]
fn safe_mode_runs_the_built_in_pass_that_is_asked_for_and_gives_the_same_answer() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let command = [
        "--output",
        "json",
        "disassemble-linear",
        "--input",
        &input,
        "--section",
        ".text",
    ];
    let normal = project.succeed(&command);

    let mut safe = vec!["--safe-mode"];
    safe.extend_from_slice(&command);
    let in_safe_mode = project.succeed(&safe);

    assert_eq!(normal, in_safe_mode);
}

#[test]
fn a_pass_left_in_flight_by_a_dead_process_is_disabled_at_the_next_start_and_only_there() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let record_path = project.root().join(".precision").join("in-flight.json");
    let record = FileInFlightRecord::new(record_path.clone());
    record
        .begin(&PassIdentity::built_in("linear-disassembly").unwrap())
        .unwrap();
    drop(record);
    let command = [
        "disassemble-linear",
        "--input",
        &input,
        "--section",
        ".text",
    ];

    let first = project.run(&command);
    assert!(!first.status.success());
    assert!(
        stderr(&first).contains("linear-disassembly"),
        "{}",
        stderr(&first)
    );
    assert!(!record_path.exists(), "the start clears the record");

    let second = project.run(&command);
    assert!(second.status.success(), "{}", stderr(&second));
}
