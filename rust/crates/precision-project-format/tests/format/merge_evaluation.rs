use precision_binary_model::InputIdentity;
use precision_claims::{SelectedAnalysis, SelectedAnalysisSet};
use precision_project_format::{
    EntityFile, FileMerge, FormatVersion, ManifestMerge, MergeError, MergeEvidence, ProjectManifest,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{divergent_policy, element, numbered_claim, path_of, selected_analysis};

#[test]
fn an_entity_contest_is_fresh_when_no_actual_parent_holds_its_record() {
    let bounds = ResourceBounds::default();
    let claim = numbered_claim(0x1000, 0);
    let file = |claims: Vec<_>| {
        EntityFile::builder()
            .element(element(0x1000))
            .claims(claims)
            .build()
            .unwrap()
            .to_bytes()
            .unwrap()
    };
    let base = file(vec![claim.clone()]);
    let parents = [Vec::new(), file(vec![claim.retracted()]), base.clone()];
    let mut observed = Vec::new();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let merged = FileMerge::merge_parents(
            &path_of(0x1000),
            &base,
            &parents[order[0]],
            &[&parents[order[1]], &parents[order[2]]],
            &bounds,
        )
        .unwrap();
        assert!(merged.conflicted(), "no actual parent holds this evidence");
        assert_eq!(merged.new_records().len(), 1);
        assert_eq!(merged.carried_records(), []);
        observed.push(merged.bytes().to_vec());
    }
    for bytes in &observed[1..] {
        assert_eq!(bytes, &observed[0]);
    }
}

#[test]
fn all_parent_orders_retain_the_base_policy_when_three_parents_diverge() {
    let bounds = ResourceBounds::default();
    let base = ProjectManifest::builder()
        .policy(divergent_policy(0))
        .build();
    let parents = [1, 2, 3].map(|index| {
        ProjectManifest::builder()
            .policy(divergent_policy(index))
            .build()
            .to_bytes()
            .unwrap()
    });
    let parents = parents.map(|bytes| ProjectManifest::parse(&bytes, &bounds).unwrap());
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let mut observed = Vec::new();
    for order in orders {
        let merged = ManifestMerge::merge_parents(
            Some(&base),
            &parents[order[0]],
            &[&parents[order[1]], &parents[order[2]]],
            &bounds,
        )
        .unwrap();
        observed.push(merged.merged().to_bytes_bounded(&bounds).unwrap());
    }
    for bytes in &observed {
        let manifest = ProjectManifest::parse(bytes, &bounds).unwrap();
        assert_eq!(
            manifest.policy(),
            base.policy(),
            "every divergent parent must remain contested"
        );
        for index in [1, 2, 3] {
            let wanted = divergent_policy(index);
            assert!(manifest.merge_records().records().iter().any(|record| {
                matches!(record.evidence(), MergeEvidence::Policy { values, .. } if values.contains(&wanted))
            }), "every divergent parent policy must remain recoverable");
        }
    }
    for bytes in &observed[1..] {
        assert_eq!(
            bytes, &observed[0],
            "the full canonical result must be parent-order independent"
        );
    }
}

#[test]
fn three_divergent_selections_include_absence_and_remain_unselected_in_every_order() {
    let bounds = ResourceBounds::default();
    let original = selected_analysis(b"shared namespace", "base");
    let first = selected_analysis(b"shared namespace", "first");
    let second = selected_analysis(b"shared namespace", "second");
    let manifest = |selection: Option<SelectedAnalysis>| {
        ProjectManifest::builder()
            .selected_analysis(SelectedAnalysisSet::new(selection.into_iter().collect()).unwrap())
            .build()
    };
    let base = manifest(Some(original));
    let parents = [
        manifest(Some(first.clone())),
        manifest(Some(second.clone())),
        manifest(None),
    ];
    let mut observed = Vec::new();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let merged = ManifestMerge::merge_parents(
            Some(&base),
            &parents[order[0]],
            &[&parents[order[1]], &parents[order[2]]],
            &bounds,
        )
        .unwrap();
        assert_eq!(merged.merged().selected_analysis(), []);
        assert_eq!(merged.records().new_records().len(), 1);
        let MergeEvidence::SelectedAnalysis { values, .. } =
            merged.records().new_records()[0].evidence()
        else {
            panic!("selection evidence required")
        };
        assert_eq!(values.len(), 3);
        for expected in [None, Some(first.clone()), Some(second.clone())] {
            assert!(values.contains(&expected));
        }
        observed.push(merged.merged().to_bytes_bounded(&bounds).unwrap());
    }
    for bytes in &observed[1..] {
        assert_eq!(bytes, &observed[0]);
    }
}

#[test]
fn one_changed_parent_yields_clean_members_and_inputs_apply_every_parent_deletion() {
    let bounds = ResourceBounds::default();
    let keep = InputIdentity::of_content(b"keep");
    let remove = InputIdentity::of_content(b"remove");
    let addition = InputIdentity::of_content(b"addition");
    let base = ProjectManifest::builder()
        .inputs(vec![keep, remove])
        .build();
    let second = ProjectManifest::builder().inputs(vec![keep]).build();
    let selection = selected_analysis(b"one changed", "third");
    let third = ProjectManifest::builder()
        .inputs(vec![keep, addition])
        .policy(divergent_policy(1))
        .selected_analysis(SelectedAnalysisSet::new(vec![selection.clone()]).unwrap())
        .build();
    let merged =
        ManifestMerge::merge_parents(Some(&base), &base, &[&second, &third], &bounds).unwrap();
    let mut expected_inputs = vec![keep, addition];
    expected_inputs.sort();
    assert_eq!(merged.merged().inputs(), expected_inputs);
    assert_eq!(merged.merged().policy(), third.policy());
    assert_eq!(merged.merged().selected_analysis(), [selection]);
    assert_eq!(merged.conflicts(), []);
    assert_eq!(merged.records().records().count(), 0);
}

#[test]
fn multi_parent_records_are_admitted_after_all_alternatives_are_collected() {
    let bounds = ResourceBounds::default();
    let base = ProjectManifest::builder().build();
    let parents = [1, 2, 3].map(|index| {
        ProjectManifest::builder()
            .policy(divergent_policy(index))
            .build()
    });
    let pair = ManifestMerge::merge(Some(&base), &parents[0], &parents[1], &bounds).unwrap();
    let size = pair.records().new_records()[0]
        .to_bytes_bounded(&bounds)
        .unwrap()
        .len() as u64;
    let limited = ResourceBounds::builder()
        .project_record_size_bytes(size)
        .build();
    assert!(
        matches!(ManifestMerge::merge_parents(Some(&base), &parents[0], &[&parents[1], &parents[2]], &limited), Err(MergeError::Records(source)) if matches!(source.as_ref(), precision_project_format::MergeRecordError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::ProjectRecordSize, .. })))
    );
}

#[test]
fn an_added_manifest_keeps_default_as_a_real_alternative_and_uses_every_parent_format() {
    let bounds = ResourceBounds::default();
    let parents = [
        ProjectManifest::builder()
            .format(FormatVersion::new(0, 0, 1))
            .build(),
        ProjectManifest::builder()
            .format(FormatVersion::new(0, 0, 2))
            .policy(divergent_policy(1))
            .build(),
        ProjectManifest::builder()
            .policy(divergent_policy(2))
            .build(),
    ];
    let merged =
        ManifestMerge::merge_parents(None, &parents[0], &[&parents[1], &parents[2]], &bounds)
            .unwrap();
    assert_eq!(merged.merged().format(), &FormatVersion::current());
    assert_eq!(merged.merged().policy(), parents[0].policy());
    let MergeEvidence::Policy { base, values, .. } = merged.records().new_records()[0].evidence()
    else {
        panic!("policy evidence required")
    };
    assert_eq!(base, &None);
    assert_eq!(values.len(), 3);
    for parent in &parents {
        assert!(values.contains(parent.policy()));
    }
    let single = ManifestMerge::merge_parents(None, &parents[0], &[], &bounds).unwrap();
    assert_eq!(single.merged(), &parents[0]);
    assert_eq!(single.conflicts(), []);
}
