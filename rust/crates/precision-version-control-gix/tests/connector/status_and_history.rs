//! The status of the project tree and the history with its parsed attribution.

use precision_attribution::TrackingLevel;
use precision_version_control::{Capability, VersionControl};

use crate::common::{TestRepository, populate};

#[test]
fn a_repository_without_commit_has_no_tip_and_no_history() {
    isolate!();
    let repository = TestRepository::new();
    assert_eq!(repository.connector.tip().unwrap(), None);
    assert_eq!(repository.connector.history(10).unwrap(), []);
}

#[test]
fn before_the_first_checkpoint_every_project_file_is_changed() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);

    let status = repository.connector.status().unwrap();

    assert!(!status.is_clean());
    assert!(
        status
            .changed()
            .contains(&"precision/project.json".to_owned())
    );
}

#[test]
fn right_after_a_checkpoint_the_tree_is_clean() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    repository.checkpoint(&repository.request());

    assert!(repository.connector.status().unwrap().is_clean());
}

#[test]
fn modified_added_and_deleted_files_are_listed_sorted() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    repository.checkpoint(&repository.request());
    repository.write("precision/project.json", "{\"format\":\"changed\"}\n");
    repository.write(
        "precision/entities/runtime_image/000000000040/9000.jsonl",
        "{}\n",
    );
    repository.remove("precision/entities/runtime_image/000000000040/1000.jsonl");

    let status = repository.connector.status().unwrap();

    assert_eq!(
        status.changed(),
        [
            "precision/entities/runtime_image/000000000040/1000.jsonl",
            "precision/entities/runtime_image/000000000040/9000.jsonl",
            "precision/project.json",
        ]
    );
}

#[test]
fn the_history_lists_the_commits_from_the_tip_with_their_attribution() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let first = repository.checkpoint(&repository.request_at(TrackingLevel::Complete, 1, 2));
    repository.write("precision/project.json", "{\"format\":\"0.0.0\",\"n\":2}\n");
    let second = repository.checkpoint(&repository.request_at(TrackingLevel::Minimal, 3, 3));

    let history = repository.connector.history(10).unwrap();

    let ids: Vec<_> = history.iter().map(|summary| summary.id().clone()).collect();
    assert_eq!(ids, [second.commit().clone(), first.commit().clone()]);
    assert_eq!(history[0].parents(), [first.commit().clone()]);
    assert_eq!(history[0].trailers().model(), None);
    assert_eq!(history[0].trailers().client(), Some("mcp"));
    assert_eq!(
        history[0].trailers().journal_span().unwrap().to_string(),
        "3-3"
    );
    assert_eq!(history[1].trailers().model(), Some("model-test"));
    assert_eq!(repository.connector.history(1).unwrap().len(), 1);
}

#[test]
fn the_connector_declares_what_it_can_do_and_not_what_it_cannot() {
    isolate!();
    let repository = TestRepository::new();
    let capabilities = repository.connector.capabilities();

    for provided in [
        Capability::Commit,
        Capability::History,
        Capability::Status,
        Capability::Hooks,
        Capability::Signing,
        Capability::MergeDriver,
    ] {
        assert!(capabilities.has(provided), "{provided}");
    }
    assert!(!capabilities.has(Capability::Push));
    assert!(!capabilities.has(Capability::Fetch));
}
