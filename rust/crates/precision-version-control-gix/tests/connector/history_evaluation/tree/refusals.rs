use std::error::Error;
use std::fs;
use std::ops::ControlFlow;

use precision_version_control::{RevisionId, VersionControl, VersionControlError};

use super::super::common::{commit_tree, raw_object};
use super::common::{project_commit, tree};
use crate::common::{TestRepository, loose_object, make_writable};

#[test]
fn a_non_tree_project_root_is_a_typed_refusal_before_any_callback() {
    isolate!();
    let repository = TestRepository::new();
    let blob = raw_object(&repository, "blob", b"root body");
    let empty = tree(&repository, &[]);
    let commit = commit_tree(&repository, empty.as_str(), &[], "submodule");
    for (mode, object) in [(0o100_644, &blob), (0o120_000, &blob), (0o160_000, &commit)] {
        let root = tree(&repository, &[(mode, b"precision", object)]);
        let revision = commit_tree(&repository, root.as_str(), &[], "bad project root");
        let mut called = false;
        let error = repository
            .connector
            .walk_project_tree(&revision, &mut |_| {
                called = true;
                ControlFlow::Continue(())
            })
            .unwrap_err();
        assert!(!called);
        assert!(
            matches!(error, VersionControlError::HistoricalProjectRootKind { revision: found, mode: found_mode } if found == revision && found_mode == mode)
        );
    }
}

#[test]
fn links_and_gitlinks_inside_the_project_are_never_reported_as_regular_files() {
    isolate!();
    let repository = TestRepository::new();
    let blob = raw_object(&repository, "blob", b"target");
    let empty = tree(&repository, &[]);
    let commit = commit_tree(&repository, empty.as_str(), &[], "submodule");
    for (mode, object) in [(0o120_000, &blob), (0o160_000, &commit)] {
        let project = tree(&repository, &[(mode, b"special", object)]);
        let revision = project_commit(&repository, &project);
        let mut called = false;
        let error = repository
            .connector
            .walk_project_tree(&revision, &mut |_| {
                called = true;
                ControlFlow::Continue(())
            })
            .unwrap_err();
        assert!(!called);
        assert!(
            matches!(error, VersionControlError::HistoricalFileKind { revision: found, path, mode: found_mode } if found == revision && path == "precision/special" && found_mode == mode)
        );
    }
}

#[test]
fn invalid_encoded_file_and_directory_names_retain_exact_bytes_and_source() {
    isolate!();
    let repository = TestRepository::new();
    let blob = raw_object(&repository, "blob", b"body");
    let empty = tree(&repository, &[]);
    for (mode, object) in [(0o100_644, &blob), (0o40000, &empty)] {
        let project = tree(&repository, &[(mode, b"bad\xff", object)]);
        let revision = project_commit(&repository, &project);
        let error = repository
            .connector
            .walk_project_tree(&revision, &mut |_| ControlFlow::Continue(()))
            .unwrap_err();
        assert!(error.source().is_some());
        assert!(
            matches!(error, VersionControlError::HistoricalPathEncoding { revision: found, path, source } if found == revision && path == b"precision/bad\xff" && source.valid_up_to() == b"precision/bad".len())
        );
    }
}

#[test]
fn every_raw_tree_name_must_be_one_canonical_component() {
    isolate!();
    let repository = TestRepository::new();
    let blob = raw_object(&repository, "blob", b"body");
    let empty = tree(&repository, &[]);
    for name in [b"nested/file".as_slice(), b"", b".", b"..", b"a\\b"] {
        for (mode, object) in [(0o100_644, &blob), (0o40000, &empty)] {
            let project = tree(&repository, &[(mode, name, object)]);
            let revision = project_commit(&repository, &project);
            let mut called = false;
            let outcome = repository.connector.walk_project_tree(&revision, &mut |_| {
                called = true;
                ControlFlow::Continue(())
            });
            assert!(
                matches!(
                    outcome,
                    Err(VersionControlError::HistoricalPathRefused { .. })
                ),
                "{name:?} mode={mode:o}: {outcome:?}"
            );
            assert!(!called);
        }
    }
}

#[test]
fn missing_or_malformed_tree_objects_never_report_success_and_keep_the_cause() {
    isolate!();
    let repository = TestRepository::new();
    let missing = RevisionId::new("a".repeat(40)).unwrap();
    let malformed = raw_object(&repository, "tree", b"malformed tree");
    let blob = raw_object(&repository, "blob", b"a blob is not a tree");
    for object in [&missing, &malformed, &blob] {
        let revision = project_commit(&repository, object);
        let mut called = false;
        let error = repository
            .connector
            .walk_project_tree(&revision, &mut |_| {
                called = true;
                ControlFlow::Continue(())
            })
            .unwrap_err();
        assert!(!called);
        assert!(error.source().is_some());
        let project = tree(&repository, &[(0o40000, b"nested", object)]);
        let nested = project_commit(&repository, &project);
        let error = repository
            .connector
            .walk_project_tree(&nested, &mut |_| ControlFlow::Continue(()))
            .unwrap_err();
        assert!(error.source().is_some());
    }
    let error = repository
        .connector
        .walk_project_tree(&missing, &mut |_| ControlFlow::Continue(()))
        .unwrap_err();
    assert!(error.source().is_some());
}

#[test]
fn a_typed_entry_refusal_after_valid_visits_does_not_become_a_complete_walk() {
    isolate!();
    let repository = TestRepository::new();
    let blob = raw_object(&repository, "blob", b"body");
    let project = tree(
        &repository,
        &[(0o100_644, b"a", &blob), (0o120_000, b"b", &blob)],
    );
    let revision = project_commit(&repository, &project);
    let mut visited = Vec::new();
    let error = repository
        .connector
        .walk_project_tree(&revision, &mut |file| {
            visited.push(file.path().to_owned());
            ControlFlow::Continue(())
        })
        .unwrap_err();
    assert_eq!(visited, ["precision/a"]);
    assert!(
        matches!(error, VersionControlError::HistoricalFileKind { path, mode: 0o120_000, .. } if path == "precision/b")
    );
}

#[test]
fn caller_stop_precedes_a_later_unreadable_subtree_without_claiming_completion() {
    isolate!();
    let repository = TestRepository::new();
    let blob = raw_object(&repository, "blob", b"body");
    let missing = RevisionId::new("a".repeat(40)).unwrap();
    let project = tree(
        &repository,
        &[(0o100_644, b"a", &blob), (0o40000, b"b", &missing)],
    );
    let revision = project_commit(&repository, &project);
    let mut visited = Vec::new();
    let stopped = repository
        .connector
        .walk_project_tree(&revision, &mut |file| {
            visited.push(file.path().to_owned());
            ControlFlow::Break(())
        })
        .unwrap();
    assert_eq!(visited, ["precision/a"]);
    assert_eq!(stopped.root(), Some(&project));
    assert_eq!(stopped.completion(), ControlFlow::Break(()));
    let error = repository
        .connector
        .walk_project_tree(&revision, &mut |_| ControlFlow::Continue(()))
        .unwrap_err();
    assert!(error.source().is_some());
}

#[test]
fn descriptor_traversal_never_loads_blob_bodies_and_content_reads_keep_their_admission() {
    isolate!();
    let repository = TestRepository::new();
    let blob = raw_object(&repository, "blob", b"body");
    let project = tree(&repository, &[(0o100_644, b"file", &blob)]);
    let revision = project_commit(&repository, &project);
    let path = loose_object(repository.root(), blob.as_str());
    make_writable(&path);
    fs::remove_file(path).unwrap();
    let mut visited = Vec::new();
    let walk = repository
        .connector
        .walk_project_tree(&revision, &mut |file| {
            visited.push(file.clone());
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(walk.completion(), ControlFlow::Continue(()));
    assert_eq!(visited.len(), 1);
    assert_eq!(visited[0].blob(), &blob);
    let error = repository
        .connector
        .read_project_file(&revision, visited[0].path(), 4)
        .unwrap_err();
    assert!(error.source().is_some());
}
