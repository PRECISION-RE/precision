use precision_version_control::{VersionControl, VersionControlError};

use super::common::repository;

#[test]
fn metadata_retains_original_author_committer_times_offsets_and_tree() {
    isolate!();
    let (repository, revision) = repository();
    let metadata = repository.connector.commit_metadata(&revision).unwrap();
    assert_eq!(metadata.id(), &revision);
    assert_eq!(metadata.parents(), []);
    assert_eq!(metadata.author().identity().name(), "Graph Author");
    assert_eq!(
        metadata.author().identity().email(),
        "graph.author@example.test"
    );
    assert_eq!(
        metadata.author().time().seconds_since_unix_epoch(),
        1_700_000_000
    );
    assert_eq!(metadata.author().time().offset_seconds(), 19_800);
    assert_eq!(metadata.committer().identity().name(), "Graph Committer");
    assert_eq!(
        metadata.committer().time().seconds_since_unix_epoch(),
        1_700_000_001
    );
    assert_eq!(metadata.committer().time().offset_seconds(), -25_200);
    assert_eq!(
        metadata.tree().as_str(),
        repository
            .git_output(&["rev-parse", &format!("{revision}^{{tree}}")])
            .trim()
    );
    assert!(!metadata.is_evaluation_boundary());
}

#[test]
fn historical_project_reads_distinguish_absence_size_refusal_and_path_refusal() {
    isolate!();
    let (repository, revision) = repository();
    let bytes = b"{\"format\":\"0.0.0\"}\n";
    let exact = bytes.len() as u64;
    assert_eq!(
        repository
            .connector
            .read_project_file(&revision, "precision/project.json", exact)
            .unwrap(),
        Some(bytes.to_vec())
    );
    assert_eq!(
        repository
            .connector
            .read_project_file(&revision, "precision/absent.json", exact)
            .unwrap(),
        None
    );
    assert!(
        matches!(repository.connector.read_project_file(&revision, "precision/project.json", exact - 1), Err(VersionControlError::HistoricalFileTooLarge { limit_bytes, actual_bytes, .. }) if limit_bytes == exact - 1 && actual_bytes == exact)
    );
    for path in [
        "outside",
        "precision/../.git/config",
        "precision//project.json",
        "precision/./project.json",
        "precision\\project.json",
    ] {
        assert!(
            matches!(
                repository
                    .connector
                    .read_project_file(&revision, path, exact),
                Err(VersionControlError::HistoricalPathRefused { .. })
            ),
            "{path}"
        );
    }
}

#[test]
fn historical_reads_ignore_the_index_and_working_tree_and_admit_empty_files() {
    isolate!();
    let (repository, revision) = repository();
    repository.write("precision/project.json", "changed outside the commit");
    repository.git_output(&["add", "precision/project.json"]);
    assert_eq!(
        repository
            .connector
            .read_project_file(&revision, "precision/project.json", 100)
            .unwrap(),
        Some(b"{\"format\":\"0.0.0\"}\n".to_vec())
    );
    repository.write("precision/empty", "");
    repository.git_output(&["add", "precision/empty"]);
    repository.git_output(&["commit", "-m", "empty file"]);
    let current = repository.connector.tip().unwrap().unwrap();
    assert_eq!(
        repository
            .connector
            .read_project_file(&current, "precision/empty", 0)
            .unwrap(),
        Some(Vec::new())
    );
    assert!(matches!(
        repository
            .connector
            .read_project_file(&current, "precision/project.json", 0),
        Err(VersionControlError::HistoricalFileTooLarge { limit_bytes: 0, .. })
    ));
    repository.assert_sound_and_clean();
}
