use std::error::Error;
use std::fs;
use std::ops::ControlFlow;

use precision_version_control::{RevisionId, VersionControl, VersionControlError};

use super::common::{commit, raw_object, repository};
use crate::common::{loose_object, make_writable};

#[test]
fn missing_and_malformed_commits_never_report_a_complete_walk() {
    isolate!();
    let (repository, base) = repository();
    let unknown = RevisionId::new("a".repeat(40)).unwrap();
    let missing_parent = commit(&repository, std::slice::from_ref(&base), "missing parent");
    let tip = commit(&repository, &[base.clone(), missing_parent.clone()], "tip");
    let path = loose_object(repository.root(), missing_parent.as_str());
    make_writable(&path);
    fs::remove_file(path).unwrap();
    for revision in [&unknown, &tip] {
        let error = repository
            .connector
            .walk_merge_history(revision, &mut |_| ControlFlow::Continue(()))
            .unwrap_err();
        assert!(error.source().is_some());
    }
    let invalid_assertion = commit(
        &repository,
        &[base],
        "checkpoint\n\nPrecision-Evaluated: invalid",
    );
    assert!(matches!(
        repository
            .connector
            .walk_merge_history(&invalid_assertion, &mut |_| ControlFlow::Continue(())),
        Err(VersionControlError::MalformedEvaluatedRevision { .. })
    ));
    let tree = repository.git_output(&["rev-parse", "HEAD^{tree}"]);
    for (author, message) in [
        (
            b"Author <author@example.test> invalid +0000".as_slice(),
            b"message".as_slice(),
        ),
        (
            b"Author <author@example.test> 1700000000 +0000".as_slice(),
            b"invalid \xff".as_slice(),
        ),
        (
            b"Author \xff <author@example.test> 1700000000 +0000".as_slice(),
            b"message".as_slice(),
        ),
    ] {
        let mut bytes = format!("tree {}\nauthor ", tree.trim()).into_bytes();
        bytes.extend_from_slice(author);
        bytes.extend_from_slice(
            b"\ncommitter Committer <committer@example.test> 1700000001 +0000\n\n",
        );
        bytes.extend_from_slice(message);
        let malformed = raw_object(&repository, "commit", &bytes);
        let metadata_error = repository
            .connector
            .commit_metadata(&malformed)
            .unwrap_err();
        assert!(metadata_error.source().is_some());
        let walk_error = repository
            .connector
            .walk_merge_history(&malformed, &mut |_| ControlFlow::Continue(()))
            .unwrap_err();
        assert!(walk_error.source().is_some());
    }
}

#[test]
fn a_shallow_frontier_is_incomplete_until_an_exact_certificate_covers_it() {
    isolate!();
    let (repository, base) = repository();
    let first = commit(&repository, std::slice::from_ref(&base), "first");
    let second = commit(&repository, std::slice::from_ref(&base), "second");
    let merge = commit(&repository, &[first, second], "merge");
    let frontier = commit(&repository, std::slice::from_ref(&merge), "frontier");
    fs::write(
        repository.root().join(".git/shallow"),
        format!("{frontier}\n"),
    )
    .unwrap();
    assert!(
        matches!(repository.connector.walk_merge_history(&frontier, &mut |_| ControlFlow::Continue(())), Err(VersionControlError::HistoricalAncestryTruncated { revision }) if revision == frontier)
    );
    let certified = commit(
        &repository,
        std::slice::from_ref(&frontier),
        &format!("checkpoint\n\nPrecision-Evaluated: {frontier}"),
    );
    let mut visited = Vec::new();
    assert_eq!(
        repository
            .connector
            .walk_merge_history(&certified, &mut |id| {
                visited.push(id.clone());
                ControlFlow::Continue(())
            })
            .unwrap(),
        ControlFlow::Continue(())
    );
    assert_eq!(visited, []);
}

#[test]
fn historical_files_admit_the_header_before_a_damaged_large_blob_body() {
    isolate!();
    let (repository, _) = repository();
    repository.write("precision/large", &"x".repeat(1_048_576));
    repository.git_output(&["add", "precision/large"]);
    repository.git_output(&["commit", "-m", "large blob"]);
    let revision = repository.connector.tip().unwrap().unwrap();
    let blob = repository.git_output(&["rev-parse", "HEAD:precision/large"]);
    let path = loose_object(repository.root(), blob.trim());
    make_writable(&path);
    assert!(fs::metadata(&path).unwrap().len() > 128);
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_len(128)
        .unwrap();
    assert!(matches!(
        repository
            .connector
            .read_project_file(&revision, "precision/large", 8),
        Err(VersionControlError::HistoricalFileTooLarge {
            actual_bytes: 1_048_576,
            limit_bytes: 8,
            ..
        })
    ));
    assert!(
        repository
            .connector
            .read_project_file(&revision, "precision/large", 1_048_576)
            .is_err()
    );
}

#[test]
fn historical_reads_refuse_links_trees_submodules_and_missing_blobs() {
    isolate!();
    let (repository, base) = repository();
    let blob = repository.git_output(&["rev-parse", "HEAD:precision/project.json"]);
    for (mode, object, path) in [
        ("120000", blob.trim(), "precision/link"),
        ("160000", base.as_str(), "precision/submodule"),
        ("100755", blob.trim(), "precision/executable"),
    ] {
        repository.git_output(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("{mode},{object},{path}"),
        ]);
    }
    repository.git_output(&["commit", "-m", "special entries"]);
    let revision = repository.connector.tip().unwrap().unwrap();
    for (path, mode) in [
        ("precision/link", 0o120_000),
        ("precision/submodule", 0o160_000),
        ("precision/entities", 0o40000),
    ] {
        assert!(
            matches!(repository.connector.read_project_file(&revision, path, 100), Err(VersionControlError::HistoricalFileKind { mode: found, .. }) if found == mode),
            "{path}"
        );
    }
    assert!(
        repository
            .connector
            .read_project_file(&revision, "precision/executable", 100)
            .unwrap()
            .is_some()
    );
    let path = loose_object(repository.root(), blob.trim());
    make_writable(&path);
    fs::remove_file(path).unwrap();
    let error = repository
        .connector
        .read_project_file(&revision, "precision/executable", 100)
        .unwrap_err();
    assert!(error.source().is_some());
}
