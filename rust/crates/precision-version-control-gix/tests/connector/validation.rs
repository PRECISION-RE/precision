//! The validation of a written checkpoint and the refusal to advance a branch that moved.

use std::fs;

use precision_version_control::{CheckpointFile, VersionControl, VersionControlError};

use crate::common::{TestRepository, loose_object, make_writable, populate};

fn written_checkpoint(repository: &TestRepository) -> precision_version_control::WrittenCheckpoint {
    populate(repository);
    repository
        .connector
        .write_checkpoint(&repository.request())
        .unwrap()
}

#[test]
fn a_complete_checkpoint_validates() {
    isolate!();
    let repository = TestRepository::new();
    let written = written_checkpoint(&repository);
    repository.connector.validate_checkpoint(&written).unwrap();
}

#[test]
fn a_missing_blob_is_found_and_named() {
    isolate!();
    let repository = TestRepository::new();
    let written = written_checkpoint(&repository);
    let blob = repository.git_output(&[
        "hash-object",
        "precision/entities/runtime_image/000000000040/1000.jsonl",
    ]);
    let path = loose_object(repository.root(), blob.trim());
    assert!(
        path.exists(),
        "the connector wrote the blob as a loose object"
    );
    make_writable(&path);
    fs::remove_file(&path).unwrap();

    let error = repository
        .connector
        .validate_checkpoint(&written)
        .unwrap_err();

    let VersionControlError::ObjectUnreadable { object, .. } = error else {
        panic!("an unreadable object expected");
    };
    assert_eq!(object, blob.trim());
}

#[test]
fn a_truncated_object_is_found() {
    isolate!();
    let repository = TestRepository::new();
    let written = written_checkpoint(&repository);
    let path = loose_object(repository.root(), written.tree().as_str());
    make_writable(&path);
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();

    let error = repository
        .connector
        .validate_checkpoint(&written)
        .unwrap_err();

    assert!(matches!(
        error,
        VersionControlError::ObjectUnreadable { .. }
    ));
}

#[test]
fn an_object_that_does_not_hash_to_its_name_is_found() {
    isolate!();
    let repository = TestRepository::new();
    let written = written_checkpoint(&repository);
    let blob = repository.git_output(&["hash-object", "precision/project.json"]);
    let other = repository.git_output(&[
        "hash-object",
        "precision/entities/runtime_image/000000000040/2000.jsonl",
    ]);
    let (target, source) = (
        loose_object(repository.root(), blob.trim()),
        loose_object(repository.root(), other.trim()),
    );
    make_writable(&target);
    fs::copy(source, &target).unwrap();

    let error = repository
        .connector
        .validate_checkpoint(&written)
        .unwrap_err();

    assert!(matches!(
        error,
        VersionControlError::ObjectHashMismatch { ref object } if object == blob.trim()
    ));
}

#[test]
fn a_file_changed_after_the_request_is_not_in_the_commit_and_reads_as_modified() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let request = repository.request();
    repository.write("precision/project.json", "{\"changed\":true}\n");

    let written = repository.connector.write_checkpoint(&request).unwrap();
    repository.connector.validate_checkpoint(&written).unwrap();
    repository.connector.advance(&written).unwrap();

    assert_eq!(
        repository.git_output(&["show", "HEAD:precision/project.json"]),
        "{\"format\":\"0.0.0\"}\n"
    );
    assert_eq!(
        repository.git_output(&["status", "--porcelain"]),
        " M precision/project.json\n"
    );
    let fsck = repository.git(&["fsck", "--full", "--strict"]);
    assert!(fsck.status.success());
}

#[test]
fn a_file_added_after_the_request_stays_out_of_the_commit_and_untracked() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let request = repository.request();
    repository.write(
        "precision/entities/runtime_image/000000000040/3000.jsonl",
        "{}\n",
    );

    let written = repository.connector.write_checkpoint(&request).unwrap();
    repository.connector.validate_checkpoint(&written).unwrap();
    repository.connector.advance(&written).unwrap();

    let files = repository.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(!files.contains("3000.jsonl"));
    assert_eq!(
        repository.git_output(&["status", "--porcelain", "--untracked-files=all"]),
        "?? precision/entities/runtime_image/000000000040/3000.jsonl\n"
    );
}

#[test]
fn a_file_removed_after_the_request_is_in_the_commit_and_reads_as_deleted() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let request = repository.request();
    repository.remove("precision/entities/runtime_image/000000000040/2000.jsonl");

    let written = repository.connector.write_checkpoint(&request).unwrap();
    repository.connector.validate_checkpoint(&written).unwrap();
    repository.connector.advance(&written).unwrap();

    let files = repository.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(files.contains("2000.jsonl"));
    assert_eq!(
        repository.git_output(&["status", "--porcelain"]),
        " D precision/entities/runtime_image/000000000040/2000.jsonl\n"
    );
}

#[test]
fn the_commit_holds_exactly_the_files_of_the_request() {
    isolate!();
    let repository = TestRepository::new();
    let request = TestRepository::request_with(vec![
        CheckpointFile::new("precision/b.json", b"b\n".to_vec()),
        CheckpointFile::new("precision/a/c.json", b"c\n".to_vec()),
    ]);

    repository.checkpoint(&request);

    assert_eq!(
        repository
            .git_output(&["ls-tree", "-r", "--name-only", "HEAD"])
            .lines()
            .collect::<Vec<_>>(),
        [
            ".gitattributes",
            ".gitignore",
            "precision/a/c.json",
            "precision/b.json"
        ]
    );
    assert_eq!(
        repository.git_output(&["show", "HEAD:precision/a/c.json"]),
        "c\n"
    );
}

#[test]
fn a_path_outside_the_project_tree_is_refused_before_anything_is_written() {
    isolate!();
    let repository = TestRepository::new();
    for path in [
        "outside.json",
        "precision",
        "precision/",
        "precision//a.json",
        "precision/../outside.json",
        "precision/./a.json",
        "precision\\a.json",
        "other/precision/a.json",
    ] {
        let request =
            TestRepository::request_with(vec![CheckpointFile::new(path, b"x\n".to_vec())]);

        let error = repository.connector.write_checkpoint(&request).unwrap_err();

        assert!(
            matches!(error, VersionControlError::CheckpointPathRefused { .. }),
            "{path}"
        );
    }
    assert_eq!(repository.connector.tip().unwrap(), None);
}

#[test]
fn a_path_given_twice_is_refused() {
    isolate!();
    let repository = TestRepository::new();
    let request = TestRepository::request_with(vec![
        CheckpointFile::new("precision/a.json", b"one\n".to_vec()),
        CheckpointFile::new("precision/a.json", b"two\n".to_vec()),
    ]);

    let error = repository.connector.write_checkpoint(&request).unwrap_err();

    assert!(matches!(
        error,
        VersionControlError::CheckpointPathRefused { .. }
    ));
}

#[test]
fn advancing_a_branch_that_another_commit_moved_is_refused() {
    isolate!();
    let repository = TestRepository::new();
    let written = written_checkpoint(&repository);
    repository.write("other.txt", "committed by someone else\n");
    repository.git_output(&["add", "other.txt"]);
    repository.git_output(&["commit", "-q", "-m", "someone else"]);

    let error = repository.connector.advance(&written).unwrap_err();

    assert!(matches!(error, VersionControlError::TipMoved { .. }));
}

#[test]
fn advancing_twice_repeats_the_flushes_and_changes_nothing() {
    isolate!();
    let repository = TestRepository::new();
    let written = written_checkpoint(&repository);
    repository.connector.advance(&written).unwrap();
    let before = repository.git_output(&["rev-parse", "HEAD"]);

    repository.connector.advance(&written).unwrap();

    assert_eq!(repository.git_output(&["rev-parse", "HEAD"]), before);
    assert_eq!(
        repository
            .git_output(&["rev-list", "--count", "HEAD"])
            .trim(),
        "1"
    );
    repository.assert_sound_and_clean();
}

#[test]
fn a_checkpoint_already_in_the_repository_is_described_from_its_commit() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let first = repository.checkpoint(&repository.request());
    repository.write(
        "precision/project.json",
        "{\"format\":\"0.0.0\",\"more\":1}\n",
    );
    let second = repository.checkpoint(&repository.request());

    let described = repository
        .connector
        .describe_checkpoint(second.commit())
        .unwrap();

    assert_eq!(&described, &second);
    assert_eq!(described.parent(), Some(first.commit()));
}

#[test]
fn a_commit_in_the_repository_validates_whatever_became_of_the_working_tree() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let written = repository.checkpoint(&repository.request());
    repository.write(
        "precision/project.json",
        "{\"edited\":true}
",
    );

    let described = repository
        .connector
        .describe_checkpoint(written.commit())
        .unwrap();

    repository
        .connector
        .validate_checkpoint(&described)
        .unwrap();
}

#[test]
fn a_commit_with_a_missing_object_does_not_validate() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let written = repository.checkpoint(&repository.request());
    let blob = repository.git_output(&["hash-object", "precision/project.json"]);
    let path = loose_object(repository.root(), blob.trim());
    make_writable(&path);
    fs::remove_file(&path).unwrap();
    let described = repository
        .connector
        .describe_checkpoint(written.commit())
        .unwrap();

    assert!(matches!(
        repository.connector.validate_checkpoint(&described),
        Err(VersionControlError::ObjectUnreadable { .. })
    ));
}
