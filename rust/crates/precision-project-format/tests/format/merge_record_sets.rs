use precision_project_format::{MergeRecordError, MergeRecordSetMerge};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{merge_provenance, merge_record};

#[test]
fn recomputed_identities_exclude_old_carried_evidence_and_include_known_regeneration() {
    let bounds = ResourceBounds::default();
    let old = merge_record(0x1000, vec![merge_provenance('a')]);
    let known = merge_record(0x2000, vec![merge_provenance('b')]);
    let fresh = merge_record(0x3000, vec![]);
    let merged = MergeRecordSetMerge::merge_parents(
        std::slice::from_ref(&old),
        &[old.clone(), known.clone()],
        &[std::slice::from_ref(&old), std::slice::from_ref(&old)],
        vec![known.clone(), fresh.clone()],
        &bounds,
    )
    .unwrap();
    assert_eq!(
        merged.generated_record_ids(),
        &[known.identity().unwrap(), fresh.identity().unwrap()]
            .into_iter()
            .collect()
    );
}

#[test]
fn multi_parent_membership_and_freshness_consider_every_real_side() {
    let bounds = ResourceBounds::default();
    let record = merge_record(0x1000, vec![]);
    for base_has in [false, true] {
        for mask in 0..8 {
            let parents = [0, 1, 2].map(|index| {
                if mask & (1 << index) != 0 {
                    vec![record.clone()]
                } else {
                    vec![]
                }
            });
            for generated in [false, true] {
                let base = if base_has {
                    vec![record.clone()]
                } else {
                    vec![]
                };
                let evidence = if generated {
                    vec![record.clone()]
                } else {
                    vec![]
                };
                let present = generated || mask == 7 || (!base_has && mask != 0);
                let fresh = generated && mask == 0;
                for order in [
                    [0, 1, 2],
                    [0, 2, 1],
                    [1, 0, 2],
                    [1, 2, 0],
                    [2, 0, 1],
                    [2, 1, 0],
                ] {
                    let merged = MergeRecordSetMerge::merge_parents(
                        &base,
                        &parents[order[0]],
                        &[&parents[order[1]], &parents[order[2]]],
                        evidence.clone(),
                        &bounds,
                    )
                    .unwrap();
                    assert_eq!(merged.records().count(), usize::from(present));
                    assert_eq!(merged.generated_record_ids().len(), usize::from(generated));
                    assert_eq!(merged.new_records().len(), usize::from(fresh));
                    assert_eq!(
                        merged.carried_records().len(),
                        usize::from(present && !fresh)
                    );
                }
            }
        }
    }
}

#[test]
fn multi_parent_provenance_excludes_the_ancestor_and_unions_all_real_sides() {
    let bounds = ResourceBounds::default();
    let base = merge_record(0x1000, vec![merge_provenance('e')]);
    let parents =
        ['a', 'b', 'c'].map(|name| vec![merge_record(0x1000, vec![merge_provenance(name)])]);
    let generated = merge_record(0x1000, vec![merge_provenance('d')]);
    let merged = MergeRecordSetMerge::merge_parents(
        &[base],
        &parents[0],
        &[&parents[1], &parents[2]],
        vec![generated],
        &bounds,
    )
    .unwrap();
    assert_eq!(merged.new_records(), []);
    let provenance = merged.carried_records()[0].provenance();
    assert_eq!(provenance.len(), 4);
    for name in ['a', 'b', 'c', 'd'] {
        assert!(provenance.contains(&merge_provenance(name)));
    }
    assert!(!provenance.contains(&merge_provenance('e')));
}

#[test]
fn three_way_membership_and_freshness_follow_semantic_identity() {
    let record = merge_record(0x1000, vec![]);
    let bounds = ResourceBounds::default();
    for base_has in [false, true] {
        for ours_has in [false, true] {
            for theirs_has in [false, true] {
                for generated in [false, true] {
                    let base = if base_has {
                        vec![record.clone()]
                    } else {
                        vec![]
                    };
                    let ours = if ours_has {
                        vec![record.clone()]
                    } else {
                        vec![]
                    };
                    let theirs = if theirs_has {
                        vec![record.clone()]
                    } else {
                        vec![]
                    };
                    let new = if generated {
                        vec![record.clone()]
                    } else {
                        vec![]
                    };
                    let merged =
                        MergeRecordSetMerge::merge(&base, &ours, &theirs, new.clone(), &bounds)
                            .unwrap();
                    let swapped =
                        MergeRecordSetMerge::merge(&base, &theirs, &ours, new, &bounds).unwrap();
                    let present = generated
                        || (ours_has && theirs_has)
                        || (!base_has && (ours_has || theirs_has));
                    let fresh = generated && !ours_has && !theirs_has;
                    assert_eq!(merged.records().count(), usize::from(present));
                    assert_eq!(merged.new_records().len(), usize::from(fresh));
                    assert_eq!(
                        merged.carried_records().len(),
                        usize::from(present && !fresh)
                    );
                    assert_eq!(merged, swapped);
                }
            }
        }
    }
}

#[test]
fn provenance_is_union_of_retained_sides_and_generated_evidence() {
    let bounds = ResourceBounds::default();
    let base = merge_record(0x1000, vec![merge_provenance('e')]);
    let ours = merge_record(0x1000, vec![merge_provenance('c')]);
    let theirs = merge_record(0x1000, vec![merge_provenance('d')]);
    let generated = merge_record(0x1000, vec![merge_provenance('f')]);
    let expected = ours
        .union_provenance(&theirs, &bounds)
        .unwrap()
        .union_provenance(&generated, &bounds)
        .unwrap();
    let merged =
        MergeRecordSetMerge::merge(&[base], &[ours], &[theirs], vec![generated], &bounds).unwrap();
    assert_eq!(merged.carried_records(), [expected]);
    assert_eq!(merged.new_records(), []);
}

#[test]
fn regenerating_a_removed_identity_keeps_its_surviving_side_provenance() {
    let bounds = ResourceBounds::default();
    let known = merge_record(0x1000, vec![merge_provenance('c')]);
    let generated = merge_record(0x1000, vec![]);
    let merged = MergeRecordSetMerge::merge(
        std::slice::from_ref(&known),
        std::slice::from_ref(&known),
        &[],
        vec![generated],
        &bounds,
    )
    .unwrap();
    assert_eq!(merged.carried_records(), [known]);
    assert_eq!(merged.new_records(), []);
}

#[test]
fn complete_union_and_total_record_count_are_bounded() {
    let bounds = ResourceBounds::default();
    let ours = merge_record(0x1000, vec![merge_provenance('c')]);
    let theirs = merge_record(0x1000, vec![merge_provenance('d')]);
    let limited = ResourceBounds::builder()
        .project_record_size_bytes(ours.to_bytes_bounded(&bounds).unwrap().len() as u64)
        .build();
    assert!(matches!(
        MergeRecordSetMerge::merge(
            &[],
            std::slice::from_ref(&ours),
            &[theirs],
            vec![],
            &limited
        ),
        Err(MergeRecordError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordSize,
            ..
        }))
    ));
    let limited = ResourceBounds::builder().project_record_count(1).build();
    assert!(matches!(
        MergeRecordSetMerge::merge(
            &[],
            &[ours],
            &[merge_record(0x2000, vec![])],
            vec![],
            &limited
        ),
        Err(MergeRecordError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordCount,
            ..
        }))
    ));
}
