use precision_project_format::{
    ClaimState, EntityFile, FileMerge, MergeEvidence, MergeSubjectDisposition, ProjectFile,
};
use precision_resource_bounds::ResourceBounds;

use super::common::{PRODUCT_VERSION, evaluate, project_commit, retracted};
use crate::common::{element, numbered_claim, path_of};
use crate::history_fixture::{GraphRepository, entity, entity_at};

#[test]
fn driverless_sole_claim_deletion_creates_one_historical_project_finding() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let base = entity(&[0]);
    let changed = retracted();
    let root = project_commit(&repository, &[], &[(&path, &base)], 1_700_000_000);
    let left = project_commit(
        &repository,
        std::slice::from_ref(&root),
        &[(&path, &changed)],
        1_700_000_010,
    );
    let right = project_commit(&repository, &[root], &[], 1_700_000_020);
    let merge = project_commit(&repository, &[left, right], &[], 1_700_000_030);
    let evaluated = evaluate(&repository, &merge, &ResourceBounds::default()).unwrap();
    assert_eq!(evaluated.records().len(), 1);
    let metadata = repository.metadata(&merge);
    assert_eq!(evaluated.provenance().merge(), &merge);
    assert_eq!(evaluated.provenance().parents(), metadata.parents());
    assert_eq!(evaluated.provenance().author(), Some(metadata.author()));
    assert_eq!(
        evaluated.provenance().committer(),
        Some(metadata.committer())
    );
    assert_eq!(
        evaluated.provenance().recompute_version().as_str(),
        PRODUCT_VERSION
    );
    assert_eq!(
        evaluated.records()[0].provenance(),
        std::slice::from_ref(evaluated.provenance())
    );
    let MergeEvidence::ProjectEvaluation { comparison } = evaluated.records()[0].evidence() else {
        panic!("parent-equal merge must aggregate");
    };
    assert_eq!(comparison.subjects().len(), 1);
    let MergeEvidence::ClaimEvaluation {
        claim,
        base,
        comparison,
        ..
    } = &comparison.subjects()[0]
    else {
        panic!("sole claim evidence must be retained");
    };
    assert_eq!(*claim, numbered_claim(0x1000, 0).id());
    assert_eq!(*base, ClaimState::Active);
    assert_eq!(comparison.recomputed(), &ClaimState::Retracted);
    assert_eq!(comparison.committed(), &ClaimState::Absent);
    assert_eq!(
        comparison.disposition(),
        MergeSubjectDisposition::SideTakenUnconfirmed
    );
}

#[test]
fn recursive_ancestor_deletion_changes_the_actual_project_classification() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let base = entity(&[0]);
    let added = entity(&[0, 1]);
    let retained = entity(&[1]);
    let resurrected = EntityFile::builder()
        .element(element(0x1000))
        .claims([
            numbered_claim(0x1000, 0).retracted(),
            numbered_claim(0x1000, 1),
        ])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let root = project_commit(&repository, &[], &[(&path, &base)], 1_700_000_000);
    let deleted = project_commit(&repository, std::slice::from_ref(&root), &[], 1_700_000_010);
    let changed = project_commit(&repository, &[root], &[(&path, &added)], 1_700_000_020);
    let left = project_commit(
        &repository,
        &[deleted.clone(), changed.clone()],
        &[(&path, &retained)],
        1_700_000_030,
    );
    let right = project_commit(
        &repository,
        &[changed, deleted],
        &[(&path, &resurrected)],
        1_700_000_040,
    );
    for parents in [[left.clone(), right.clone()], [right, left]] {
        let merge = project_commit(&repository, &parents, &[(&path, &retained)], 1_700_000_050);
        let evaluated = evaluate(&repository, &merge, &ResourceBounds::default()).unwrap();
        let MergeEvidence::ProjectEvaluation { comparison } = evaluated.records()[0].evidence()
        else {
            panic!("parent-equal recursive merge must aggregate");
        };
        assert_eq!(comparison.subjects().len(), 1);
        let MergeEvidence::ClaimEvaluation {
            base, comparison, ..
        } = &comparison.subjects()[0]
        else {
            panic!("recursive claim evidence required");
        };
        assert_eq!(*base, ClaimState::Absent);
        assert_eq!(
            comparison.disposition(),
            MergeSubjectDisposition::CleanChangeLost
        );
        assert_eq!(comparison.recomputed(), &ClaimState::Retracted);
        assert_eq!(comparison.committed(), &ClaimState::Absent);
    }
}

#[test]
fn every_octopus_order_has_identical_semantic_evidence_and_original_ordered_provenance() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let active = entity(&[0]);
    let changed = retracted();
    let root = project_commit(&repository, &[], &[(&path, &active)], 1_700_000_000);
    let parents = [
        project_commit(&repository, std::slice::from_ref(&root), &[], 1_700_000_010),
        project_commit(
            &repository,
            std::slice::from_ref(&root),
            &[(&path, &changed)],
            1_700_000_020,
        ),
        project_commit(&repository, &[root], &[(&path, &active)], 1_700_000_030),
    ];
    let mut identities = std::collections::BTreeSet::new();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let ordered = order.map(|index| parents[index].clone());
        let merge = project_commit(&repository, &ordered, &[], 1_700_000_040);
        let evaluated = evaluate(&repository, &merge, &ResourceBounds::default()).unwrap();
        assert_eq!(evaluated.records().len(), 1);
        assert_eq!(evaluated.provenance().parents(), ordered);
        identities.insert(evaluated.records()[0].identity().unwrap());
        let MergeEvidence::ProjectEvaluation { comparison } = evaluated.records()[0].evidence()
        else {
            panic!("octopus parent equality must aggregate");
        };
        assert!(
            matches!(&comparison.subjects()[0], MergeEvidence::ClaimEvaluation { comparison, .. } if comparison.disposition() == MergeSubjectDisposition::SideTakenUnconfirmed)
        );
    }
    assert_eq!(identities.len(), 1);
}

#[test]
fn clean_and_exact_driver_deferred_projects_produce_no_historical_records() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bounds = ResourceBounds::default();
    let base = entity(&[0]);
    let changed = retracted();
    for (left_bytes, right_bytes, committed) in [
        (entity(&[0, 1]), entity(&[0, 2]), entity(&[0, 1, 2])),
        (
            changed.clone(),
            Vec::new(),
            FileMerge::merge(&path, &base, &changed, b"", &bounds)
                .unwrap()
                .bytes()
                .to_vec(),
        ),
    ] {
        let root = project_commit(&repository, &[], &[(&path, &base)], 1_700_000_000);
        let left = project_commit(
            &repository,
            std::slice::from_ref(&root),
            &[(&path, &left_bytes)],
            1_700_000_010,
        );
        let right_files = if right_bytes.is_empty() {
            vec![]
        } else {
            vec![(path.as_str(), right_bytes.as_slice())]
        };
        let right = project_commit(&repository, &[root], &right_files, 1_700_000_020);
        let merge = project_commit(
            &repository,
            &[left, right],
            &[(&path, &committed)],
            1_700_000_030,
        );
        assert_eq!(
            evaluate(&repository, &merge, &bounds).unwrap().records(),
            []
        );
    }
}

#[test]
fn parent_equal_scoped_tree_groups_losses_while_an_unrelated_committed_subject_keeps_individuals() {
    let repository = GraphRepository::new();
    let paths = [path_of(0x1000), path_of(0x2000), path_of(0x3000)];
    let bytes = [
        entity(&[0]),
        entity_at(0x2000, &[1]),
        entity_at(0x3000, &[2]),
    ];
    let root = project_commit(&repository, &[], &[], 1_700_000_000);
    let left = project_commit(
        &repository,
        std::slice::from_ref(&root),
        &[("outside.txt", b"left")],
        1_700_000_010,
    );
    let right = project_commit(
        &repository,
        &[root],
        &[(&paths[0], &bytes[0]), (&paths[1], &bytes[1])],
        1_700_000_020,
    );
    let merged = project_commit(
        &repository,
        &[left.clone(), right.clone()],
        &[("outside.txt", b"merge")],
        1_700_000_030,
    );
    let grouped = evaluate(&repository, &merged, &ResourceBounds::default()).unwrap();
    assert_eq!(grouped.records().len(), 1);
    let MergeEvidence::ProjectEvaluation { comparison } = grouped.records()[0].evidence() else {
        panic!("scoped parent equality must aggregate");
    };
    assert_eq!(comparison.subjects().len(), 2);
    assert!(comparison.subjects().iter().all(|evidence| matches!(evidence, MergeEvidence::ClaimEvaluation { comparison, .. } if comparison.disposition() == MergeSubjectDisposition::CleanChangeLost)));
    assert_eq!(
        grouped.records()[0].evidence().path(),
        ProjectFile::manifest_path()
    );
    let merged = project_commit(
        &repository,
        &[left, right],
        &[(&paths[2], &bytes[2])],
        1_700_000_040,
    );
    let individual = evaluate(&repository, &merged, &ResourceBounds::default()).unwrap();
    assert_eq!(individual.records().len(), 3);
    assert!(
        individual
            .records()
            .iter()
            .all(|record| matches!(record.evidence(), MergeEvidence::ClaimEvaluation { .. }))
    );
    assert!(individual.records().iter().any(|record| matches!(record.evidence(), MergeEvidence::ClaimEvaluation { comparison, .. } if comparison.disposition() == MergeSubjectDisposition::HandEdit)));
}
