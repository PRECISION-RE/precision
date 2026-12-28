use std::error::Error;

use precision_attribution::TrackingLevel;
use precision_project_format::{
    ClaimState, ConflictFile, EntityFile, EntityFileError, FileMerge, ManifestMerge, MergeError,
    MergeEvidence, MergeRecord, MergeReviewFile, MergeSide, ProjectFile, ProjectManifest,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{
    conflict_review, divergent_policy, element, merge_record, merge_review, numbered_claim, path_of,
};

const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

#[test]
fn exact_entity_recomputation_excludes_another_claim_and_keeps_known_contests() {
    let bounds = ResourceBounds::default();
    let original = numbered_claim(0x1000, 0);
    let old = MergeRecord::builder()
        .merge(MergeEvidence::ClaimDeletion {
            element: element(0x1000),
            claim: numbered_claim(0x1000, 1).id(),
            base: ClaimState::Active,
            kept: ClaimState::Retracted,
        })
        .bounds(&bounds)
        .build()
        .unwrap();
    let regenerated = merge_record(0x1000, vec![]);
    let file = |state: ClaimState, records: Vec<MergeRecord>| {
        EntityFile::builder()
            .element(element(0x1000))
            .claims(
                state
                    .status()
                    .map(|status| original.clone().with_status(status)),
            )
            .records(records)
            .build()
            .unwrap()
            .to_bytes()
            .unwrap()
    };
    let base = file(ClaimState::Active, vec![old.clone()]);
    for known in [false, true] {
        let mut records = vec![old.clone()];
        if known {
            records.push(regenerated.clone());
        }
        let parents = [
            file(ClaimState::Absent, records),
            file(ClaimState::Retracted, vec![old.clone()]),
            base.clone(),
        ];
        for order in ORDERS {
            let merged = FileMerge::merge_parents(
                &path_of(0x1000),
                &base,
                &parents[order[0]],
                &[&parents[order[1]], &parents[order[2]]],
                &bounds,
            )
            .unwrap();
            assert_eq!(
                merged.recomputed_record_ids(),
                &[regenerated.identity().unwrap()].into_iter().collect()
            );
            assert_eq!(merged.new_records().len(), usize::from(!known));
            assert_eq!(merged.carried_records().len(), 1 + usize::from(known));
            assert!(
                !merged
                    .recomputed_record_ids()
                    .contains(&old.identity().unwrap())
            );
        }
    }
}

#[test]
fn entity_states_and_fresh_evidence_are_symmetric_across_every_parent_combination() {
    let bounds = ResourceBounds::default();
    let claim = numbered_claim(0x1000, 0);
    let file = |state: ClaimState| {
        EntityFile::builder()
            .element(element(0x1000))
            .claims(
                state
                    .status()
                    .map(|status| claim.clone().with_status(status)),
            )
            .build()
            .unwrap()
            .to_bytes()
            .unwrap()
    };
    let states = [
        ClaimState::Absent,
        ClaimState::Active,
        ClaimState::Retracted,
    ];
    for base in states {
        for first in states {
            for second in states {
                for third in states {
                    let parents = [first, second, third];
                    let changed: Vec<_> = states
                        .into_iter()
                        .filter(|state| *state != base && parents.contains(state))
                        .collect();
                    let (kept, contested) = match changed.as_slice() {
                        [] => (base, false),
                        [state] => (*state, false),
                        _ => match base {
                            ClaimState::Absent => (ClaimState::Retracted, false),
                            ClaimState::Active => (ClaimState::Retracted, true),
                            ClaimState::Retracted => (ClaimState::Active, true),
                        },
                    };
                    let parent_files = parents.map(file);
                    let mut observed = Vec::new();
                    for order in ORDERS {
                        let merged = FileMerge::merge_parents(
                            &path_of(0x1000),
                            &file(base),
                            &parent_files[order[0]],
                            &[&parent_files[order[1]], &parent_files[order[2]]],
                            &bounds,
                        )
                        .unwrap();
                        assert_eq!(merged.conflicted(), contested);
                        assert_eq!(merged.new_records().len(), usize::from(contested));
                        assert_eq!(merged.carried_records(), []);
                        let effective = if merged.bytes().is_empty() {
                            ClaimState::Absent
                        } else {
                            let entity =
                                EntityFile::parse(element(0x1000), merged.bytes(), &bounds)
                                    .unwrap();
                            ClaimState::of(entity.get(&claim.id()))
                        };
                        assert_eq!(effective, kept);
                        observed.push(merged.bytes().to_vec());
                    }
                    assert!(observed.iter().all(|bytes| bytes == &observed[0]));
                }
            }
        }
    }
}

#[test]
fn file_dispatch_preserves_all_manifest_alternatives() {
    let bounds = ResourceBounds::default();
    let base = ProjectManifest::builder()
        .policy(divergent_policy(0))
        .build();
    let parents = [1, 2, 3].map(|index| {
        ProjectManifest::builder()
            .policy(divergent_policy(index))
            .build()
    });
    let expected = ManifestMerge::merge_parents(
        Some(&base),
        &parents[0],
        &[&parents[1], &parents[2]],
        &bounds,
    )
    .unwrap();
    let bytes = parents.map(|parent| parent.to_bytes().unwrap());
    for order in ORDERS {
        let merged = FileMerge::merge_parents(
            &ProjectFile::manifest_path(),
            &base.to_bytes().unwrap(),
            &bytes[order[0]],
            &[&bytes[order[1]], &bytes[order[2]]],
            &bounds,
        )
        .unwrap();
        assert_eq!(merged.bytes(), expected.merged().to_bytes().unwrap());
        assert_eq!(merged.new_records(), expected.records().new_records());
        assert_eq!(
            merged.recomputed_record_ids(),
            expected.records().generated_record_ids()
        );
        assert_eq!(
            merged.carried_records(),
            expected.records().carried_records()
        );
    }
}

#[test]
fn both_immutable_review_families_honor_every_parent_removal_and_addition() {
    let bounds = ResourceBounds::default();
    let conflict = |names: &[&str]| {
        let review = conflict_review(0x1000, "base", TrackingLevel::Complete);
        ConflictFile::new(
            review.conflict().id(),
            names
                .iter()
                .map(|name| conflict_review(0x1000, name, TrackingLevel::Complete)),
        )
        .unwrap()
    };
    let record = merge_record(0x1000, vec![]);
    let review = |names: &[&str]| {
        MergeReviewFile::new(
            record.identity().unwrap(),
            names
                .iter()
                .map(|name| merge_review(record.clone(), name, None).unwrap()),
        )
        .unwrap()
    };
    let conflict_base = conflict(&["base"]);
    let review_base = review(&["base"]);
    for (path, base, parents, expected) in [
        (
            conflict_base.path().relative_path(),
            conflict_base.to_bytes().unwrap(),
            [
                conflict(&["base", "first"]).to_bytes().unwrap(),
                conflict(&["base"]).to_bytes().unwrap(),
                conflict(&["third"]).to_bytes().unwrap(),
            ],
            conflict(&["first", "third"]).to_bytes().unwrap(),
        ),
        (
            review_base.path().relative_path(),
            review_base.to_bytes().unwrap(),
            [
                review(&["base", "first"]).to_bytes().unwrap(),
                review(&["base"]).to_bytes().unwrap(),
                review(&["third"]).to_bytes().unwrap(),
            ],
            review(&["first", "third"]).to_bytes().unwrap(),
        ),
    ] {
        for order in ORDERS {
            let merged = FileMerge::merge_parents(
                &path,
                &base,
                &parents[order[0]],
                &[&parents[order[1]], &parents[order[2]]],
                &bounds,
            )
            .unwrap();
            assert_eq!(merged.bytes(), expected);
            assert!(!merged.conflicted());
            assert_eq!(merged.recomputed_record_ids().len(), 0);
        }
        let projected = FileMerge::merge_parents(&path, &base, &base, &[], &bounds).unwrap();
        assert_eq!(projected.bytes(), base);
    }
}

#[test]
fn every_refused_family_keeps_the_actual_parent_index_and_original_cause() {
    let bounds = ResourceBounds::default();
    let record = merge_record(0x1000, vec![]);
    let conflict = conflict_review(0x1000, "base", TrackingLevel::Complete);
    let paths = [
        path_of(0x1000),
        ProjectFile::manifest_path(),
        ConflictFile::empty(conflict.conflict().id())
            .path()
            .relative_path(),
        MergeReviewFile::empty(record.identity().unwrap())
            .path()
            .relative_path(),
    ];
    for path in paths {
        let kind = ProjectFile::classify(&path).unwrap();
        let valid = if matches!(kind, ProjectFile::Manifest) {
            ProjectManifest::builder().build().to_bytes().unwrap()
        } else {
            Vec::new()
        };
        for invalid_index in [0, 1, 2] {
            let mut parents = [valid.as_slice(); 3];
            parents[invalid_index] = b"invalid canonical record\n";
            let error = FileMerge::merge_parents(&path, b"", parents[0], &parents[1..], &bounds)
                .unwrap_err();
            let side = match (&kind, &error) {
                (ProjectFile::Entity(_), MergeError::Entity { side, .. })
                | (ProjectFile::Manifest, MergeError::Manifest { side, .. })
                | (ProjectFile::Conflict(_), MergeError::Conflict { side, .. })
                | (ProjectFile::MergeReview(_), MergeError::MergeReview { side, .. }) => *side,
                _ => panic!("wrong refused family: {error:?}"),
            };
            assert_eq!(
                side,
                MergeSide::Parent {
                    index: invalid_index
                }
            );
            assert_eq!(side.to_string(), format!("parent {invalid_index}"));
            assert!(error.source().is_some());
        }
        let error =
            FileMerge::merge_parents(&path, b"invalid canonical record\n", &valid, &[], &bounds)
                .unwrap_err();
        let (MergeError::Entity { side, .. }
        | MergeError::Manifest { side, .. }
        | MergeError::Conflict { side, .. }
        | MergeError::MergeReview { side, .. }) = error
        else {
            panic!("wrong ancestor error: {error:?}");
        };
        assert_eq!(side, MergeSide::Base);
    }
    assert!(matches!(
        FileMerge::merge_parents(&ProjectFile::manifest_path(), b"", b"", &[], &bounds),
        Err(MergeError::Manifest {
            side: MergeSide::Parent { index: 0 },
            ..
        })
    ));
}

#[test]
fn entity_union_is_admitted_only_after_every_parent_has_contributed() {
    let parents = [0, 1, 2].map(|index| {
        EntityFile::builder()
            .element(element(0x1000))
            .claims([numbered_claim(0x1000, index)])
            .build()
            .unwrap()
            .to_bytes()
            .unwrap()
    });
    let complete = FileMerge::merge_parents(
        &path_of(0x1000),
        b"",
        &parents[0],
        &[&parents[1], &parents[2]],
        &ResourceBounds::default(),
    )
    .unwrap();
    let attempted = u64::try_from(complete.bytes().len()).unwrap();
    let bounds = ResourceBounds::builder()
        .project_file_size_bytes(attempted - 1)
        .build();
    for parent in &parents {
        EntityFile::parse(element(0x1000), parent, &bounds).unwrap();
    }
    let error = FileMerge::merge_parents(
        &path_of(0x1000),
        b"",
        &parents[0],
        &[&parents[1], &parents[2]],
        &bounds,
    )
    .unwrap_err();
    assert!(
        matches!(error, MergeError::WriteEntity(EntityFileError::Bound(
        ResourceBoundError::LimitReached {bound:ResourceBound::ProjectFileSize, limit, attempted:actual}
    )) if limit == attempted - 1 && actual == attempted)
    );
    let exact = ResourceBounds::builder()
        .project_file_size_bytes(attempted)
        .build();
    assert_eq!(
        FileMerge::merge_parents(
            &path_of(0x1000),
            b"",
            &parents[0],
            &[&parents[1], &parents[2]],
            &exact
        )
        .unwrap()
        .bytes(),
        complete.bytes()
    );
}

#[test]
fn immutable_review_output_limits_apply_to_the_complete_parent_union() {
    let record = merge_record(0x1000, vec![]);
    let identity = record.identity().unwrap();
    let conflict = conflict_review(0x1000, "first", TrackingLevel::Complete)
        .conflict()
        .id();
    let conflict_parent = |name| {
        ConflictFile::new(
            conflict,
            [conflict_review(0x1000, name, TrackingLevel::Complete)],
        )
        .unwrap()
        .to_bytes()
        .unwrap()
    };
    let merge_parent = |name| {
        MergeReviewFile::new(
            identity,
            [merge_review(record.clone(), name, None).unwrap()],
        )
        .unwrap()
        .to_bytes()
        .unwrap()
    };
    let bounds = ResourceBounds::builder().project_record_count(2).build();
    for (path, parents) in [
        (
            ConflictFile::empty(conflict).path().relative_path(),
            ["first", "second", "third"].map(conflict_parent),
        ),
        (
            MergeReviewFile::empty(identity).path().relative_path(),
            ["first", "second", "third"].map(merge_parent),
        ),
    ] {
        let error = FileMerge::merge_parents(
            &path,
            b"",
            &parents[0],
            &[&parents[1], &parents[2]],
            &bounds,
        )
        .unwrap_err();
        assert!(matches!(
            error,
            MergeError::WriteConflict(_) | MergeError::WriteMergeReview(_)
        ));
        let mut cause: &dyn Error = &error;
        while cause.downcast_ref::<ResourceBoundError>().is_none() {
            cause = cause
                .source()
                .expect("original bound error must remain in the source chain");
        }
        assert!(matches!(
            cause.downcast_ref::<ResourceBoundError>().unwrap(),
            ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordCount,
                limit: 2,
                attempted: 3,
            }
        ));
    }
}
