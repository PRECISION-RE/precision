//! The state of the project and its checkpoint through the Connect codec, and the parity of the contract with the
//! handlers.

use precision_contract::precision::project::v1::{
    CheckpointRequest, GetStatusRequest, GitOperation, TrackingLevel,
};
use precision_registry::OperationRegistry;

use crate::support::{Harness, code_reference, human};

#[tokio::test]
async fn a_new_project_reports_an_empty_status() {
    let harness = Harness::new();

    let status = harness
        .project()
        .get_status(GetStatusRequest::default())
        .await
        .unwrap()
        .into_owned();

    assert_eq!(
        status.tracking_level.as_known(),
        Some(TrackingLevel::TRACKING_LEVEL_COMPLETE)
    );
    assert!(status.versioning_enabled);
    assert_eq!(status.journal_sequence, None);
    assert_eq!(status.branch_tip, None);
    assert!(!status.checkpoint_pending);
    assert_eq!(status.inputs.len(), 0);
}

#[tokio::test]
async fn changes_make_a_checkpoint_pending_and_the_checkpoint_moves_the_branch() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    harness
        .annotation(&who)
        .rename_function(
            precision_contract::precision::annotation::v1::RenameFunctionRequest {
                element: code_reference(&input).into(),
                new_name: "entry".to_owned(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let pending = harness
        .project()
        .get_status(GetStatusRequest::default())
        .await
        .unwrap()
        .into_owned();

    let checkpoint = harness
        .project()
        .checkpoint(CheckpointRequest::default())
        .await
        .unwrap()
        .into_owned();
    let after = harness
        .project()
        .get_status(GetStatusRequest::default())
        .await
        .unwrap()
        .into_owned();

    assert!(pending.checkpoint_pending);
    assert_eq!(pending.inputs, [input]);
    let revision = checkpoint.revision.expect("changes were waiting");
    assert_eq!(after.branch_tip, Some(revision));
    assert!(!after.checkpoint_pending);
    assert_eq!(checkpoint.first_sequence, Some(1));
    assert_eq!(checkpoint.last_sequence, after.journal_sequence);
}

#[tokio::test]
async fn a_checkpoint_with_nothing_waiting_names_no_revision() {
    let harness = Harness::new();

    let checkpoint = harness
        .project()
        .checkpoint(CheckpointRequest::default())
        .await
        .unwrap()
        .into_owned();

    assert_eq!(checkpoint.revision, None);
    assert_eq!(checkpoint.first_sequence, None);
}

#[test]
fn every_operation_of_the_registry_has_a_handler() {
    let harness = Harness::new();
    let registry = OperationRegistry::embedded().unwrap();

    let unserved = harness.api.unserved(&registry);

    assert_eq!(unserved, Vec::<String>::new());
    assert_eq!(
        registry.len(),
        precision_fixtures::OPERATION_REQUIREMENTS.len()
    );
    for required in precision_fixtures::OPERATION_REQUIREMENTS {
        let operation = registry.by_full_name(required.method).unwrap();
        assert_eq!(operation.path(), required.path);
        assert_eq!(operation.cli_name(), required.cli_name);
    }
}

#[tokio::test]
async fn a_checkpoint_during_a_merge_names_the_merge_that_postponed_it() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let request =
        |name: &str| precision_contract::precision::annotation::v1::RenameFunctionRequest {
            element: code_reference(&input).into(),
            new_name: name.to_owned(),
            ..Default::default()
        };
    harness
        .annotation(&who)
        .rename_function(request("entry"))
        .await
        .unwrap();
    harness
        .project()
        .checkpoint(CheckpointRequest::default())
        .await
        .unwrap();
    let root = harness.directory.root().to_path_buf();
    let git = |arguments: &[&str]| {
        let output = std::process::Command::new("git")
            .args(arguments)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["branch", "side"]);
    git(&["checkout", "-q", "side"]);
    std::fs::write(root.join("side.txt"), "side\n").unwrap();
    git(&["add", "side.txt"]);
    git(&["commit", "-q", "-m", "side"]);
    git(&["checkout", "-q", "-"]);
    git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    harness
        .annotation(&who)
        .rename_function(request("renamed"))
        .await
        .unwrap();

    let checkpoint = harness
        .project()
        .checkpoint(CheckpointRequest::default())
        .await
        .unwrap()
        .into_owned();
    let status = harness
        .project()
        .get_status(GetStatusRequest::default())
        .await
        .unwrap()
        .into_owned();
    git(&["merge", "--abort"]);

    assert_eq!(checkpoint.revision, None);
    assert_eq!(
        checkpoint
            .postponed_by
            .and_then(|operation| operation.as_known()),
        Some(GitOperation::GIT_OPERATION_MERGE)
    );
    assert_eq!(
        status
            .git_operation
            .and_then(|operation| operation.as_known()),
        Some(GitOperation::GIT_OPERATION_MERGE)
    );
}
