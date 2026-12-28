use crate::claim_fixtures::inputs::current_input;
use crate::common::{Spec, alias, primary};
use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_claims::*;
use std::error::Error;

fn reviewer(level: TrackingLevel) -> precision_attribution::TrackedAttribution {
    level.project(
        &AttributionRecord::builder()
            .client(ClientName::new("cli").unwrap())
            .author(AuthorName::new("reviewer").unwrap())
            .build(),
    )
}
fn reviewed(
    claims: Vec<Claim>,
    who: precision_attribution::TrackedAttribution,
) -> ConflictAcknowledgement {
    let resolved = resolve(&claims, &Policy::default(), &[current_input()]);
    let conflict = resolved.conflicts()[0].clone();
    let mut originals = claims
        .into_iter()
        .filter(|claim| conflict.claims().contains(&claim.id()))
        .collect::<Vec<_>>();
    originals.sort_unstable_by_key(Claim::id);
    let policy = Policy::default().for_fact(&conflict.fact()).clone();
    ConflictAcknowledgement::builder()
        .conflict(conflict)
        .policy(policy)
        .claims(originals)
        .reviewed_by(who)
        .build()
        .unwrap()
}
fn names(level: TrackingLevel) -> ConflictAcknowledgement {
    reviewed(
        ["first", "second"]
            .map(|name| Spec::new(1, primary(name), SourceClass::HumanDecision).build())
            .into(),
        reviewer(level),
    )
}
fn decision(review: &ConflictAcknowledgement) -> ClaimDecision {
    ClaimDecision::builder()
        .conflict(review.conflict().id())
        .maybe_member(review.conflict().member())
        .predecessors(review.conflict().claims().to_vec())
        .build()
        .unwrap()
}
fn chosen(
    review: &ConflictAcknowledgement,
    value: FactValue,
    scope: Option<ClaimDecision>,
) -> Claim {
    let content = review.claims()[0].content();
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(content.element())
            .value(value)
            .source(SourceClass::HumanDecision)
            .producer(content.producer().clone())
            .attribution(review.reviewed_by().clone())
            .evidence(EvidenceClass::Exact)
            .maybe_decision(scope)
            .build()
            .unwrap(),
    )
}
fn applied(
    review: &ConflictAcknowledgement,
    action: ConflictResolutionAction,
) -> Result<ConflictAcknowledgement, ConflictAcknowledgementError> {
    ConflictAcknowledgement::builder()
        .conflict(review.conflict().clone())
        .policy(review.policy().clone())
        .claims(review.claims().to_vec())
        .reviewed_by(review.reviewed_by().clone())
        .resolution(action)
        .build()
}
fn refused(review: &ConflictAcknowledgement, claims: Vec<Claim>) -> ConflictResolutionError {
    let error = applied(review, ConflictResolutionAction::Claims { claims }).unwrap_err();
    assert!(
        error
            .source()
            .unwrap()
            .downcast_ref::<ConflictResolutionError>()
            .is_some()
    );
    let ConflictAcknowledgementError::Resolution(source) = error else {
        panic!("typed action refusal required")
    };
    source
}

#[test]
fn full_action_retains_unchanged_originals_and_canonical_new_claims_at_every_tracking_level() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let review = names(level);
        let first = chosen(&review, alias("first"), Some(decision(&review)));
        let second = chosen(&review, alias("second"), Some(decision(&review)));
        let action = ConflictResolutionAction::Claims {
            claims: vec![second.clone(), first.clone(), second.clone()],
        };
        let resolved = applied(&review, action).unwrap();
        assert_eq!(resolved.claims(), review.claims());
        assert_eq!(resolved.conflict(), review.conflict());
        assert_eq!(resolved.policy(), review.policy());
        assert_eq!(resolved.reviewed_by(), review.reviewed_by());
        let mut expected = vec![first, second];
        expected.sort_unstable_by_key(Claim::id);
        assert_eq!(
            resolved.resolution(),
            Some(&ConflictResolutionAction::Claims {
                claims: expected.clone()
            })
        );
        assert_eq!(
            serde_json::from_slice::<ConflictAcknowledgement>(
                &serde_json::to_vec(&resolved).unwrap()
            )
            .unwrap(),
            resolved
        );
        let claims = review
            .claims()
            .iter()
            .chain(&expected)
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(
            resolve(&claims, &Policy::default(), &[current_input()]).conflicts(),
            []
        );
        assert!(
            review
                .claims()
                .iter()
                .all(|claim| claim.status() == ClaimStatus::Active)
        );
    }
}

#[test]
fn attention_only_reviews_preserve_their_exact_prior_serialized_shape() {
    let review = names(TrackingLevel::Complete);
    let encoded = serde_json::to_value(&review).unwrap();
    assert!(encoded.get("resolution").is_none());
    let expected = serde_json::json!({"conflict":review.conflict(),"policy":review.policy(),"claims":review.claims(),"reviewed_by":review.reviewed_by()});
    assert_eq!(encoded, expected);
    assert_eq!(
        serde_json::from_value::<ConflictAcknowledgement>(expected).unwrap(),
        review
    );
}

#[test]
fn empty_inactive_automatic_unattributed_and_unscoped_actions_are_distinct_refusals() {
    let review = names(TrackingLevel::Complete);
    assert!(matches!(
        refused(&review, vec![]),
        ConflictResolutionError::EmptyClaims
    ));
    let valid = chosen(&review, primary("picked"), Some(decision(&review)));
    assert!(matches!(
        refused(&review, vec![valid.retracted()]),
        ConflictResolutionError::RetractedClaim { .. }
    ));
    let automatic = Spec::new(1, primary("automatic"), SourceClass::AnalysisHeuristic).build();
    assert!(matches!(
        refused(&review, vec![automatic]),
        ConflictResolutionError::ClaimNotHuman {
            found: SourceClass::AnalysisHeuristic,
            ..
        }
    ));
    let foreign = Spec::new(1, primary("foreign"), SourceClass::HumanDecision)
        .decision(decision(&review))
        .build();
    assert!(matches!(
        refused(&review, vec![foreign]),
        ConflictResolutionError::ClaimAttributionMismatch { .. }
    ));
    let unscoped = chosen(&review, primary("picked"), None);
    assert!(matches!(
        refused(&review, vec![unscoped]),
        ConflictResolutionError::MissingDecision { .. }
    ));
}

#[test]
fn changed_conflict_predecessors_and_unexamined_fact_components_are_rejected() {
    let review = names(TrackingLevel::Complete);
    let other = names(TrackingLevel::Minimal);
    let scope = ClaimDecision::builder()
        .conflict(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                .parse()
                .unwrap(),
        )
        .predecessors(review.conflict().claims().to_vec())
        .build()
        .unwrap();
    assert!(matches!(
        refused(
            &review,
            vec![chosen(&review, primary("picked"), Some(scope))]
        ),
        ConflictResolutionError::ConflictMismatch { .. }
    ));
    let scope = ClaimDecision::builder()
        .conflict(review.conflict().id())
        .predecessors(vec![review.conflict().claims()[0]])
        .build()
        .unwrap();
    assert!(matches!(
        refused(
            &review,
            vec![chosen(&review, primary("picked"), Some(scope))]
        ),
        ConflictResolutionError::PredecessorMismatch { .. }
    ));
    let unrelated = chosen(
        &review,
        FactValue::NoReturn {
            behavior: ReturnBehavior::DoesNotReturn,
        },
        Some(decision(&review)),
    );
    assert!(matches!(
        refused(&review, vec![unrelated]),
        ConflictResolutionError::UnrelatedFact { .. }
    ));
    let wrong_level = chosen(&other, primary("picked"), Some(decision(&review)));
    assert!(matches!(
        refused(&review, vec![wrong_level]),
        ConflictResolutionError::ClaimAttributionMismatch { .. }
    ));
}

#[test]
fn serialized_forged_actions_are_checked_at_the_full_review_owner() {
    let review = names(TrackingLevel::Complete);
    let valid = chosen(&review, primary("picked"), Some(decision(&review)));
    let resolved = applied(
        &review,
        ConflictResolutionAction::Claims {
            claims: vec![valid],
        },
    )
    .unwrap();
    let original = serde_json::to_value(resolved).unwrap();
    let mut empty = original.clone();
    empty["resolution"]["claims"] = serde_json::json!([]);
    assert!(serde_json::from_value::<ConflictAcknowledgement>(empty).is_err());
    let mut unrelated = original.clone();
    unrelated["resolution"]["claims"][0]["content"]["decision"]["conflict"] =
        serde_json::json!("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    assert!(serde_json::from_value::<ConflictAcknowledgement>(unrelated).is_err());
    let mut extra = original;
    extra["resolution"]["unknown"] = true.into();
    assert!(serde_json::from_value::<ConflictAcknowledgement>(extra).is_err());
}

fn policy_action(
    target: OverrideTarget,
    who: precision_attribution::TrackedAttribution,
    policy: KindPolicy,
) -> ConflictResolutionAction {
    ConflictResolutionAction::Policy {
        decision: PolicyOverride::builder()
            .target(target)
            .policy(policy)
            .decided_by(who)
            .build(),
    }
}
#[test]
fn targeted_policy_retains_its_decider_and_preserves_independent_human_pins() {
    let review = names(TrackingLevel::Complete);
    let policy = KindPolicy::builder()
        .combiner(review.policy().combiner())
        .ranking(vec![])
        .build();
    let action = policy_action(
        OverrideTarget::Fact {
            fact: review.conflict().fact(),
        },
        review.reviewed_by().clone(),
        policy.clone(),
    );
    let resolved = applied(&review, action.clone()).unwrap();
    assert_eq!(resolved.resolution(), Some(&action));
    assert_eq!(
        serde_json::from_slice::<ConflictAcknowledgement>(&serde_json::to_vec(&resolved).unwrap())
            .unwrap(),
        resolved
    );
    assert_eq!(
        resolve(review.claims(), &Policy::default(), &[current_input()])
            .conflicts()
            .len(),
        1
    );
    let broad = policy_action(
        OverrideTarget::Kind {
            kind: FactKind::Name,
        },
        review.reviewed_by().clone(),
        policy.clone(),
    );
    assert!(
        matches!(applied(&review,broad),Err(ConflictAcknowledgementError::Resolution(source)) if matches!(source,ConflictResolutionError::PolicyTargetMismatch{..}))
    );
    let foreign = policy_action(
        OverrideTarget::Fact {
            fact: review.conflict().fact(),
        },
        reviewer(TrackingLevel::Minimal),
        policy,
    );
    assert!(
        matches!(applied(&review,foreign),Err(ConflictAcknowledgementError::Resolution(source)) if matches!(source,ConflictResolutionError::PolicyAttributionMismatch))
    );
    let invalid = policy_action(
        OverrideTarget::Fact {
            fact: review.conflict().fact(),
        },
        review.reviewed_by().clone(),
        KindPolicy::builder()
            .combiner(Combiner::KeepAll)
            .ranking(vec![])
            .build(),
    );
    let Err(ConflictAcknowledgementError::Resolution(source)) = applied(&review, invalid) else {
        panic!("incompatible policy must fail")
    };
    assert!(matches!(source, ConflictResolutionError::Policy(_)));
    assert!(
        source
            .source()
            .unwrap()
            .downcast_ref::<PolicyError>()
            .is_some()
    );
}

#[test]
fn action_member_identity_cannot_expand_or_move_the_examined_membership_scope() {
    use precision_binary_model::{StageAddress, VirtualAddress};
    let target = StageAddress::RuntimeImage(VirtualAddress::new(2));
    let different = StageAddress::RuntimeImage(VirtualAddress::new(3));
    for switch in [false, true] {
        let claims = [vec![target], vec![]].map(|members| {
            let targets = SetAssertion::builder()
                .members(members.into_iter().collect())
                .extent(SetExtent::Closed)
                .build();
            let value = if switch {
                FactValue::SwitchTargets { targets }
            } else {
                FactValue::CallTargets { targets }
            };
            Spec::new(1, value, SourceClass::HumanDecision).build()
        });
        let review = reviewed(claims.into(), reviewer(TrackingLevel::Complete));
        let negative = SetAssertion::builder()
            .members(std::collections::BTreeSet::default())
            .extent(SetExtent::Closed)
            .build();
        let value = if switch {
            FactValue::SwitchTargets { targets: negative }
        } else {
            FactValue::CallTargets { targets: negative }
        };
        let valid = chosen(&review, value.clone(), Some(decision(&review)));
        assert!(
            applied(
                &review,
                ConflictResolutionAction::Claims {
                    claims: vec![valid]
                }
            )
            .is_ok()
        );
        let scope = ClaimDecision::builder()
            .conflict(review.conflict().id())
            .predecessors(review.conflict().claims().to_vec())
            .build()
            .unwrap();
        assert!(matches!(
            refused(&review, vec![chosen(&review, value.clone(), Some(scope))]),
            ConflictResolutionError::MemberMismatch { found: None, .. }
        ));
        let member = if switch {
            ConflictMember::SwitchTarget { target: different }
        } else {
            ConflictMember::CallTarget { target: different }
        };
        let scope = ClaimDecision::builder()
            .conflict(review.conflict().id())
            .member(member)
            .predecessors(review.conflict().claims().to_vec())
            .build()
            .unwrap();
        assert!(matches!(
            refused(&review, vec![chosen(&review, value, Some(scope))]),
            ConflictResolutionError::MemberMismatch { .. }
        ));
    }
}

#[test]
fn full_field_components_and_reference_relation_kinds_remain_independent() {
    use precision_binary_model::{BitCount, StageAddress, VirtualAddress};
    use precision_types::FieldIndex;
    let originals = [8, 16].map(|bits| {
        Spec::new(
            1,
            FactValue::DataType {
                assertion: DataTypeAssertion::FieldSize {
                    index: FieldIndex::new(0),
                    bits: BitCount::new(bits),
                },
            },
            SourceClass::HumanDecision,
        )
        .build()
    });
    let review = reviewed(originals.into(), reviewer(TrackingLevel::Complete));
    let unrelated = chosen(
        &review,
        FactValue::DataType {
            assertion: DataTypeAssertion::FieldSize {
                index: FieldIndex::new(1),
                bits: BitCount::new(8),
            },
        },
        Some(decision(&review)),
    );
    assert!(matches!(
        refused(&review, vec![unrelated]),
        ConflictResolutionError::UnrelatedFact { .. }
    ));
    let reference = CrossReference::builder()
        .target(StageAddress::RuntimeImage(VirtualAddress::new(2)))
        .kind(CrossReferenceKind::Call)
        .build();
    let originals = [Membership::Included, Membership::Excluded].map(|membership| {
        Spec::new(
            1,
            FactValue::CrossReferences {
                assertion: ReferenceAssertion::builder()
                    .reference(reference)
                    .membership(membership)
                    .build(),
            },
            SourceClass::HumanDecision,
        )
        .build()
    });
    let review = reviewed(originals.into(), reviewer(TrackingLevel::Complete));
    let different = CrossReference::builder()
        .target(reference.target())
        .kind(CrossReferenceKind::Jump)
        .build();
    let value = FactValue::CrossReferences {
        assertion: ReferenceAssertion::builder()
            .reference(different)
            .membership(Membership::Excluded)
            .build(),
    };
    let scope = ClaimDecision::builder()
        .conflict(review.conflict().id())
        .predecessors(review.conflict().claims().to_vec())
        .member(ConflictMember::CrossReference {
            reference: different,
        })
        .build()
        .unwrap();
    assert!(matches!(
        refused(&review, vec![chosen(&review, value, Some(scope))]),
        ConflictResolutionError::MemberMismatch { .. }
    ));
}
