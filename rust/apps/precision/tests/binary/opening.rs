use crate::opening_fixtures::{
    assert_admitted_facts, assert_opening_refusal, prepare_opening_refusals,
};
use crate::support::{BinaryProject, DaemonProcess, stderr};

#[test]
fn direct_opening_warns_and_preserves_good_indexed_and_external_sibling_claims() {
    let project = BinaryProject::new();
    let input = prepare_opening_refusals(&project);
    let output = project.run(&["status"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_opening_refusal(&stderr(&output));
    serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap();
    assert_admitted_facts(&project, &input);
}

#[test]
fn init_reports_recoverable_refusals_without_claiming_an_empty_project() {
    let project = BinaryProject::new();
    let input = prepare_opening_refusals(&project);
    let output = project.run(&["init"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_opening_refusal(&stderr(&output));
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("found the project")
    );
    assert_admitted_facts(&project, &input);
}

#[test]
fn daemon_admission_warns_while_serving_retained_and_imported_facts() {
    let project = BinaryProject::new();
    let input = prepare_opening_refusals(&project);
    let daemon = DaemonProcess::start(&project, &[]);
    assert_admitted_facts(&project, &input);
    let diagnostics = daemon.stop_with_stderr();
    assert_opening_refusal(&diagnostics);
}
