use std::ops::ControlFlow;

use precision_version_control::{HistoricalProjectFile, VersionControl};

use super::super::common::{commit_tree, raw_object, repository};
use super::common::{project_commit, tree};
use crate::common::TestRepository;

#[test]
fn historical_tree_streams_nested_files_in_git_order_with_exact_blob_identities() {
    isolate!();
    let repository = TestRepository::new();
    let first = raw_object(&repository, "blob", b"sole historical claim\n");
    let second = raw_object(&repository, "blob", b"");
    let nested = tree(&repository, &[(0o100_644, "é.jsonl".as_bytes(), &first)]);
    let project = tree(
        &repository,
        &[
            (0o40000, b"entities", &nested),
            (0o100_755, b"project.json", &second),
        ],
    );
    let revision = project_commit(&repository, &project);
    let expected = [
        HistoricalProjectFile::builder()
            .path("precision/entities/é.jsonl")
            .blob(first)
            .build(),
        HistoricalProjectFile::builder()
            .path("precision/project.json")
            .blob(second)
            .build(),
    ];
    let connector: &dyn VersionControl = &repository.connector;
    for _ in 0..2 {
        let mut visited = Vec::new();
        let walk = connector
            .walk_project_tree(&revision, &mut |file| {
                visited.push(file.clone());
                ControlFlow::Continue(())
            })
            .unwrap();
        assert_eq!(walk.root(), Some(&project));
        assert_eq!(walk.completion(), ControlFlow::Continue(()));
        assert_eq!(visited, expected);
    }
    assert_eq!(
        connector
            .read_project_file(&revision, expected[0].path(), 100)
            .unwrap(),
        Some(b"sole historical claim\n".to_vec())
    );
    assert_eq!(
        connector
            .read_project_file(&revision, expected[1].path(), 0)
            .unwrap(),
        Some(Vec::new())
    );
}

#[test]
fn a_deleted_historical_path_is_enumerated_after_head_index_and_disk_move() {
    isolate!();
    let (repository, revision) = repository();
    let path = "precision/entities/runtime_image/000000000040/1000.jsonl";
    let expected_blob = repository.git_output(&["rev-parse", &format!("{revision}:{path}")]);
    repository.git_output(&["rm", path]);
    repository.git_output(&["commit", "-m", "remove sole historical claim"]);
    repository.write("precision/project.json", "uncommitted different tree");
    repository.git_output(&["add", "precision/project.json"]);
    let mut visited = Vec::new();
    let walk = repository
        .connector
        .walk_project_tree(&revision, &mut |file| {
            visited.push(file.clone());
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(walk.completion(), ControlFlow::Continue(()));
    let deleted = visited.iter().find(|file| file.path() == path).unwrap();
    assert_eq!(deleted.blob().as_str(), expected_blob.trim());
    assert_eq!(
        repository
            .connector
            .read_project_file(&revision, path, 100)
            .unwrap(),
        Some(b"{\"record\":1}\n".to_vec())
    );
    let tip = repository.connector.tip().unwrap().unwrap();
    let mut current_paths = Vec::new();
    repository
        .connector
        .walk_project_tree(&tip, &mut |file| {
            current_paths.push(file.path().to_owned());
            ControlFlow::Continue(())
        })
        .unwrap();
    assert!(!current_paths.iter().any(|current| current == path));
}

#[test]
fn unrelated_changes_alter_the_commit_tree_but_preserve_project_tree_equality() {
    isolate!();
    let (repository, revision) = repository();
    repository.write("outside.txt", "outside project");
    repository.git_output(&["add", "outside.txt"]);
    repository.git_output(&["commit", "-m", "outside change"]);
    let tip = repository.connector.tip().unwrap().unwrap();
    let first = repository
        .connector
        .walk_project_tree(&revision, &mut |_| ControlFlow::Continue(()))
        .unwrap();
    let second = repository
        .connector
        .walk_project_tree(&tip, &mut |_| ControlFlow::Continue(()))
        .unwrap();
    assert_eq!(first.root(), second.root());
    assert_ne!(
        repository
            .connector
            .commit_metadata(&revision)
            .unwrap()
            .tree(),
        repository.connector.commit_metadata(&tip).unwrap().tree()
    );
    repository.assert_sound_and_clean();
}

#[test]
fn an_absent_root_and_an_empty_root_have_distinct_identities_and_complete_walks() {
    isolate!();
    let repository = TestRepository::new();
    let empty = tree(&repository, &[]);
    let absent = commit_tree(&repository, empty.as_str(), &[], "absent project");
    let present = project_commit(&repository, &empty);
    for (revision, root) in [(&absent, None), (&present, Some(&empty))] {
        let mut called = false;
        let walk = repository
            .connector
            .walk_project_tree(revision, &mut |_| {
                called = true;
                ControlFlow::Break(())
            })
            .unwrap();
        assert!(!called);
        assert_eq!(walk.root(), root);
        assert_eq!(walk.completion(), ControlFlow::Continue(()));
    }
}

#[test]
fn stopping_on_the_first_or_final_file_preserves_identity_and_reports_incomplete() {
    isolate!();
    let repository = TestRepository::new();
    let blob = raw_object(&repository, "blob", b"body");
    let project = tree(
        &repository,
        &[(0o100_644, b"a", &blob), (0o100_644, b"b", &blob)],
    );
    let revision = project_commit(&repository, &project);
    for stop in 1..=2 {
        let mut visited = 0;
        let walk = repository
            .connector
            .walk_project_tree(&revision, &mut |_| {
                visited += 1;
                if visited == stop {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
            .unwrap();
        assert_eq!(visited, stop);
        assert_eq!(walk.root(), Some(&project));
        assert_eq!(walk.completion(), ControlFlow::Break(()));
    }
}
