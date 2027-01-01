use std::ops::ControlFlow;

use precision_version_control::{RevisionId, VersionControl};

use super::common::{commit, repository};

#[test]
fn actual_cherry_pick_and_rebase_do_not_certify_a_changed_parent() {
    isolate!();
    for replay in ["cherry-pick", "rebase"] {
        let (repository, base) = repository();
        let first = commit(&repository, std::slice::from_ref(&base), "first");
        let second = commit(&repository, std::slice::from_ref(&base), "second");
        let merge = commit(&repository, &[first, second], "merge");
        repository.git_output(&["checkout", "-B", "replay-source", base.as_str()]);
        repository.write("precision/evaluated.txt", "checkpoint data\n");
        repository.git_output(&["add", "precision/evaluated.txt"]);
        repository.git_output(&[
            "commit",
            "-m",
            &format!("checkpoint\n\nPrecision-Evaluated: {base}"),
        ]);
        let original = repository.connector.tip().unwrap().unwrap();
        assert!(
            repository
                .connector
                .commit_metadata(&original)
                .unwrap()
                .is_evaluation_boundary()
        );
        if replay == "cherry-pick" {
            repository.git_output(&["checkout", "-B", "replay-target", merge.as_str()]);
            repository.git_output(&["cherry-pick", original.as_str()]);
        } else {
            repository.git_output(&[
                "rebase",
                "--onto",
                merge.as_str(),
                base.as_str(),
                "replay-source",
            ]);
        }
        let replayed = repository.connector.tip().unwrap().unwrap();
        assert_ne!(original, replayed, "{replay}");
        let metadata = repository.connector.commit_metadata(&replayed).unwrap();
        assert_eq!(metadata.parents(), std::slice::from_ref(&merge));
        assert_eq!(metadata.trailers().evaluated_revision(), Some(&base));
        assert!(!metadata.is_evaluation_boundary());
        let mut visited: Vec<RevisionId> = Vec::new();
        assert_eq!(
            repository
                .connector
                .walk_merge_history(&replayed, &mut |id| {
                    visited.push(id.clone());
                    ControlFlow::Continue(())
                })
                .unwrap(),
            ControlFlow::Continue(())
        );
        assert_eq!(visited, [merge]);
        repository.assert_sound_and_clean();
    }
}
