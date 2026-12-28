use precision_claims::{Policy, SelectedAnalysisSet};
use precision_project_format::{
    EntityFile, FileMerge, MergeEvidence, ProjectManifest, encode_record,
};
use precision_resource_bounds::ResourceBounds;

use crate::common::{
    divergent_policy, element, merge_provenance, merge_record, numbered_claim, path_of,
    selected_analysis,
};

#[test]
fn a_deleted_versus_changed_claim_leaves_a_canonical_side_free_record_in_the_bytes() {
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
        .claims([claim.retracted()])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let bounds = ResourceBounds::default();
    let merged = FileMerge::merge(&path_of(0x1000), &base, b"", &changed, &bounds).unwrap();
    let swapped = FileMerge::merge(&path_of(0x1000), &base, &changed, b"", &bounds).unwrap();
    assert!(merged.conflicted());
    assert_eq!(merged.new_records().len(), 1);
    assert_eq!(merged.carried_records(), []);
    assert_eq!(merged.bytes(), swapped.bytes());
    let body = merged.bytes().strip_suffix(b"\n").unwrap();
    let lines: Vec<_> = body.split(|byte| *byte == b'\n').collect();
    assert_eq!(
        lines.len(),
        2,
        "one retained claim and one persistent merge record"
    );
    let record: serde_json::Value = serde_json::from_slice(lines[1]).unwrap();
    assert!(record.get("merge").is_some());
    assert_eq!(encode_record(&record).unwrap(), lines[1]);
}

#[test]
fn carried_semantic_records_union_provenance_without_reporting_a_new_conflict() {
    let bounds = ResourceBounds::default();
    let first = merge_record(0x1000, vec![merge_provenance('c')]);
    let second = merge_record(0x1000, vec![merge_provenance('d')]);
    let entity = |record| {
        EntityFile::builder()
            .element(element(0x1000))
            .claims(vec![])
            .records(vec![record])
            .build()
            .unwrap()
            .to_bytes()
            .unwrap()
    };
    let ours = entity(first.clone());
    let theirs = entity(second.clone());
    let merged = FileMerge::merge(&path_of(0x1000), b"", &ours, &theirs, &bounds).unwrap();
    let read = EntityFile::parse(element(0x1000), merged.bytes(), &bounds).unwrap();
    assert_eq!(
        read.records(),
        [first.union_provenance(&second, &bounds).unwrap()]
    );
    assert!(!merged.conflicted());
    assert_eq!(merged.new_records(), []);
    assert_eq!(merged.carried_records(), read.records());
    let swapped = FileMerge::merge(&path_of(0x1000), b"", &theirs, &ours, &bounds).unwrap();
    assert_eq!(merged.bytes(), swapped.bytes());
}

#[test]
fn a_divergent_policy_retains_base_or_default_and_both_alternatives() {
    let bounds = ResourceBounds::default();
    let base = ProjectManifest::builder()
        .policy(divergent_policy(3))
        .build();
    let ours = ProjectManifest::builder()
        .policy(divergent_policy(1))
        .build()
        .to_bytes()
        .unwrap();
    let theirs = ProjectManifest::builder()
        .policy(divergent_policy(2))
        .build()
        .to_bytes()
        .unwrap();
    for ancestor in [Some(&base), None] {
        let base_bytes = ancestor.map_or_default(|manifest| manifest.to_bytes().unwrap());
        let merged = FileMerge::merge(
            "precision/project.json",
            &base_bytes,
            &ours,
            &theirs,
            &bounds,
        )
        .unwrap();
        let swapped = FileMerge::merge(
            "precision/project.json",
            &base_bytes,
            &theirs,
            &ours,
            &bounds,
        )
        .unwrap();
        assert_eq!(merged.bytes(), swapped.bytes());
        let read = ProjectManifest::parse(merged.bytes(), &bounds).unwrap();
        assert_eq!(
            read.policy(),
            &ancestor.map_or_else(Policy::default, |manifest| manifest.policy().clone())
        );
        assert!(merged.conflicted());
        let [record] = read.merge_records().records() else {
            panic!("one policy conflict")
        };
        let MergeEvidence::Policy {
            base: evidence_base,
            kept,
            values,
        } = record.evidence()
        else {
            panic!("policy evidence")
        };
        assert_eq!(
            evidence_base.as_deref(),
            ancestor.map(ProjectManifest::policy)
        );
        assert_eq!(kept.as_ref(), read.policy());
        assert_eq!(values.len(), 2);
        assert!(values.contains(&divergent_policy(1)));
        assert!(values.contains(&divergent_policy(2)));
    }
}

#[test]
fn a_deleted_versus_changed_selection_retains_the_explicit_absence() {
    let bounds = ResourceBounds::default();
    let original = selected_analysis(b"same namespace", "original author");
    let changed = selected_analysis(b"same namespace", "changed author");
    let base = ProjectManifest::builder()
        .selected_analysis(SelectedAnalysisSet::new(vec![original.clone()]).unwrap())
        .build()
        .to_bytes()
        .unwrap();
    let ours = ProjectManifest::builder().build().to_bytes().unwrap();
    let theirs = ProjectManifest::builder()
        .selected_analysis(SelectedAnalysisSet::new(vec![changed.clone()]).unwrap())
        .build()
        .to_bytes()
        .unwrap();
    let merged =
        FileMerge::merge("precision/project.json", &base, &ours, &theirs, &bounds).unwrap();
    let swapped =
        FileMerge::merge("precision/project.json", &base, &theirs, &ours, &bounds).unwrap();
    assert_eq!(merged.bytes(), swapped.bytes());
    let read = ProjectManifest::parse(merged.bytes(), &bounds).unwrap();
    assert_eq!(read.selected_analysis(), []);
    let [record] = read.merge_records().records() else {
        panic!("one selection conflict")
    };
    let MergeEvidence::SelectedAnalysis {
        namespace,
        base,
        values,
    } = record.evidence()
    else {
        panic!("selection evidence")
    };
    assert_eq!(*namespace, original.namespace);
    assert_eq!(base.as_deref(), Some(&original));
    assert_eq!(values.len(), 2);
    assert!(values.contains(&None));
    assert!(values.contains(&Some(changed)));
}

#[test]
fn regenerated_known_conflicts_are_carried_and_virtual_base_only_records_disappear() {
    let bounds = ResourceBounds::default();
    let claim = numbered_claim(0x1000, 0);
    let base = EntityFile::builder()
        .element(element(0x1000))
        .claims([claim.clone()])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let record = merge_record(0x1000, vec![merge_provenance('c')]);
    let changed = EntityFile::builder()
        .element(element(0x1000))
        .claims([claim.retracted()])
        .records(vec![record.clone()])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let merged = FileMerge::merge(&path_of(0x1000), &base, b"", &changed, &bounds).unwrap();
    assert!(!merged.conflicted());
    assert_eq!(merged.new_records(), []);
    assert_eq!(merged.carried_records(), [record]);
    let removed = FileMerge::merge(&path_of(0x1000), merged.bytes(), b"", b"", &bounds).unwrap();
    assert_eq!(removed.bytes(), b"");
    assert_eq!(removed.new_records(), []);
    assert_eq!(removed.carried_records(), []);
}

#[test]
fn a_new_entity_conflict_counts_against_the_complete_output_record_budget() {
    let bounds = ResourceBounds::builder().project_record_count(1).build();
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
        .claims([claim.retracted()])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    assert!(matches!(
        FileMerge::merge(&path_of(0x1000), &base, b"", &changed, &bounds),
        Err(precision_project_format::MergeError::WriteEntity(
            precision_project_format::EntityFileError::Bound(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::ProjectRecordCount,
                    ..
                }
            )
        ))
    ));
}

#[test]
fn manifest_evidence_is_carried_once_and_an_explicit_removal_is_respected() {
    let bounds = ResourceBounds::default();
    let base = ProjectManifest::builder()
        .policy(divergent_policy(3))
        .build()
        .to_bytes()
        .unwrap();
    let ours = ProjectManifest::builder()
        .policy(divergent_policy(1))
        .build()
        .to_bytes()
        .unwrap();
    let theirs = ProjectManifest::builder()
        .policy(divergent_policy(2))
        .build()
        .to_bytes()
        .unwrap();
    let conflict =
        FileMerge::merge("precision/project.json", &base, &ours, &theirs, &bounds).unwrap();
    assert_eq!(conflict.new_records().len(), 1);
    let carried = FileMerge::merge(
        "precision/project.json",
        &base,
        conflict.bytes(),
        &base,
        &bounds,
    )
    .unwrap();
    assert!(!carried.conflicted());
    assert_eq!(carried.new_records(), []);
    assert_eq!(carried.carried_records(), conflict.new_records());
    assert_eq!(carried.bytes(), conflict.bytes());
    let removed = FileMerge::merge(
        "precision/project.json",
        conflict.bytes(),
        &base,
        conflict.bytes(),
        &bounds,
    )
    .unwrap();
    assert!(!removed.conflicted());
    assert_eq!(removed.bytes(), base);
    assert_eq!(removed.carried_records(), []);
}
