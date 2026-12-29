//! The gates run on the workspace this task runner belongs to.

use std::path::Path;

use xtask::{BindingsRegisterGate, CargoRunner, DenyPolicy, PurityProbe, WorkspaceFiles};

fn workspace_files() -> WorkspaceFiles {
    WorkspaceFiles::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

#[test]
fn the_deny_policy_names_both_probed_targets() {
    let policy = DenyPolicy::read(&workspace_files().deny_policy()).unwrap();
    assert_eq!(
        policy.targets(),
        ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]
    );
}

#[test]
fn the_compiled_graph_holds_no_banned_crate_on_any_target() {
    let files = workspace_files();
    let runner = CargoRunner::from_environment();
    let report = PurityProbe::new(&files, &runner).run().unwrap();
    assert!(report.passed(), "{report}");
}

#[test]
fn no_workspace_member_depends_directly_on_a_binding_crate_it_is_not_listed_for() {
    let files = workspace_files();
    let runner = CargoRunner::from_environment();
    let report = BindingsRegisterGate::new(&files, &runner).run().unwrap();
    assert!(report.passed(), "{report}");
}
