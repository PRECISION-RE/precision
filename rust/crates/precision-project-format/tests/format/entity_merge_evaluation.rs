use precision_project_format::{
    ClaimState, EntityFile, EntityMerge, EntityMergeEvaluation, MergeError, MergeEvidence,
    MergeRecord, MergeSubjectDisposition,
};
use precision_resource_bounds::ResourceBounds;

use crate::common::{element, merge_provenance, merge_record, numbered_claim};

fn file(state: ClaimState, records: Vec<MergeRecord>) -> EntityFile {
    EntityFile::builder()
        .element(element(0x1000))
        .claims(
            state
                .status()
                .map(|status| numbered_claim(0x1000, 0).with_status(status)),
        )
        .records(records)
        .build()
        .unwrap()
}

#[test]
fn one_committed_record_cannot_defer_a_different_contested_claim() {
    let bounds = ResourceBounds::default();
    let claims = [numbered_claim(0x1000, 0), numbered_claim(0x1000, 1)];
    let base = EntityFile::builder()
        .element(element(0x1000))
        .claims(claims.clone())
        .build()
        .unwrap();
    let first = EntityFile::empty(element(0x1000));
    let second = EntityFile::builder()
        .element(element(0x1000))
        .claims(claims.clone().map(precision_claims::Claim::retracted))
        .build()
        .unwrap();
    let recomputed = EntityMerge::merge(Some(&base), &first, &second, &bounds).unwrap();
    let record = recomputed.merged().records().iter().find(|record|
        matches!(record.evidence(), MergeEvidence::ClaimDeletion {claim, ..} if *claim == claims[0].id())
    ).unwrap().clone();
    let committed = EntityFile::builder()
        .element(element(0x1000))
        .claims(second.claims().iter().cloned())
        .records(vec![record])
        .build()
        .unwrap();
    let evaluated =
        EntityMergeEvaluation::evaluate(Some(&base), &first, &[&second], &committed, &bounds)
            .unwrap();
    let dispositions = claims.map(|claim| {
        evaluated
            .subjects()
            .iter()
            .find(|subject| subject.claim() == claim.id())
            .unwrap()
            .disposition()
    });
    assert_eq!(
        dispositions,
        [
            MergeSubjectDisposition::DeferredToRecord,
            MergeSubjectDisposition::SideTakenUnconfirmed
        ]
    );
}

#[test]
fn exact_deferral_requires_matching_content_and_the_unchanged_kept_state_in_every_order() {
    use ClaimState::{Absent, Active, Retracted};
    use MergeSubjectDisposition::{DeferredToRecord, HandEdit, SideTakenUnconfirmed};

    let bounds = ResourceBounds::default();
    let base = file(Active, vec![]);
    let parents = [
        file(Absent, vec![]),
        file(Retracted, vec![]),
        file(Absent, vec![]),
    ];
    let exact = merge_record(0x1000, vec![merge_provenance('c')]);
    let different_values = MergeRecord::builder()
        .merge(MergeEvidence::ClaimDeletion {
            element: element(0x1000),
            claim: numbered_claim(0x1000, 0).id(),
            base: Retracted,
            kept: Active,
        })
        .bounds(&bounds)
        .build()
        .unwrap();
    let different_subject = MergeRecord::builder()
        .merge(MergeEvidence::ClaimDeletion {
            element: element(0x1000),
            claim: numbered_claim(0x1000, 1).id(),
            base: Active,
            kept: Retracted,
        })
        .bounds(&bounds)
        .build()
        .unwrap();
    for (records, has_exact) in [
        (vec![], false),
        (vec![different_values], false),
        (vec![different_subject], false),
        (vec![exact.clone()], true),
    ] {
        for committed_state in [Absent, Active, Retracted] {
            let expected = if has_exact {
                if committed_state == Retracted {
                    DeferredToRecord
                } else {
                    HandEdit
                }
            } else if committed_state == Active {
                HandEdit
            } else {
                SideTakenUnconfirmed
            };
            let committed = file(committed_state, records.clone());
            for order in [
                [0, 1, 2],
                [0, 2, 1],
                [1, 0, 2],
                [1, 2, 0],
                [2, 0, 1],
                [2, 1, 0],
            ] {
                let evaluated = EntityMergeEvaluation::evaluate(
                    Some(&base),
                    &parents[order[0]],
                    &[&parents[order[1]], &parents[order[2]]],
                    &committed,
                    &bounds,
                )
                .unwrap();
                assert_eq!(evaluated.subjects().len(), 1);
                let subject = &evaluated.subjects()[0];
                assert_eq!(subject.claim(), numbered_claim(0x1000, 0).id());
                assert_eq!(subject.base(), Active);
                let states = [Absent, Retracted, Absent];
                assert_eq!(subject.parents(), order.map(|index| states[index]));
                assert_eq!(subject.recomputed(), Retracted);
                assert_eq!(subject.committed(), committed_state);
                assert_eq!(subject.recomputed_record(), Some(exact.identity().unwrap()));
                assert_eq!(subject.disposition(), expected);
                assert_eq!(
                    ClaimState::of(evaluated.recomputed().get(&subject.claim())),
                    Retracted
                );
            }
        }
    }
}

#[test]
fn clean_loss_hand_edit_and_committed_only_claims_are_classified_on_parsed_values() {
    use ClaimState::{Absent, Active, Retracted};
    use MergeSubjectDisposition::{Clean, CleanChangeLost, HandEdit};

    let bounds = ResourceBounds::default();
    for (base, first, second, committed, recomputed, expected) in [
        (
            Active,
            Active,
            Retracted,
            Active,
            Retracted,
            CleanChangeLost,
        ),
        (Absent, Active, Active, Retracted, Active, HandEdit),
        (Active, Retracted, Active, Retracted, Retracted, Clean),
        (Absent, Absent, Absent, Active, Absent, HandEdit),
    ] {
        let evaluated = EntityMergeEvaluation::evaluate(
            Some(&file(base, vec![])),
            &file(first, vec![]),
            &[&file(second, vec![])],
            &file(committed, vec![]),
            &bounds,
        )
        .unwrap();
        assert_eq!(evaluated.subjects().len(), 1);
        let subject = &evaluated.subjects()[0];
        assert_eq!(subject.recomputed(), recomputed);
        assert_eq!(subject.committed(), committed);
        assert_eq!(subject.recomputed_record(), None);
        assert_eq!(subject.disposition(), expected);
    }
}

#[test]
fn a_deleted_sole_claim_still_has_an_unconfirmed_subject() {
    let bounds = ResourceBounds::default();
    let empty = file(ClaimState::Absent, vec![]);
    let evaluated = EntityMergeEvaluation::evaluate(
        Some(&file(ClaimState::Active, vec![])),
        &empty,
        &[&file(ClaimState::Retracted, vec![])],
        &empty,
        &bounds,
    )
    .unwrap();
    assert_eq!(evaluated.subjects().len(), 1);
    let subject = &evaluated.subjects()[0];
    assert_eq!(subject.committed(), ClaimState::Absent);
    assert_eq!(subject.recomputed(), ClaimState::Retracted);
    assert_eq!(
        subject.disposition(),
        MergeSubjectDisposition::SideTakenUnconfirmed
    );
    assert!(subject.recomputed_record().is_some());
}

#[test]
fn an_unchanged_parent_is_still_a_parent_equal_unconfirmed_value() {
    let bounds = ResourceBounds::default();
    let base = file(ClaimState::Active, vec![]);
    let evaluated = EntityMergeEvaluation::evaluate(
        Some(&base),
        &file(ClaimState::Absent, vec![]),
        &[&file(ClaimState::Retracted, vec![]), &base],
        &base,
        &bounds,
    )
    .unwrap();
    assert_eq!(
        evaluated.subjects()[0].disposition(),
        MergeSubjectDisposition::SideTakenUnconfirmed
    );
}

#[test]
fn empty_and_single_parent_projections_remain_meaningful_and_foreign_elements_are_refused() {
    let bounds = ResourceBounds::default();
    let empty = file(ClaimState::Absent, vec![]);
    let projected = EntityMergeEvaluation::evaluate(None, &empty, &[], &empty, &bounds).unwrap();
    assert_eq!(projected.subjects(), []);
    assert_eq!(projected.recomputed(), &empty);
    let changed = file(ClaimState::Active, vec![]);
    let projected =
        EntityMergeEvaluation::evaluate(None, &changed, &[], &changed, &bounds).unwrap();
    assert_eq!(projected.recomputed(), &changed);
    assert_eq!(
        projected.subjects()[0].disposition(),
        MergeSubjectDisposition::Clean
    );
    let foreign = EntityFile::empty(element(0x2000));
    for (base, remaining, committed) in [
        (None, vec![], &foreign),
        (Some(&foreign), vec![], &empty),
        (None, vec![&foreign], &empty),
    ] {
        assert!(matches!(
            EntityMergeEvaluation::evaluate(base, &empty, &remaining, committed, &bounds),
            Err(MergeError::ElementMismatch)
        ));
    }
}
