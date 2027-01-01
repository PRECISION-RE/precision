use std::ops::ControlFlow;

use precision_version_control::{Capability, VersionControl};

use super::common::{commit, repository};

#[test]
fn merge_evaluation_is_a_declared_capability() {
    isolate!();
    let (repository, _) = repository();
    assert!(
        repository
            .connector
            .capabilities()
            .has(Capability::MergeEvaluation)
    );
}

#[test]
fn the_walk_visits_merges_on_all_parent_paths_and_can_stop_between_them() {
    isolate!();
    let (repository, base) = repository();
    let first = commit(&repository, std::slice::from_ref(&base), "first");
    let second = commit(&repository, std::slice::from_ref(&base), "second");
    let inner = commit(&repository, &[first, second], "inner merge");
    let tip = commit(&repository, &[base, inner.clone()], "outer merge");
    let mut seen = Vec::new();
    let outcome = repository
        .connector
        .walk_merge_history(&tip, &mut |id| {
            seen.push(id.clone());
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(outcome, ControlFlow::Continue(()));
    assert_eq!(seen, [tip.clone(), inner]);
    let mut stopped = Vec::new();
    let outcome = repository
        .connector
        .walk_merge_history(&tip, &mut |id| {
            stopped.push(id.clone());
            ControlFlow::Break(())
        })
        .unwrap();
    assert_eq!(outcome, ControlFlow::Break(()));
    assert_eq!(stopped, [tip]);
}

#[test]
fn only_an_exact_evaluated_sole_parent_prunes_the_ancestry() {
    isolate!();
    let (repository, base) = repository();
    let first = commit(&repository, std::slice::from_ref(&base), "first");
    let second = commit(&repository, std::slice::from_ref(&base), "second");
    let merge = commit(&repository, &[first, second], "merge");
    for evaluated in [&merge, &base] {
        let checkpoint = commit(
            &repository,
            std::slice::from_ref(&merge),
            &format!("checkpoint\n\nPrecision-Evaluated: {evaluated}"),
        );
        let mut seen = Vec::new();
        assert_eq!(
            repository
                .connector
                .walk_merge_history(&checkpoint, &mut |id| {
                    seen.push(id.clone());
                    ControlFlow::Continue(())
                })
                .unwrap(),
            ControlFlow::Continue(())
        );
        let expected = if evaluated == &merge {
            vec![]
        } else {
            vec![merge.clone()]
        };
        assert_eq!(seen, expected);
        assert_eq!(
            repository
                .connector
                .commit_metadata(&checkpoint)
                .unwrap()
                .is_evaluation_boundary(),
            evaluated == &merge
        );
    }
    let assertion_on_merge = commit(
        &repository,
        &[merge.clone(), base],
        &format!("merge assertion\n\nPrecision-Evaluated: {merge}"),
    );
    let mut seen = Vec::new();
    assert_eq!(
        repository
            .connector
            .walk_merge_history(&assertion_on_merge, &mut |id| {
                seen.push(id.clone());
                ControlFlow::Continue(())
            })
            .unwrap(),
        ControlFlow::Continue(())
    );
    assert_eq!(seen, [assertion_on_merge, merge]);
}

#[test]
fn criss_cross_bases_are_complete_in_either_direction_and_octopus_uses_every_parent() {
    isolate!();
    let (repository, base) = repository();
    let first = commit(&repository, std::slice::from_ref(&base), "first");
    let second = commit(&repository, std::slice::from_ref(&base), "second");
    let third = commit(&repository, std::slice::from_ref(&base), "third");
    let left = commit(&repository, &[first.clone(), second.clone()], "left merge");
    let right = commit(&repository, &[second.clone(), first.clone()], "right merge");
    let mut expected = vec![first.clone(), second.clone()];
    expected.sort();
    assert_eq!(
        repository.connector.merge_bases(&left, &right).unwrap(),
        expected
    );
    assert_eq!(
        repository.connector.merge_bases(&right, &left).unwrap(),
        expected
    );
    for parents in [
        [first.clone(), second.clone(), third.clone()],
        [first.clone(), third.clone(), second.clone()],
        [second.clone(), first.clone(), third.clone()],
        [second.clone(), third.clone(), first.clone()],
        [third.clone(), first.clone(), second.clone()],
        [third, second, first],
    ] {
        assert_eq!(
            repository.connector.octopus_merge_base(&parents).unwrap(),
            Some(base.clone())
        );
    }
    assert_eq!(repository.connector.octopus_merge_base(&[]).unwrap(), None);
}

#[test]
fn graph_bases_handle_identity_unrelated_roots_and_commit_graph_caches() {
    isolate!();
    let (repository, base) = repository();
    let unrelated = commit(&repository, &[], "unrelated root");
    assert_eq!(
        repository.connector.merge_bases(&base, &unrelated).unwrap(),
        []
    );
    assert_eq!(
        repository
            .connector
            .octopus_merge_base(&[base.clone(), unrelated])
            .unwrap(),
        None
    );
    assert_eq!(
        repository.connector.merge_bases(&base, &base).unwrap(),
        std::slice::from_ref(&base)
    );
    assert_eq!(
        repository
            .connector
            .octopus_merge_base(&[base.clone(), base.clone()])
            .unwrap(),
        Some(base.clone())
    );
    let first = commit(&repository, std::slice::from_ref(&base), "first");
    let second = commit(&repository, std::slice::from_ref(&base), "second");
    let left = commit(&repository, &[first.clone(), second.clone()], "left");
    let right = commit(&repository, &[second.clone(), first.clone()], "right");
    repository.git_output(&["update-ref", "refs/heads/graph-left", left.as_str()]);
    repository.git_output(&["update-ref", "refs/heads/graph-right", right.as_str()]);
    repository.git_output(&["commit-graph", "write", "--reachable"]);
    let mut expected = vec![first, second];
    expected.sort();
    for (first, second) in [(&left, &right), (&right, &left)] {
        assert_eq!(
            repository.connector.merge_bases(first, second).unwrap(),
            expected
        );
    }
    let mut visited = Vec::new();
    assert_eq!(
        repository
            .connector
            .walk_merge_history(&left, &mut |id| {
                visited.push(id.clone());
                ControlFlow::Continue(())
            })
            .unwrap(),
        ControlFlow::Continue(())
    );
    assert_eq!(visited, [left]);
}

#[test]
fn base_shortcuts_cannot_turn_missing_object_names_into_commits() {
    isolate!();
    let (repository, base) = repository();
    let missing = precision_version_control::RevisionId::new("a".repeat(40)).unwrap();
    assert!(
        repository
            .connector
            .merge_bases(&missing, &missing)
            .is_err()
    );
    assert!(repository.connector.merge_bases(&base, &missing).is_err());
    assert!(repository.connector.merge_bases(&missing, &base).is_err());
    assert!(
        repository
            .connector
            .octopus_merge_base(std::slice::from_ref(&missing))
            .is_err()
    );
    assert!(
        repository
            .connector
            .octopus_merge_base(&[missing.clone(), missing])
            .is_err()
    );
}
