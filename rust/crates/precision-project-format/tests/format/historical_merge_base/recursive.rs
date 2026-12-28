use precision_project_format::{FileMerge, HistoricalMergeBase};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::VersionControl;

use crate::common::path_of;
use crate::history_fixture::{GraphRepository, entity, merge_above};

#[test]
fn recursive_common_ancestor_preserves_the_original_claim_deletion() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let base = entity(&[0]);
    let added = entity(&[0, 1]);
    let expected = entity(&[1]);
    let ancestor = repository.commit(&[], &[(&path, &base)], 1_700_000_000);
    let naive = FileMerge::merge(&path, b"", b"", &added, &ResourceBounds::default())
        .unwrap()
        .bytes()
        .to_vec();
    assert_ne!(naive, expected);
    for (deleted_time, changed_time) in [
        (1_700_000_010, 1_700_000_020),
        (1_700_000_020, 1_700_000_010),
        (1_700_000_010, 1_700_000_010),
    ] {
        let deleted = repository.commit(std::slice::from_ref(&ancestor), &[], deleted_time);
        let changed = repository.commit(
            std::slice::from_ref(&ancestor),
            &[(&path, &added)],
            changed_time,
        );
        let left = repository.commit(&[deleted.clone(), changed.clone()], &[], 1_700_000_030);
        let right = repository.commit(&[changed, deleted], &[(&path, &expected)], 1_700_000_040);
        for parents in [[left.clone(), right.clone()], [right, left]] {
            let merge = repository.commit(&parents, &[(&path, &expected)], 1_700_000_050);
            let plan = HistoricalMergeBase::for_commit(
                &repository.connector,
                &repository.metadata(&merge),
            )
            .unwrap();
            assert!(plan.is_virtual());
            assert_eq!(plan.revisions().count(), 3);
            assert_eq!(
                plan.read_file(&repository.connector, &path, &ResourceBounds::default())
                    .unwrap(),
                expected
            );
        }
    }
}

#[test]
fn nested_multiple_base_levels_retain_the_complete_real_ancestor_closure() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let root_bytes = entity(&[0]);
    let changed_bytes = entity(&[0, 1]);
    let expected = entity(&[1]);
    let root = repository.commit(&[], &[(&path, &root_bytes)], 1_700_000_000);
    let first = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let second = repository.commit(
        std::slice::from_ref(&root),
        &[(&path, &changed_bytes)],
        1_700_000_020,
    );
    let left = repository.commit(
        &[first.clone(), second.clone()],
        &[(&path, &expected)],
        1_700_000_030,
    );
    let right = repository.commit(
        &[second.clone(), first.clone()],
        &[(&path, &expected)],
        1_700_000_040,
    );
    let merge = merge_above(
        &repository,
        &[left.clone(), right.clone()],
        &[(&path, &expected)],
        1_700_000_050,
    );
    let plan = HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(&merge))
        .unwrap();
    let mut revisions = vec![root, first, second, left, right];
    revisions.sort();
    assert_eq!(plan.revisions().cloned().collect::<Vec<_>>(), revisions);
    assert_eq!(
        plan.read_file(&repository.connector, &path, &ResourceBounds::default())
            .unwrap(),
        expected
    );
}

#[test]
fn three_best_bases_are_merged_together_against_their_real_common_ancestor() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let root = repository.commit(&[], &[], 1_700_000_000);
    let files = [entity(&[0]), entity(&[1]), entity(&[2])];
    let mut bases = Vec::new();
    for (index, bytes) in files.iter().enumerate() {
        bases.push(repository.commit(
            std::slice::from_ref(&root),
            &[(&path, bytes)],
            1_700_000_010 + i64::try_from(index).unwrap(),
        ));
    }
    let expected = entity(&[0, 1, 2]);
    for order in [[0, 1, 2], [2, 0, 1], [1, 2, 0]] {
        let parents = order.map(|index| bases[index].clone());
        let merge = merge_above(&repository, &parents, &[(&path, &expected)], 1_700_000_020);
        let plan =
            HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(&merge))
                .unwrap();
        assert_eq!(plan.revisions().count(), 4);
        assert!(plan.revisions().any(|revision| revision == &root));
        assert_eq!(
            plan.read_file(&repository.connector, &path, &ResourceBounds::default())
                .unwrap(),
            expected
        );
    }
}

#[test]
fn common_base_candidates_discard_dominated_ancestors_instead_of_reading_them_as_sides() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let root_bytes = entity(&[0]);
    let retained = entity(&[0, 1]);
    let removed = entity(&[1]);
    let root = repository.commit(&[], &[(&path, &root_bytes)], 1_700_000_000);
    let older_branch = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let younger_branch = repository.commit(
        std::slice::from_ref(&root),
        &[(&path, &retained)],
        1_700_000_020,
    );
    let first = repository.commit(
        &[older_branch.clone(), younger_branch.clone()],
        &[(&path, &removed)],
        1_700_000_030,
    );
    let second = repository.commit(
        &[younger_branch.clone(), older_branch.clone()],
        &[(&path, &removed)],
        1_700_000_040,
    );
    let third = repository.commit(
        std::slice::from_ref(&younger_branch),
        &[(&path, &retained)],
        1_700_000_050,
    );
    let merge = merge_above(
        &repository,
        &[first.clone(), second.clone(), third.clone()],
        &[(&path, &removed)],
        1_700_000_060,
    );
    let plan = HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(&merge))
        .unwrap();
    let mut expected = vec![younger_branch, first, second, third];
    expected.sort();
    assert_eq!(plan.revisions().cloned().collect::<Vec<_>>(), expected);
    assert!(
        !plan
            .revisions()
            .any(|revision| revision == &root || revision == &older_branch)
    );
    assert_eq!(
        plan.read_file(&repository.connector, &path, &ResourceBounds::default())
            .unwrap(),
        removed
    );
}

#[test]
fn octopus_parent_permutations_keep_the_actual_common_base() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let expected = entity(&[0]);
    let root = repository.commit(&[], &[(&path, &expected)], 1_700_000_000);
    let parents: Vec<_> = (0..3)
        .map(|index| repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010 + index))
        .collect();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let parents = order.map(|index| parents[index].clone());
        let merge = repository.commit(&parents, &[], 1_700_000_020);
        let metadata = repository.metadata(&merge);
        assert_eq!(metadata.parents(), parents);
        let plan = HistoricalMergeBase::for_commit(&repository.connector, &metadata).unwrap();
        assert!(!plan.is_virtual());
        assert_eq!(plan.revisions().collect::<Vec<_>>(), [&root]);
        assert_eq!(
            plan.read_file(&repository.connector, &path, &ResourceBounds::default())
                .unwrap(),
            expected
        );
    }
}

#[test]
fn unrelated_roots_have_genuinely_absent_ancestor_content() {
    let repository = GraphRepository::new();
    let first = repository.commit(&[], &[], 1_700_000_000);
    let second = repository.commit(&[], &[], 1_700_000_010);
    let merge = repository.commit(&[first, second], &[], 1_700_000_020);
    let plan = HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(&merge))
        .unwrap();
    assert!(!plan.is_virtual());
    assert_eq!(plan.revisions().count(), 0);
    assert_eq!(
        plan.read_file(
            &repository.connector,
            &path_of(0x1000),
            &ResourceBounds::default()
        )
        .unwrap(),
        Vec::<u8>::new()
    );
}

#[test]
fn real_ancestor_reads_remain_exact_after_head_index_and_working_files_change() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let expected = entity(&[0]);
    let root = repository.commit(&[], &[(&path, &expected)], 1_700_000_000);
    let first = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let second = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_020);
    let merge = repository.commit(&[first, second], &[], 1_700_000_030);
    let plan = HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(&merge))
        .unwrap();
    repository.git(&["symbolic-ref", "HEAD", "refs/heads/history"]);
    repository.git(&["update-ref", "refs/heads/history", merge.as_str()]);
    let disk_path = repository.root().join(&path);
    std::fs::create_dir_all(disk_path.parent().unwrap()).unwrap();
    std::fs::write(&disk_path, b"changed working content").unwrap();
    repository.git(&["add", &path]);
    assert_eq!(repository.connector.tip().unwrap().as_ref(), Some(&merge));
    assert_eq!(
        plan.read_file(&repository.connector, &path, &ResourceBounds::default())
            .unwrap(),
        expected
    );
}
