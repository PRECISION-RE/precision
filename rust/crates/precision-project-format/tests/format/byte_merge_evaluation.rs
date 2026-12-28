use std::error::Error;

use precision_project_format::{
    ClaimState, EntityFile, EntityFileError, EntityMergeEvaluation, EntityPath, ManifestError,
    ManifestMerge, ManifestMergeEvaluation, MergeError, MergeSide, MergeSubjectDisposition,
    ProjectManifest,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{
    divergent_policy, element, entity_with, numbered_claim, selected_analysis_with_minimum,
};

const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

const INPUT_SIDES: [MergeSide; 5] = [
    MergeSide::Base,
    MergeSide::Parent { index: 0 },
    MergeSide::Parent { index: 1 },
    MergeSide::Parent { index: 2 },
    MergeSide::Committed,
];

#[test]
fn deleted_sole_claim_bytes_preserve_the_unconfirmed_historical_subject() {
    let bounds = ResourceBounds::default();
    let claim = numbered_claim(0x1000, 0);
    let base = EntityFile::builder()
        .element(element(0x1000))
        .claims([claim.clone()])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let changed = EntityFile::builder()
        .element(element(0x1000))
        .claims([claim.clone().retracted()])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let evaluated = EntityMergeEvaluation::evaluate_bytes(
        &EntityPath::for_element(element(0x1000)),
        &base,
        b"",
        &[&changed],
        b"",
        &bounds,
    )
    .unwrap();
    assert_eq!(evaluated.subjects().len(), 1);
    let subject = &evaluated.subjects()[0];
    assert_eq!(subject.claim(), claim.id());
    assert_eq!(subject.base(), ClaimState::Active);
    assert_eq!(
        subject.parents(),
        [ClaimState::Absent, ClaimState::Retracted]
    );
    assert_eq!(subject.committed(), ClaimState::Absent);
    assert_eq!(
        subject.disposition(),
        MergeSubjectDisposition::SideTakenUnconfirmed
    );
}

#[test]
fn parsed_entity_bytes_keep_exact_records_and_all_parent_observations() {
    let bounds = ResourceBounds::default();
    let base = entity_with(0x1000, 1);
    let retracted = EntityFile::builder()
        .element(base.element())
        .claims(
            base.claims()
                .iter()
                .cloned()
                .map(precision_claims::Claim::retracted),
        )
        .build()
        .unwrap();
    let parents = [EntityFile::empty(base.element()), retracted, base.clone()];
    let base_bytes = base.to_bytes().unwrap();
    let parent_bytes = parents.each_ref().map(|parent| parent.to_bytes().unwrap());
    let typed = EntityMergeEvaluation::evaluate(
        Some(&base),
        &parents[0],
        &[&parents[1], &parents[2]],
        &parents[0],
        &bounds,
    )
    .unwrap();
    for committed in parents.iter().chain(std::iter::once(typed.recomputed())) {
        let committed_bytes = committed.to_bytes().unwrap();
        for order in ORDERS {
            let typed = EntityMergeEvaluation::evaluate(
                Some(&base),
                &parents[order[0]],
                &[&parents[order[1]], &parents[order[2]]],
                committed,
                &bounds,
            )
            .unwrap();
            let bytes = EntityMergeEvaluation::evaluate_bytes(
                &base.path(),
                &base_bytes,
                &parent_bytes[order[0]],
                &[&parent_bytes[order[1]], &parent_bytes[order[2]]],
                &committed_bytes,
                &bounds,
            )
            .unwrap();
            assert_eq!(bytes, typed);
            if committed == typed.recomputed() {
                assert_eq!(
                    bytes.subjects()[0].disposition(),
                    MergeSubjectDisposition::DeferredToRecord
                );
            }
        }
    }
}

#[test]
fn parsed_manifest_bytes_keep_exact_members_and_all_parent_observations() {
    let bounds = ResourceBounds::default();
    let manifest =
        |policy, recipe, minimum| {
            ProjectManifest::builder()
                .policy(divergent_policy(policy))
                .selected_analysis(
                    precision_claims::SelectedAnalysisSet::new(vec![
                        selected_analysis_with_minimum(b"namespace", recipe, minimum),
                    ])
                    .unwrap(),
                )
                .build()
        };
    let base = manifest(0, "base", 4);
    let parents = [
        manifest(1, "first", 4),
        manifest(2, "second", 9),
        manifest(1, "first", 4),
    ];
    let merged = ManifestMerge::merge_parents(
        Some(&base),
        &parents[0],
        &[&parents[1], &parents[2]],
        &bounds,
    )
    .unwrap();
    let base_bytes = base.to_bytes().unwrap();
    let parent_bytes = parents.each_ref().map(|parent| parent.to_bytes().unwrap());
    for committed in [
        &base,
        &parents[0],
        merged.merged(),
        &manifest(3, "hand edit", 4),
    ] {
        let committed_bytes = committed.to_bytes().unwrap();
        for order in ORDERS {
            let typed = ManifestMergeEvaluation::evaluate(
                Some(&base),
                &parents[order[0]],
                &[&parents[order[1]], &parents[order[2]]],
                committed,
                &bounds,
            )
            .unwrap();
            let bytes = ManifestMergeEvaluation::evaluate_bytes(
                &base_bytes,
                &parent_bytes[order[0]],
                &[&parent_bytes[order[1]], &parent_bytes[order[2]]],
                &committed_bytes,
                &bounds,
            )
            .unwrap();
            assert_eq!(bytes, typed);
            if committed == merged.merged() {
                assert_eq!(
                    bytes.policy().comparison().disposition(),
                    MergeSubjectDisposition::DeferredToRecord
                );
                assert_eq!(
                    bytes.selections()[0].comparison().disposition(),
                    MergeSubjectDisposition::DeferredToRecord
                );
            }
        }
    }
}

#[test]
fn empty_ancestors_and_single_parent_bytes_preserve_family_absence_rules() {
    let bounds = ResourceBounds::default();
    let entity = entity_with(0x1000, 1);
    let bytes = entity.to_bytes().unwrap();
    assert_eq!(
        EntityMergeEvaluation::evaluate_bytes(&entity.path(), b"", &bytes, &[], &bytes, &bounds)
            .unwrap(),
        EntityMergeEvaluation::evaluate(None, &entity, &[], &entity, &bounds).unwrap(),
    );
    let manifest = ProjectManifest::builder().build();
    let bytes = manifest.to_bytes().unwrap();
    let evaluated =
        ManifestMergeEvaluation::evaluate_bytes(b"", &bytes, &[], &bytes, &bounds).unwrap();
    assert_eq!(
        evaluated,
        ManifestMergeEvaluation::evaluate(None, &manifest, &[], &manifest, &bounds).unwrap()
    );
    assert_eq!(evaluated.policy().base(), None);
    assert!(matches!(
        ManifestMergeEvaluation::evaluate_bytes(b"", b"", &[], &bytes, &bounds),
        Err(MergeError::Manifest {
            side: MergeSide::Parent { index: 0 },
            source: ManifestError::MissingFinalNewline
        }),
    ));
    assert!(matches!(
        ManifestMergeEvaluation::evaluate_bytes(b"", &bytes, &[b""], &bytes, &bounds),
        Err(MergeError::Manifest {
            side: MergeSide::Parent { index: 1 },
            source: ManifestError::MissingFinalNewline
        }),
    ));
    assert!(matches!(
        ManifestMergeEvaluation::evaluate_bytes(b"", &bytes, &[], b"", &bounds),
        Err(MergeError::Manifest {
            side: MergeSide::Committed,
            source: ManifestError::MissingFinalNewline
        }),
    ));
}

#[test]
fn malformed_versions_keep_their_original_family_side_and_source() {
    let bounds = ResourceBounds::default();
    let entity = entity_with(0x1000, 1);
    let entity_bytes = entity.to_bytes().unwrap();
    let manifest_bytes = ProjectManifest::builder().build().to_bytes().unwrap();
    for (position, expected_side) in INPUT_SIDES.into_iter().enumerate() {
        let mut versions = [entity_bytes.as_slice(); 5];
        versions[position] = b"not a complete record";
        let error = EntityMergeEvaluation::evaluate_bytes(
            &entity.path(),
            versions[0],
            versions[1],
            &versions[2..4],
            versions[4],
            &bounds,
        )
        .unwrap_err();
        assert!(
            matches!(error, MergeError::Entity { side, source: EntityFileError::MissingFinalNewline } if side == expected_side)
        );
        assert!(matches!(
            error.source().unwrap().downcast_ref::<EntityFileError>(),
            Some(EntityFileError::MissingFinalNewline)
        ));
        let mut versions = [manifest_bytes.as_slice(); 5];
        versions[position] = b"not a complete record";
        let error = ManifestMergeEvaluation::evaluate_bytes(
            versions[0],
            versions[1],
            &versions[2..4],
            versions[4],
            &bounds,
        )
        .unwrap_err();
        assert!(
            matches!(error, MergeError::Manifest { side, source: ManifestError::MissingFinalNewline } if side == expected_side)
        );
        assert!(matches!(
            error.source().unwrap().downcast_ref::<ManifestError>(),
            Some(ManifestError::MissingFinalNewline)
        ));
    }
}

#[test]
fn oversized_versions_fail_at_admission_before_parsing_with_precise_causes() {
    let entity = entity_with(0x1000, 1);
    for (valid, entity_family) in [
        (entity.to_bytes().unwrap(), true),
        (
            ProjectManifest::builder().build().to_bytes().unwrap(),
            false,
        ),
    ] {
        let limit = u64::try_from(valid.len()).unwrap();
        let bounds = ResourceBounds::builder()
            .project_file_size_bytes(limit)
            .build();
        let oversized = vec![b'x'; valid.len() + 1];
        for (position, expected_side) in INPUT_SIDES.into_iter().enumerate() {
            let mut versions = [valid.as_slice(); 5];
            versions[position] = &oversized;
            let error = if entity_family {
                EntityMergeEvaluation::evaluate_bytes(
                    &entity.path(),
                    versions[0],
                    versions[1],
                    &versions[2..4],
                    versions[4],
                    &bounds,
                )
                .unwrap_err()
            } else {
                ManifestMergeEvaluation::evaluate_bytes(
                    versions[0],
                    versions[1],
                    &versions[2..4],
                    versions[4],
                    &bounds,
                )
                .unwrap_err()
            };
            let side = match &error {
                MergeError::Entity { side, .. } if entity_family => *side,
                MergeError::Manifest { side, .. } if !entity_family => *side,
                _ => panic!("wrong refusal family: {error:?}"),
            };
            assert_eq!(side, expected_side);
            let mut cause: &dyn Error = &error;
            while cause.downcast_ref::<ResourceBoundError>().is_none() {
                cause = cause
                    .source()
                    .expect("original admission cause must be preserved");
            }
            assert!(
                matches!(cause.downcast_ref::<ResourceBoundError>(), Some(ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectFileSize, limit: actual_limit, attempted,
            }) if *actual_limit == limit && *attempted == limit + 1)
            );
        }
    }
}

#[test]
fn committed_entities_must_be_canonical_and_belong_to_the_checked_path() {
    let bounds = ResourceBounds::default();
    let entity = entity_with(0x1000, 1);
    let valid = entity.to_bytes().unwrap();
    let mut noncanonical = vec![b' '];
    noncanonical.extend_from_slice(&valid);
    let error = EntityMergeEvaluation::evaluate_bytes(
        &entity.path(),
        &valid,
        &valid,
        &[],
        &noncanonical,
        &bounds,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        MergeError::Entity {
            side: MergeSide::Committed,
            source: EntityFileError::Record { line: 1, .. }
        }
    ));
    let foreign = entity_with(0x2000, 1).to_bytes().unwrap();
    let error = EntityMergeEvaluation::evaluate_bytes(
        &entity.path(),
        &valid,
        &valid,
        &[],
        &foreign,
        &bounds,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        MergeError::Entity {
            side: MergeSide::Committed,
            source: EntityFileError::ForeignElement { line: 1, .. }
        }
    ));
    let manifest = ProjectManifest::builder().build().to_bytes().unwrap();
    let mut noncanonical = vec![b' '];
    noncanonical.extend_from_slice(&manifest);
    assert!(matches!(
        ManifestMergeEvaluation::evaluate_bytes(&manifest, &manifest, &[], &noncanonical, &bounds),
        Err(MergeError::Manifest {
            side: MergeSide::Committed,
            source: ManifestError::Record(_)
        }),
    ));
}

#[test]
fn invalid_json_is_never_treated_as_absent_historical_content() {
    let bounds = ResourceBounds::default();
    let entity = entity_with(0x1000, 1);
    let entity_bytes = entity.to_bytes().unwrap();
    let manifest_bytes = ProjectManifest::builder().build().to_bytes().unwrap();
    for (position, expected_side) in INPUT_SIDES.into_iter().enumerate() {
        let mut versions = [entity_bytes.as_slice(); 5];
        versions[position] = b"invalid JSON\n";
        let error = EntityMergeEvaluation::evaluate_bytes(
            &entity.path(),
            versions[0],
            versions[1],
            &versions[2..4],
            versions[4],
            &bounds,
        )
        .unwrap_err();
        assert!(
            matches!(error, MergeError::Entity { side, source: EntityFileError::Record { line: 1, .. } } if side == expected_side)
        );
        let mut versions = [manifest_bytes.as_slice(); 5];
        versions[position] = b"invalid JSON\n";
        let error = ManifestMergeEvaluation::evaluate_bytes(
            versions[0],
            versions[1],
            &versions[2..4],
            versions[4],
            &bounds,
        )
        .unwrap_err();
        let MergeError::Manifest {
            side,
            source: ManifestError::UnreadableFormat(source),
        } = error
        else {
            panic!("invalid JSON must preserve the original format probe refusal: {error:?}");
        };
        assert_eq!(side, expected_side);
        assert!(source.is_syntax());
    }
}

#[test]
fn every_entity_input_obeys_record_count_and_record_size_admission() {
    let entity = entity_with(0x1000, 2);
    let bytes = entity.to_bytes().unwrap();
    let line_size = u64::try_from(
        bytes
            .split(|byte| *byte == b'\n')
            .map(<[u8]>::len)
            .max()
            .unwrap(),
    )
    .unwrap();
    for (bounds, expected_bound, limit, attempted) in [
        (
            ResourceBounds::builder().project_record_count(1).build(),
            ResourceBound::ProjectRecordCount,
            1,
            2,
        ),
        (
            ResourceBounds::builder()
                .project_record_size_bytes(line_size - 1)
                .build(),
            ResourceBound::ProjectRecordSize,
            line_size - 1,
            line_size,
        ),
    ] {
        for (position, expected_side) in INPUT_SIDES.into_iter().enumerate() {
            let mut versions = [b"".as_slice(); 5];
            versions[position] = &bytes;
            let error = EntityMergeEvaluation::evaluate_bytes(
                &entity.path(),
                versions[0],
                versions[1],
                &versions[2..4],
                versions[4],
                &bounds,
            )
            .unwrap_err();
            let MergeError::Entity {
                side,
                source: EntityFileError::Bound(source),
            } = error
            else {
                panic!("record admission must retain its original cause: {error:?}");
            };
            assert_eq!(side, expected_side);
            assert!(
                matches!(source, ResourceBoundError::LimitReached { bound, limit: actual_limit, attempted: actual }
                if bound == expected_bound && actual_limit == limit && actual == attempted)
            );
        }
    }
}

#[test]
fn historical_byte_evaluation_admits_the_complete_recomputed_output() {
    let bounds = ResourceBounds::default();
    let parents = [0, 1, 2].map(|index| {
        EntityFile::builder()
            .element(element(0x1000))
            .claims([numbered_claim(0x1000, index)])
            .build()
            .unwrap()
            .to_bytes()
            .unwrap()
    });
    let path = EntityPath::for_element(element(0x1000));
    let complete = EntityMergeEvaluation::evaluate_bytes(
        &path,
        b"",
        &parents[0],
        &[&parents[1], &parents[2]],
        b"",
        &bounds,
    )
    .unwrap();
    let attempted = u64::try_from(complete.recomputed().to_bytes().unwrap().len()).unwrap();
    let restricted = ResourceBounds::builder()
        .project_file_size_bytes(attempted - 1)
        .build();
    for parent in &parents {
        EntityFile::parse(path.element(), parent, &restricted).unwrap();
    }
    let error = EntityMergeEvaluation::evaluate_bytes(
        &path,
        b"",
        &parents[0],
        &[&parents[1], &parents[2]],
        b"",
        &restricted,
    )
    .unwrap_err();
    assert!(
        matches!(error, MergeError::WriteEntity(EntityFileError::Bound(ResourceBoundError::LimitReached {
        bound: ResourceBound::ProjectFileSize, limit, attempted: actual,
    })) if limit == attempted - 1 && actual == attempted)
    );
    let exact = ResourceBounds::builder()
        .project_file_size_bytes(attempted)
        .build();
    assert_eq!(
        EntityMergeEvaluation::evaluate_bytes(
            &path,
            b"",
            &parents[0],
            &[&parents[1], &parents[2]],
            b"",
            &exact,
        )
        .unwrap(),
        complete
    );
}
