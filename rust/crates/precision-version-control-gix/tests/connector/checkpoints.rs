//! The checkpoint protocol end to end, checked by git itself.

use std::fs;

use precision_attribution::TrackingLevel;
use precision_version_control::{CheckpointRequest, PrecisionTrailers, VersionControl};

use crate::common::{TestRepository, identity, populate};

#[test]
fn a_first_checkpoint_is_a_sound_commit_with_a_clean_working_tree() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);

    let written = repository.checkpoint(&repository.request());

    assert_eq!(
        repository.connector.tip().unwrap().as_ref(),
        Some(written.commit())
    );
    assert!(written.parent().is_none());
    repository.assert_sound_and_clean();
    let files = repository.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    let files: Vec<&str> = files.lines().collect();
    assert_eq!(
        files,
        [
            ".gitattributes",
            ".gitignore",
            "precision/entities/runtime_image/000000000040/1000.jsonl",
            "precision/entities/runtime_image/000000000040/2000.jsonl",
            "precision/project.json",
        ]
    );
    assert_eq!(
        repository.git_output(&["rev-parse", "HEAD"]).trim(),
        written.commit().as_str()
    );
}

#[test]
fn an_evaluated_checkpoint_revision_survives_git_storage_and_connector_reopen() {
    isolate!();
    for level in TrackingLevel::ALL {
        let repository = TestRepository::new();
        populate(&repository);
        let parent = repository.checkpoint(&repository.request());
        let original = repository.request_at(level, 4, 6);
        let request = CheckpointRequest::builder()
            .attribution(original.attribution().clone())
            .span(original.span())
            .format(original.format())
            .summary(original.summary())
            .maybe_identity(original.identity().cloned())
            .files(original.files().to_vec())
            .evaluated_revision(parent.commit().clone())
            .build();
        let written = repository.checkpoint(&request);
        assert_eq!(written.parent(), Some(parent.commit()));
        let value = repository.git_output(&[
            "log",
            "-1",
            "--format=%(trailers:key=Precision-Evaluated,valueonly)",
        ]);
        assert_eq!(value.trim(), parent.commit().as_str());
        let reopened =
            precision_version_control_gix::GixVersionControl::open(repository.root()).unwrap();
        let history = reopened.history(1).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].parents(), std::slice::from_ref(parent.commit()));
        assert_eq!(
            history[0].trailers().evaluated_revision(),
            Some(parent.commit())
        );
        repository.assert_sound_and_clean();
    }
}

#[test]
fn the_commit_is_made_under_the_identity_of_the_request_with_the_trailers_of_the_level() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);

    repository.checkpoint(&repository.request());

    let author = repository.git_output(&["log", "-1", "--format=%an <%ae>"]);
    assert_eq!(author.trim(), "Ada Lovelace <ada@example.test>");
    let message = repository.git_output(&["log", "-1", "--format=%B"]);
    assert_eq!(
        message.trim_end(),
        "checkpoint of the project tree\n\nPrecision-Client: mcp\nPrecision-Llm-Presence: present\n\
         Precision-Model: model-test\nPrecision-Decision-Origin: llm\n\
         Precision-Journal-Range: 1-3\nPrecision-Format: 0.0.0"
    );
    let parsed = repository.git_output(&[
        "log",
        "-1",
        "--format=%(trailers:key=Precision-Client,valueonly)",
    ]);
    assert_eq!(parsed.trim(), "mcp");
}

#[test]
fn each_tracking_level_writes_exactly_its_trailers() {
    isolate!();
    let expected = [
        (
            TrackingLevel::Complete,
            vec![
                "Precision-Client: mcp",
                "Precision-Llm-Presence: present",
                "Precision-Model: model-test",
                "Precision-Decision-Origin: llm",
                "Precision-Journal-Range: 1-3",
                "Precision-Format: 0.0.0",
            ],
        ),
        (
            TrackingLevel::Reduced,
            vec![
                "Precision-Client: mcp",
                "Precision-Decision-Origin: llm",
                "Precision-Journal-Range: 1-3",
                "Precision-Format: 0.0.0",
            ],
        ),
        (
            TrackingLevel::Minimal,
            vec![
                "Precision-Client: mcp",
                "Precision-Journal-Range: 1-3",
                "Precision-Format: 0.0.0",
            ],
        ),
    ];
    for (level, trailers) in expected {
        let repository = TestRepository::new();
        populate(&repository);
        repository.checkpoint(&repository.request_at(level, 1, 3));

        let message = repository.git_output(&["log", "-1", "--format=%B"]);
        let found: Vec<&str> = message
            .lines()
            .filter(|line| line.starts_with("Precision-"))
            .collect();
        assert_eq!(found, trailers, "{level}");
        assert!(!message.contains("operator"), "{level}");
    }
}

#[test]
fn a_second_checkpoint_builds_on_the_first_and_follows_additions_changes_and_deletions() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let first = repository.checkpoint(&repository.request_at(TrackingLevel::Complete, 1, 3));

    repository.write(
        "precision/entities/runtime_image/000000000040/1000.jsonl",
        "{\"record\":\"changed\"}\n",
    );
    repository.remove("precision/entities/runtime_image/000000000040/2000.jsonl");
    repository.write(
        "precision/entities/runtime_image/000000000041/0001.jsonl",
        "{\"record\":3}\n",
    );
    let second = repository.checkpoint(&repository.request_at(TrackingLevel::Complete, 4, 5));

    assert_eq!(second.parent(), Some(first.commit()));
    repository.assert_sound_and_clean();
    let files = repository.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(files.contains("000000000041/0001.jsonl"));
    assert!(!files.contains("2000.jsonl"));
    let changed = repository.git_output(&[
        "show",
        "HEAD:precision/entities/runtime_image/000000000040/1000.jsonl",
    ]);
    assert_eq!(changed, "{\"record\":\"changed\"}\n");
    let commits = repository.git_output(&["rev-list", "--count", "HEAD"]);
    assert_eq!(commits.trim(), "2");
}

#[test]
fn files_outside_the_project_tree_are_left_as_they_are_in_the_commit_and_the_index() {
    isolate!();
    let repository = TestRepository::new();
    repository.write("notes.txt", "the user's own file\n");
    repository.git_output(&["add", "notes.txt"]);
    repository.git_output(&["commit", "-q", "-m", "the user's own commit"]);
    populate(&repository);
    repository.write("untracked.txt", "left untracked\n");

    repository.checkpoint(&repository.request());

    let files = repository.git_output(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(files.lines().any(|line| line == "notes.txt"));
    assert!(!files.contains("untracked.txt"));
    assert_eq!(
        repository.git_output(&["status", "--porcelain"]).trim(),
        "?? untracked.txt"
    );
    let fsck = repository.git(&["fsck", "--full", "--strict"]);
    assert!(fsck.status.success());
}

#[test]
fn a_checkpoint_with_no_change_of_the_tree_is_still_a_commit() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let first = repository.checkpoint(&repository.request_at(TrackingLevel::Complete, 1, 3));

    let second = repository.checkpoint(&repository.request_at(TrackingLevel::Complete, 4, 4));

    assert_eq!(first.tree(), second.tree());
    assert_ne!(first.commit(), second.commit());
    repository.assert_sound_and_clean();
}

#[test]
fn the_trailers_of_a_written_checkpoint_are_read_back_from_the_history() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let request = repository.request_at(TrackingLevel::Reduced, 7, 9);
    repository.checkpoint(&request);

    let history = repository.connector.history(10).unwrap();

    let [summary] = history.as_slice() else {
        panic!("one commit expected");
    };
    assert_eq!(summary.trailers(), &PrecisionTrailers::of_request(&request));
    assert_eq!(summary.author(), Some(&identity()));
    assert_eq!(summary.summary(), "checkpoint of the project tree");
}

#[test]
fn a_checkpoint_made_while_the_branch_is_detached_is_refused() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    repository.checkpoint(&repository.request());
    repository.git_output(&["checkout", "-q", "--detach"]);

    let error = repository
        .connector
        .write_checkpoint(&repository.request())
        .unwrap_err();

    assert!(matches!(
        error,
        precision_version_control::VersionControlError::DetachedHead
    ));
}

#[test]
fn the_files_written_survive_a_hard_reset_to_the_commit() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    repository.checkpoint(&repository.request());
    repository.write("precision/project.json", "{\"damaged\":true}\n");

    repository.git_output(&["reset", "-q", "--hard", "HEAD"]);

    assert_eq!(
        fs::read_to_string(repository.root().join("precision/project.json")).unwrap(),
        "{\"format\":\"0.0.0\"}\n"
    );
}
