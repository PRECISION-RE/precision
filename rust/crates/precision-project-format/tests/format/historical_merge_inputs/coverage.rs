use std::collections::BTreeSet;
use std::ops::ControlFlow;

use precision_attribution::TrackingLevel;
use precision_project_format::{
    ConflictFile, HistoricalMergeInputs, MergeReviewFile, ProjectFile, ProjectManifest,
};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::{ProjectTreeWalk, RevisionId, VersionControl};

use crate::common::{conflict_review, merge_record, merge_review, path_of};
use crate::history_fixture::{GraphRepository, HistoryProbe, entity, entity_at, merge_above};

fn immutable_review_files() -> [(String, Vec<u8>); 2] {
    let review = conflict_review(0x1000, "author", TrackingLevel::Complete);
    let conflict = ConflictFile::new(review.conflict().id(), [review]).unwrap();
    let record = merge_record(0x1000, vec![]);
    let merge_review = MergeReviewFile::new(
        record.identity().unwrap(),
        [merge_review(record, "reviewer", None).unwrap()],
    )
    .unwrap();
    [
        (
            conflict.path().relative_path(),
            conflict.to_bytes().unwrap(),
        ),
        (
            merge_review.path().relative_path(),
            merge_review.to_bytes().unwrap(),
        ),
    ]
}

fn tree_at(repository: &GraphRepository, revision: &RevisionId) -> ProjectTreeWalk {
    repository
        .connector
        .walk_project_tree(revision, &mut |_| ControlFlow::Continue(()))
        .unwrap()
}

#[test]
fn historical_paths_include_ancestor_only_deletions() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let root = repository.commit(&[], &[(&path, &bytes)], 1_700_000_000);
    let left = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let right = repository.commit(&[root], &[], 1_700_000_020);
    let merge = repository.commit(&[left, right], &[], 1_700_000_030);
    let mut paths = BTreeSet::new();
    repository
        .connector
        .walk_project_tree(&merge, &mut |file| {
            paths.insert(file.path().to_owned());
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_ne!(paths, BTreeSet::from([path.clone()]));
    let inputs = HistoricalMergeInputs::load(&repository.connector, &merge).unwrap();
    assert_eq!(
        inputs
            .files()
            .map(|(path, _)| path.to_owned())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([path.clone()])
    );
    let versions = inputs
        .read_file(&repository.connector, &path, &ResourceBounds::default())
        .unwrap();
    assert_eq!(versions.ancestor(), bytes);
    assert!(versions.parents().iter().all(Vec::is_empty));
    assert_eq!(versions.committed(), b"");
}

#[test]
fn exact_metadata_scoped_roots_and_every_file_family_come_from_original_revisions() {
    let repository = GraphRepository::new();
    let root_path = path_of(0x1000);
    let left_path = path_of(0x2000);
    let right_path = path_of(0x3000);
    let committed_path = path_of(0x4000);
    let root_bytes = entity(&[0]);
    let left_bytes = entity_at(0x2000, &[1]);
    let right_bytes = entity_at(0x3000, &[2]);
    let committed_bytes = entity_at(0x4000, &[3]);
    let manifest_path = ProjectFile::manifest_path();
    let manifest = ProjectManifest::builder().build().to_bytes().unwrap();
    let [
        (conflict_path, conflict_bytes),
        (merge_review_path, merge_review_bytes),
    ] = immutable_review_files();
    let root = repository.commit(
        &[],
        &[
            (&root_path, &root_bytes),
            (&conflict_path, &conflict_bytes),
            (&manifest_path, &manifest),
        ],
        1_700_000_000,
    );
    let left = repository.commit(
        std::slice::from_ref(&root),
        &[
            (&left_path, &left_bytes),
            (&manifest_path, &manifest),
            ("outside.txt", b"left"),
        ],
        1_700_000_010,
    );
    let right = repository.commit(
        std::slice::from_ref(&root),
        &[
            (&right_path, &right_bytes),
            (&manifest_path, &manifest),
            ("outside.txt", b"right"),
        ],
        1_700_000_020,
    );
    let merge = repository.commit(
        &[right.clone(), left.clone()],
        &[
            (&committed_path, &committed_bytes),
            (&manifest_path, &manifest),
            (&merge_review_path, &merge_review_bytes),
            ("outside.txt", b"merge"),
        ],
        1_700_000_030,
    );
    let probe = HistoryProbe::builder().inner(&repository.connector).build();
    let inputs = HistoricalMergeInputs::load(&probe, &merge).unwrap();
    assert_eq!(inputs.metadata(), &repository.metadata(&merge));
    assert_eq!(inputs.metadata().parents(), [right.clone(), left.clone()]);
    assert_eq!(probe.read_count(), 0);
    let expected_revisions = BTreeSet::from([root, left.clone(), right.clone(), merge.clone()]);
    assert_eq!(probe.walks().len(), expected_revisions.len());
    assert_eq!(
        probe.walks().into_iter().collect::<BTreeSet<_>>(),
        expected_revisions
    );
    let expected_paths = BTreeSet::from([
        root_path,
        left_path.clone(),
        right_path,
        committed_path.clone(),
        conflict_path,
        merge_review_path,
        manifest_path.clone(),
    ]);
    assert_eq!(
        inputs
            .files()
            .map(|(path, _)| path.to_owned())
            .collect::<BTreeSet<_>>(),
        expected_paths
    );
    for (walk, revision) in inputs.parent_trees().iter().zip([&right, &left]) {
        assert_eq!(walk, &tree_at(&repository, revision));
    }
    assert_eq!(inputs.committed_tree(), &tree_at(&repository, &merge));
    let manifest_versions = inputs
        .read_file(&probe, &manifest_path, &ResourceBounds::default())
        .unwrap();
    assert_eq!(manifest_versions.ancestor(), manifest);
    assert!(
        manifest_versions
            .parents()
            .iter()
            .all(|bytes| bytes == &manifest)
    );
    assert_eq!(manifest_versions.committed(), manifest);
}

#[test]
fn file_versions_remain_pinned_after_working_copy_index_and_tip_change() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let base = entity(&[0]);
    let left_bytes = entity(&[1]);
    let right_bytes = entity(&[2]);
    let committed_bytes = entity(&[3]);
    let root = repository.commit(&[], &[(&path, &base)], 1_700_000_000);
    let left = repository.commit(
        std::slice::from_ref(&root),
        &[(&path, &left_bytes)],
        1_700_000_010,
    );
    let right = repository.commit(
        std::slice::from_ref(&root),
        &[(&path, &right_bytes)],
        1_700_000_020,
    );
    let merge = repository.commit(&[right, left], &[(&path, &committed_bytes)], 1_700_000_030);
    let inputs = HistoricalMergeInputs::load(&repository.connector, &merge).unwrap();
    repository.git(&["update-ref", "HEAD", root.as_str()]);
    repository.git(&["read-tree", "--empty"]);
    let disk_path = repository.root().join(&path);
    std::fs::create_dir_all(disk_path.parent().unwrap()).unwrap();
    std::fs::write(disk_path, b"working copy damage").unwrap();
    let versions = inputs
        .read_file(&repository.connector, &path, &ResourceBounds::default())
        .unwrap();
    assert_eq!(versions.file(), ProjectFile::classify(&path).unwrap());
    assert_eq!(versions.ancestor(), base);
    assert_eq!(versions.parents(), [right_bytes, left_bytes]);
    assert_eq!(versions.committed(), committed_bytes);
    assert_eq!(inputs.metadata().id(), &merge);
}

#[test]
fn recursive_ancestor_contributors_add_paths_even_when_every_final_parent_deleted_them() {
    let repository = GraphRepository::new();
    let root_path = path_of(0x1000);
    let left_path = path_of(0x2000);
    let right_path = path_of(0x3000);
    let root_bytes = entity(&[0]);
    let left_bytes = entity_at(0x2000, &[1]);
    let right_bytes = entity_at(0x3000, &[2]);
    let root = repository.commit(&[], &[(&root_path, &root_bytes)], 1_700_000_000);
    let left = repository.commit(
        std::slice::from_ref(&root),
        &[(&left_path, &left_bytes)],
        1_700_000_010,
    );
    let right = repository.commit(
        std::slice::from_ref(&root),
        &[(&right_path, &right_bytes)],
        1_700_000_020,
    );
    let merge = merge_above(
        &repository,
        &[left.clone(), right.clone()],
        &[],
        1_700_000_030,
    );
    let probe = HistoryProbe::builder().inner(&repository.connector).build();
    let inputs = HistoricalMergeInputs::load(&probe, &merge).unwrap();
    assert!(inputs.ancestor().is_virtual());
    assert_eq!(
        inputs
            .ancestor()
            .revisions()
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([root, left, right])
    );
    assert_eq!(
        inputs
            .files()
            .map(|(path, _)| path.to_owned())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([root_path.clone(), left_path.clone(), right_path])
    );
    assert_eq!(probe.read_count(), 0);
    assert_eq!(
        inputs
            .read_file(&probe, &root_path, &ResourceBounds::default())
            .unwrap()
            .ancestor(),
        b""
    );
    assert_eq!(
        inputs
            .read_file(&probe, &left_path, &ResourceBounds::default())
            .unwrap()
            .ancestor(),
        left_bytes
    );
}

#[test]
fn all_octopus_parent_orders_preserve_original_file_versions_and_scoped_equality() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let root_bytes = entity(&[0]);
    let root = repository.commit(&[], &[(&path, &root_bytes)], 1_700_000_000);
    let bytes = [entity(&[1]), entity(&[2]), entity(&[3])];
    let parents: Vec<_> = bytes
        .iter()
        .enumerate()
        .map(|(index, bytes)| {
            repository.commit(
                std::slice::from_ref(&root),
                &[(&path, bytes)],
                1_700_000_010 + i64::try_from(index).unwrap(),
            )
        })
        .collect();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let ordered: Vec<_> = order.iter().map(|index| parents[*index].clone()).collect();
        let merge = repository.commit(
            &ordered,
            &[
                (&path, &bytes[0]),
                ("outside.txt", b"different complete tree"),
            ],
            1_700_000_020,
        );
        let inputs = HistoricalMergeInputs::load(&repository.connector, &merge).unwrap();
        assert_eq!(inputs.metadata().parents(), ordered);
        let versions = inputs
            .read_file(&repository.connector, &path, &ResourceBounds::default())
            .unwrap();
        assert_eq!(versions.ancestor(), root_bytes);
        assert_eq!(versions.parents(), order.map(|index| bytes[index].clone()));
        assert_eq!(versions.committed(), bytes[0]);
        let matching = order.iter().position(|index| *index == 0).unwrap();
        assert_eq!(
            inputs.parent_trees()[matching].root(),
            inputs.committed_tree().root()
        );
        assert_ne!(
            inputs.metadata().tree(),
            repository.metadata(&parents[0]).tree()
        );
    }
}
