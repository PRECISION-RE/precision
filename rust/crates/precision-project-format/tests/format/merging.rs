//! The claim-level three-way merge, in process and through the merge-driver entry point.

use precision_binary_model::InputIdentity;
use precision_claims::{Combiner, FactKind, KindPolicy, Policy, RankEntry, SourceClass};
use precision_project_format::{
    ClaimState, EntityFile, EntityMerge, FileMerge, ManifestConflict, ManifestMerge, MergeConflict,
    MergeError, MergeSide, ProjectManifest,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use proptest::prelude::*;

use crate::common::{element, entity_with, numbered_claim, path_of};

fn bounds() -> ResourceBounds {
    ResourceBounds::default()
}

fn file_of(claims: &[precision_claims::Claim]) -> EntityFile {
    EntityFile::builder()
        .element(element(0x1000))
        .claims(claims.iter().cloned())
        .build()
        .unwrap()
}

#[test]
fn merging_an_unchanged_side_returns_the_other_side() {
    let base = entity_with(0x1000, 3);
    let theirs = file_of(&[
        numbered_claim(0x1000, 0),
        numbered_claim(0x1000, 1),
        numbered_claim(0x1000, 7),
        numbered_claim(0x1000, 1).retracted(),
    ]);
    let merge = EntityMerge::merge(Some(&base), &base, &theirs, &bounds()).unwrap();
    assert_eq!(merge.merged(), &theirs);
    assert_eq!(merge.conflicts(), []);
    let mirrored = EntityMerge::merge(Some(&base), &theirs, &base, &bounds()).unwrap();
    assert_eq!(mirrored.merged(), &theirs);
}

#[test]
fn claims_added_on_both_sides_are_all_kept() {
    let base = entity_with(0x1000, 1);
    let ours = file_of(&[numbered_claim(0x1000, 0), numbered_claim(0x1000, 10)]);
    let theirs = file_of(&[numbered_claim(0x1000, 0), numbered_claim(0x1000, 20)]);
    let merge = EntityMerge::merge(Some(&base), &ours, &theirs, &bounds()).unwrap();
    assert_eq!(merge.merged().claims().len(), 3);
    assert_eq!(merge.conflicts(), []);
}

#[test]
fn a_retraction_on_one_side_wins_over_the_unchanged_claim_on_the_other() {
    let base = file_of(&[numbered_claim(0x1000, 0)]);
    let ours = file_of(&[numbered_claim(0x1000, 0).retracted()]);
    let merge = EntityMerge::merge(Some(&base), &ours, &base, &bounds()).unwrap();
    assert_eq!(merge.merged(), &ours);
}

#[test]
fn a_claim_added_active_on_one_side_and_retracted_on_the_other_ends_retracted() {
    let base = file_of(&[]);
    let ours = file_of(&[numbered_claim(0x1000, 0)]);
    let theirs = file_of(&[numbered_claim(0x1000, 0).retracted()]);
    let merge = EntityMerge::merge(Some(&base), &ours, &theirs, &bounds()).unwrap();
    assert_eq!(merge.merged(), &theirs);
    assert_eq!(merge.conflicts(), []);
}

#[test]
fn a_claim_one_side_deleted_and_the_other_retracted_is_kept_retracted_and_reported() {
    let claim = numbered_claim(0x1000, 0);
    let base = file_of(std::slice::from_ref(&claim));
    let ours = file_of(&[]);
    let theirs = file_of(&[claim.clone().retracted()]);
    let merge = EntityMerge::merge(Some(&base), &ours, &theirs, &bounds()).unwrap();
    assert_eq!(merge.merged().claims(), theirs.claims());
    assert_eq!(merge.merged().records().len(), 1);
    let expected = MergeConflict::builder()
        .claim(claim.id())
        .base(ClaimState::Active)
        .ours(ClaimState::Absent)
        .theirs(ClaimState::Retracted)
        .build();
    assert_eq!(merge.conflicts(), [expected]);
    let mirrored = EntityMerge::merge(Some(&base), &theirs, &ours, &bounds()).unwrap();
    assert_eq!(mirrored.merged(), merge.merged());
    assert_eq!(mirrored.conflicts(), [expected.swapped()]);
}

#[test]
fn files_about_different_elements_are_not_merged() {
    let ours = entity_with(0x1000, 1);
    let theirs = entity_with(0x2000, 1);
    assert!(matches!(
        EntityMerge::merge(None, &ours, &theirs, &bounds()),
        Err(MergeError::ElementMismatch)
    ));
}

#[test]
fn the_merge_driver_writes_what_the_in_process_merge_writes() {
    let base = entity_with(0x1000, 2);
    let ours = file_of(&[
        numbered_claim(0x1000, 0),
        numbered_claim(0x1000, 1),
        numbered_claim(0x1000, 5),
    ]);
    let theirs = file_of(&[
        numbered_claim(0x1000, 0).retracted(),
        numbered_claim(0x1000, 1),
    ]);
    let in_process = EntityMerge::merge(Some(&base), &ours, &theirs, &bounds()).unwrap();
    let driven = FileMerge::merge(
        &path_of(0x1000),
        &base.to_bytes().unwrap(),
        &ours.to_bytes().unwrap(),
        &theirs.to_bytes().unwrap(),
        &bounds(),
    )
    .unwrap();
    assert_eq!(driven.bytes(), in_process.merged().to_bytes().unwrap());
    assert_eq!(driven.conflicted(), !in_process.conflicts().is_empty());
}

#[test]
fn a_file_both_sides_added_merges_against_an_empty_ancestor() {
    let ours = file_of(&[numbered_claim(0x1000, 0)]);
    let theirs = file_of(&[numbered_claim(0x1000, 1)]);
    let driven = FileMerge::merge(
        &path_of(0x1000),
        b"",
        &ours.to_bytes().unwrap(),
        &theirs.to_bytes().unwrap(),
        &bounds(),
    )
    .unwrap();
    let in_process = EntityMerge::merge(None, &ours, &theirs, &bounds()).unwrap();
    assert_eq!(driven.bytes(), in_process.merged().to_bytes().unwrap());
    assert!(!driven.conflicted());
}

#[test]
fn merged_entity_growth_is_admitted_before_bytes_are_returned() {
    let ours = file_of(&[numbered_claim(0x1000, 0)]);
    let theirs = file_of(&[numbered_claim(0x1000, 1)]);
    let expected = file_of(&[numbered_claim(0x1000, 0), numbered_claim(0x1000, 1)]);
    let ours_bytes = ours.to_bytes().unwrap();
    let theirs_bytes = theirs.to_bytes().unwrap();
    let expected_bytes = expected.to_bytes().unwrap();
    let exact = ResourceBounds::builder()
        .project_record_count(2)
        .project_file_size_bytes(expected_bytes.len() as u64)
        .build();
    let merge = |bounds: &ResourceBounds| {
        assert_eq!(
            EntityFile::parse(ours.element(), &ours_bytes, bounds).unwrap(),
            ours
        );
        assert_eq!(
            EntityFile::parse(theirs.element(), &theirs_bytes, bounds).unwrap(),
            theirs
        );
        FileMerge::merge(&path_of(0x1000), b"", &ours_bytes, &theirs_bytes, bounds)
    };
    let admitted = merge(&exact).unwrap();
    assert_eq!(admitted.bytes(), expected_bytes);
    assert!(!admitted.conflicted());
    assert_eq!(
        EntityFile::parse(ours.element(), admitted.bytes(), &exact).unwrap(),
        expected
    );
    for (bounds, bound, limit, attempted) in [
        (
            ResourceBounds::builder().project_record_count(1).build(),
            ResourceBound::ProjectRecordCount,
            1,
            2,
        ),
        (
            ResourceBounds::builder()
                .project_file_size_bytes(expected_bytes.len() as u64 - 1)
                .build(),
            ResourceBound::ProjectFileSize,
            expected_bytes.len() as u64 - 1,
            expected_bytes.len() as u64,
        ),
    ] {
        let refused = merge(&bounds).unwrap_err();
        assert!(
            matches!(&refused, MergeError::WriteEntity(precision_project_format::EntityFileError::Bound(
            ResourceBoundError::LimitReached { bound: actual, limit: actual_limit, attempted: actual_attempted }
        )) if *actual == bound && *actual_limit == limit && *actual_attempted == attempted)
        );
        let entity = std::error::Error::source(&refused).unwrap();
        assert!(
            entity
                .downcast_ref::<precision_project_format::EntityFileError>()
                .is_some()
        );
        assert!(
            std::error::Error::source(entity)
                .unwrap()
                .downcast_ref::<ResourceBoundError>()
                .is_some()
        );
        assert!(EntityFile::parse(ours.element(), &expected_bytes, &bounds).is_err());
    }
    assert_eq!(merge(&exact).unwrap().bytes(), expected_bytes);
}

#[test]
fn merged_entity_records_keep_exact_individual_byte_admission() {
    let ours = file_of(&[numbered_claim(0x1000, 0)]);
    let theirs = file_of(&[numbered_claim(0x1000, 1)]);
    let ours_bytes = ours.to_bytes().unwrap();
    let theirs_bytes = theirs.to_bytes().unwrap();
    let record_bytes = ours_bytes.len().max(theirs_bytes.len()) - 1;
    let exact = ResourceBounds::builder()
        .project_record_size_bytes(record_bytes as u64)
        .build();
    let admitted =
        FileMerge::merge(&path_of(0x1000), b"", &ours_bytes, &theirs_bytes, &exact).unwrap();
    let expected = file_of(&[numbered_claim(0x1000, 0), numbered_claim(0x1000, 1)]);
    assert_eq!(
        EntityFile::parse(ours.element(), admitted.bytes(), &exact).unwrap(),
        expected
    );
    let one_over = ResourceBounds::builder()
        .project_record_size_bytes(record_bytes as u64 - 1)
        .build();
    assert!(matches!(
        FileMerge::merge(&path_of(0x1000), b"", &ours_bytes, &theirs_bytes, &one_over),
        Err(MergeError::Entity {
            source: precision_project_format::EntityFileError::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::ProjectRecordSize,
                    ..
                }
            ),
            ..
        })
    ));
}

#[test]
fn the_merge_driver_signals_a_conflict() {
    let claim = numbered_claim(0x1000, 0);
    let base = file_of(std::slice::from_ref(&claim));
    let theirs = file_of(&[claim.retracted()]);
    let driven = FileMerge::merge(
        &path_of(0x1000),
        &base.to_bytes().unwrap(),
        b"",
        &theirs.to_bytes().unwrap(),
        &bounds(),
    )
    .unwrap();
    assert!(driven.conflicted());
}

#[test]
fn a_refused_version_is_never_replaced_by_a_guess() {
    let good = entity_with(0x1000, 1).to_bytes().unwrap();
    let error = FileMerge::merge(
        &path_of(0x1000),
        &good,
        &good,
        b"{ not a record }\n",
        &bounds(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        MergeError::Entity {
            side: MergeSide::Theirs,
            ..
        }
    ));
}

#[test]
fn a_path_outside_the_tree_is_refused() {
    let good = entity_with(0x1000, 1).to_bytes().unwrap();
    assert!(matches!(
        FileMerge::merge("precision/notes.txt", &good, &good, &good, &bounds()),
        Err(MergeError::Path(_))
    ));
}

fn input(content: &[u8]) -> InputIdentity {
    InputIdentity::of_content(content)
}

fn manifest(inputs: &[&[u8]], policy: Policy) -> ProjectManifest {
    ProjectManifest::builder()
        .inputs(inputs.iter().map(|content| input(content)).collect())
        .policy(policy)
        .build()
}

fn heuristic_first_policy() -> Policy {
    let base = Policy::default();
    Policy::builder()
        .names(
            KindPolicy::builder()
                .combiner(Combiner::PrimaryWithAliases)
                .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
                .build(),
        )
        .comments(base.base(FactKind::Comment).clone())
        .build()
        .unwrap()
}

#[test]
fn the_inputs_of_the_manifests_merge_as_a_set() {
    let base = manifest(&[b"kept", b"dropped"], Policy::default());
    let ours = manifest(&[b"kept", b"dropped", b"ours"], Policy::default());
    let theirs = manifest(&[b"kept", b"theirs"], Policy::default());
    let merge = ManifestMerge::merge(Some(&base), &ours, &theirs, &bounds()).unwrap();
    let expected = manifest(&[b"kept", b"ours", b"theirs"], Policy::default());
    assert_eq!(merge.merged(), &expected);
    assert_eq!(merge.conflicts(), []);
    let mirrored = ManifestMerge::merge(Some(&base), &theirs, &ours, &bounds()).unwrap();
    assert_eq!(mirrored.merged(), &expected);
}

#[test]
fn a_policy_changed_on_one_side_only_is_taken() {
    let base = manifest(&[], Policy::default());
    let changed = manifest(&[], heuristic_first_policy());
    let merge = ManifestMerge::merge(Some(&base), &base, &changed, &bounds()).unwrap();
    assert_eq!(merge.merged(), &changed);
    assert_eq!(merge.conflicts(), []);
    let mirrored = ManifestMerge::merge(Some(&base), &changed, &base, &bounds()).unwrap();
    assert_eq!(mirrored.merged(), &changed);
}

#[test]
fn a_policy_changed_differently_on_both_sides_retains_the_base_and_evidence() {
    let base = manifest(&[], Policy::default());
    let ours = manifest(&[], heuristic_first_policy());
    let record = precision_attribution::AttributionRecord::builder()
        .client(precision_attribution::ClientName::new("cli").unwrap())
        .author(precision_attribution::AuthorName::new("operator").unwrap())
        .build();
    let other_policy = Policy::builder()
        .names(
            KindPolicy::builder()
                .combiner(Combiner::PrimaryWithAliases)
                .ranking(vec![RankEntry::any(SourceClass::LlmSuggestion)])
                .build(),
        )
        .comments(Policy::default().base(FactKind::Comment).clone())
        .overrides(vec![
            precision_claims::PolicyOverride::builder()
                .target(precision_claims::OverrideTarget::Kind {
                    kind: FactKind::Name,
                })
                .policy(
                    KindPolicy::builder()
                        .combiner(Combiner::PrimaryWithAliases)
                        .ranking(Vec::new())
                        .build(),
                )
                .decided_by(precision_attribution::TrackingLevel::Complete.project(&record))
                .build(),
        ])
        .build()
        .unwrap();
    let theirs = manifest(&[], other_policy);
    let merge = ManifestMerge::merge(Some(&base), &ours, &theirs, &bounds()).unwrap();
    assert_eq!(merge.merged().policy(), base.policy());
    assert_eq!(merge.merged().merge_records().records().len(), 1);
    assert_eq!(merge.conflicts(), [ManifestConflict::Policy]);
}

#[test]
fn the_manifest_driver_writes_what_the_in_process_merge_writes() {
    let base = manifest(&[b"kept"], Policy::default());
    let ours = manifest(&[b"kept", b"ours"], Policy::default());
    let theirs = manifest(&[b"kept"], heuristic_first_policy());
    let in_process = ManifestMerge::merge(Some(&base), &ours, &theirs, &bounds()).unwrap();
    let driven = FileMerge::merge(
        "precision/project.json",
        &base.to_bytes().unwrap(),
        &ours.to_bytes().unwrap(),
        &theirs.to_bytes().unwrap(),
        &bounds(),
    )
    .unwrap();
    assert_eq!(driven.bytes(), in_process.merged().to_bytes().unwrap());
    assert!(!driven.conflicted());
}

#[test]
fn merged_manifest_union_obeys_the_same_readable_file_budget() {
    let ours = manifest(&[b"ours"], Policy::default());
    let theirs = manifest(&[b"theirs"], Policy::default());
    let expected = manifest(&[b"ours", b"theirs"], Policy::default());
    let ours_bytes = ours.to_bytes().unwrap();
    let theirs_bytes = theirs.to_bytes().unwrap();
    let expected_bytes = expected.to_bytes().unwrap();
    let merge = |bounds: &ResourceBounds| {
        assert_eq!(ProjectManifest::parse(&ours_bytes, bounds).unwrap(), ours);
        assert_eq!(
            ProjectManifest::parse(&theirs_bytes, bounds).unwrap(),
            theirs
        );
        FileMerge::merge(
            "precision/project.json",
            b"",
            &ours_bytes,
            &theirs_bytes,
            bounds,
        )
    };
    let exact = ResourceBounds::builder()
        .project_file_size_bytes(expected_bytes.len() as u64)
        .build();
    let admitted = merge(&exact).unwrap();
    assert_eq!(admitted.bytes(), expected_bytes);
    assert!(!admitted.conflicted());
    assert_eq!(
        ProjectManifest::parse(admitted.bytes(), &exact).unwrap(),
        expected
    );
    let one_over = ResourceBounds::builder()
        .project_file_size_bytes(expected_bytes.len() as u64 - 1)
        .build();
    let refused = merge(&one_over).unwrap_err();
    assert!(
        matches!(&refused, MergeError::WriteManifest(precision_project_format::ManifestError::Bound(
        ResourceBoundError::LimitReached { bound: ResourceBound::ProjectFileSize, limit, attempted }
    )) if *limit == expected_bytes.len() as u64 - 1 && *attempted == expected_bytes.len() as u64)
    );
    let manifest = std::error::Error::source(&refused).unwrap();
    assert!(
        manifest
            .downcast_ref::<precision_project_format::ManifestError>()
            .is_some()
    );
    assert!(
        std::error::Error::source(manifest)
            .unwrap()
            .downcast_ref::<ResourceBoundError>()
            .is_some()
    );
    assert!(ProjectManifest::parse(&expected_bytes, &one_over).is_err());
    assert_eq!(merge(&exact).unwrap().bytes(), expected_bytes);
}

const POOL: usize = 6;

fn side() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(0_u8..3, POOL)
}

fn build(states: &[u8]) -> EntityFile {
    let claims = states.iter().enumerate().filter_map(|(index, state)| {
        let claim = numbered_claim(0x1000, index);
        match state {
            0 => None,
            1 => Some(claim),
            _ => Some(claim.retracted()),
        }
    });
    EntityFile::builder()
        .element(element(0x1000))
        .claims(claims)
        .build()
        .unwrap()
}

proptest! {
    #[test]
    fn the_merge_is_symmetric_up_to_the_labels_of_its_conflicts(base in side(), ours in side(), theirs in side()) {
        let (base, ours, theirs) = (build(&base), build(&ours), build(&theirs));
        let forward = EntityMerge::merge(Some(&base), &ours, &theirs, &bounds()).unwrap();
        let backward = EntityMerge::merge(Some(&base), &theirs, &ours, &bounds()).unwrap();
        prop_assert_eq!(forward.merged(), backward.merged());
        let swapped: Vec<MergeConflict> = backward.conflicts().iter().map(|conflict| conflict.swapped()).collect();
        prop_assert_eq!(forward.conflicts(), swapped.as_slice());
    }

    #[test]
    fn an_unchanged_side_always_returns_the_other(base in side(), other in side()) {
        let (base, other) = (build(&base), build(&other));
        let left = EntityMerge::merge(Some(&base), &base, &other, &bounds()).unwrap();
        let right = EntityMerge::merge(Some(&base), &other, &base, &bounds()).unwrap();
        prop_assert_eq!(left.merged(), &other);
        prop_assert_eq!(right.merged(), &other);
        prop_assert!(left.conflicts().is_empty());
    }

    #[test]
    fn merging_two_equal_sides_returns_that_side(base in side(), both in side()) {
        let (base, both) = (build(&base), build(&both));
        let merge = EntityMerge::merge(Some(&base), &both, &both, &bounds()).unwrap();
        prop_assert_eq!(merge.merged(), &both);
        prop_assert!(merge.conflicts().is_empty());
    }

    #[test]
    fn the_merge_driver_equals_the_in_process_merge(base in side(), ours in side(), theirs in side()) {
        let (base, ours, theirs) = (build(&base), build(&ours), build(&theirs));
        let in_process = EntityMerge::merge(Some(&base), &ours, &theirs, &bounds()).unwrap();
        let driven = FileMerge::merge(
            &path_of(0x1000),
            &base.to_bytes().unwrap(),
            &ours.to_bytes().unwrap(),
            &theirs.to_bytes().unwrap(),
            &bounds(),
        ).unwrap();
        prop_assert_eq!(driven.bytes(), in_process.merged().to_bytes().unwrap());
        prop_assert_eq!(driven.conflicted(), !in_process.conflicts().is_empty());
    }
}
