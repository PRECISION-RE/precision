use super::annotation_value_mapping::AnnotationValueMapping;
use super::constraint_mapping::ConstraintMapping;
use super::fact_metadata_mapping::FactMetadataMapping;
use precision_claims::Element;
use precision_claims::{
    ClaimId, Conflict, ConflictCategory, ConflictOutcome, ConflictRecord, ConflictStatus,
    EffectiveValue, ResolvedFact,
};
use precision_contract::precision::annotation::v1 as wire;
use precision_contract::precision::annotation::v1::__buffa::oneof::conflict_outcome;
use precision_operations::{Annotations, ChangeReceipt};

use super::element_mapping::ElementMapping;

/// The mapping of the claims, the conflicts and the receipts of changes to the messages of the annotation package.
///
/// No arm of a match here is a wildcard: a variant added to a domain type does not compile until it is mapped.
#[derive(Debug, Clone, Copy)]
pub struct AnnotationMapping;

impl AnnotationMapping {
    /// The receipt of a change.
    #[must_use]
    pub fn receipt(receipt: ChangeReceipt) -> wire::ChangeReceipt {
        wire::ChangeReceipt {
            claim_id: receipt.claim().map_or_default(|claim| claim.to_string()),
            sequence: receipt.sequence().get(),
            ..wire::ChangeReceipt::default()
        }
    }

    /// The names and the comments of an element after arbitration.
    #[must_use]
    pub fn annotations(annotations: &Annotations) -> wire::GetAnnotationsResponse {
        let mut response = wire::GetAnnotationsResponse {
            name_state: wire::PrimaryNameState::PRIMARY_NAME_STATE_ABSENT.into(),
            ..wire::GetAnnotationsResponse::default()
        };
        if let Some(EffectiveValue::Name { primary, aliases }) =
            annotations.name().map(ResolvedFact::value)
        {
            let names = AnnotationValueMapping::names(primary, aliases);
            response.name_state = names.state;
            response.primary = names.primary;
            response.candidates = names.candidates;
            response.aliases = names.aliases;
        }
        if let Some(EffectiveValue::Comments { groups }) =
            annotations.comments().map(ResolvedFact::value)
        {
            response.comments = AnnotationValueMapping::comments(groups).groups;
        }
        response
    }

    /// The conflicts of the project.
    #[must_use]
    pub fn conflicts(conflicts: &[ConflictRecord]) -> wire::ListConflictsResponse {
        wire::ListConflictsResponse {
            conflicts: conflicts.iter().map(Self::conflict).collect(),
            ..wire::ListConflictsResponse::default()
        }
    }

    /// Current conflict snapshots and original attributed reviews from one coherent result.
    #[must_use]
    pub fn conflict_details(
        details: &[precision_operations::ConflictDetails],
        input: Option<precision_binary_model::InputIdentity>,
    ) -> wire::ListConflictsResponse {
        let details: Vec<_> = details.iter().filter(|details| input.is_none_or(|wanted| {
            details.current().map(|current| current.evidence().conflict())
                .or_else(|| details.reviews().first().map(|review| review.acknowledgement().conflict()))
                .is_some_and(|conflict| conflict.fact().element().input() == Some(wanted))
        })).map(|details| {
            let current = details.current().map(|current| {
                let status = match current.attention() {
                    precision_operations::ConflictAttention::Open => ConflictStatus::Open,
                    precision_operations::ConflictAttention::Acknowledged => ConflictStatus::Acknowledged,
                };
                Self::review_evidence(current.evidence().conflict(), current.evidence().policy(), current.evidence().claims(), current.revision(), status, current.evidence().analysis())
            });
            let reviews = details.reviews().iter().map(|review| {
                let (state, status) = match review.state() {
                    precision_operations::ConflictReviewState::Current => (wire::ConflictReviewState::CONFLICT_REVIEW_STATE_CURRENT, ConflictStatus::Acknowledged),
                    precision_operations::ConflictReviewState::Superseded => (wire::ConflictReviewState::CONFLICT_REVIEW_STATE_SUPERSEDED, ConflictStatus::Superseded),
                };
                let original = review.acknowledgement();
                wire::ConflictReview {
                    evidence: Self::review_evidence(original.conflict(), original.policy(), original.claims(), review.revision(), status, original.analysis()).into(),
                    reviewed_by: super::tracked_attribution_mapping::TrackedAttributionMapping::attribution(original.reviewed_by()).into(),
                    state: state.into(),
                    resolution: original.resolution().map(super::resolution_action_mapping::ResolutionActionMapping::action).into(),
                    ..Default::default()
                }
            }).collect();
            let history_refusal = details.history_refusal().map(crate::errors::ErrorCodes::public_message);
            wire::ConflictDetails { id: details.id().to_string(), current: current.into(), reviews, history_refusal, ..Default::default() }
        }).collect();
        let conflicts = details
            .iter()
            .filter_map(|details| {
                details
                    .current
                    .as_option()
                    .and_then(|current| current.conflict.as_option().cloned())
            })
            .collect();
        wire::ListConflictsResponse {
            conflicts,
            details,
            ..Default::default()
        }
    }

    fn review_evidence(
        conflict: &Conflict,
        policy: &precision_claims::KindPolicy,
        claims: &[precision_claims::Claim],
        revision: precision_project_format::ConflictReviewRevision,
        status: ConflictStatus,
        analysis: Option<&precision_claims::ExaminedAnalysis>,
    ) -> wire::ConflictEvidence {
        wire::ConflictEvidence {
            conflict: Self::conflict(&ConflictRecord::open(conflict.clone()).with_status(status))
                .into(),
            policy: super::PolicyMapping::kind_policy(policy).into(),
            claims: claims.iter().map(super::ClaimMapping::claim).collect(),
            revision: revision.to_string(),
            analysis: analysis
                .map(super::derived::ExaminedAnalysisMapping::analysis)
                .into(),
            ..Default::default()
        }
    }

    fn conflict(record: &ConflictRecord) -> wire::Conflict {
        let conflict: &Conflict = record.conflict();
        wire::Conflict {
            id: conflict.id().to_string(),
            category: Self::category(conflict.category()).into(),
            element: ElementMapping::reference(&conflict.fact().element()).into(),
            type_subject: ElementMapping::type_reference(&conflict.fact().element()).into(),
            kind: FactMetadataMapping::fact_kind(conflict.fact().kind()).into(),
            outcome: Self::outcome(conflict.outcome()).into(),
            claims: conflict.claims().iter().map(ClaimId::to_string).collect(),
            status: Self::status(record.status()).into(),
            interrupts: conflict.category().interrupts_by_default(),
            constraint: conflict
                .constraint()
                .map(ConstraintMapping::constraint)
                .into(),
            member: conflict
                .member()
                .and_then(|member| {
                    ElementMapping::reference(&Element::new(
                        conflict.fact().element().input()?,
                        member.address(),
                    ))
                })
                .into(),
            component: conflict
                .fact()
                .component()
                .map(super::fact_component_mapping::FactComponentMapping::component)
                .into(),
            reference_kind: conflict
                .member()
                .and_then(precision_claims::ConflictMember::reference_kind)
                .map(|kind| FactMetadataMapping::reference_kind(kind).into()),
            ..wire::Conflict::default()
        }
    }

    fn outcome(outcome: &ConflictOutcome) -> wire::ConflictOutcome {
        let outcome = match outcome {
            ConflictOutcome::Chosen { claims } => {
                conflict_outcome::Outcome::from(wire::ChosenClaims {
                    claims: claims.iter().map(ClaimId::to_string).collect(),
                    ..wire::ChosenClaims::default()
                })
            }
            ConflictOutcome::Unresolved => conflict_outcome::Outcome::Unresolved(true),
        };
        wire::ConflictOutcome {
            outcome: Some(outcome),
            ..wire::ConflictOutcome::default()
        }
    }

    const fn category(category: ConflictCategory) -> wire::ConflictCategory {
        match category {
            ConflictCategory::DecisionContested => {
                wire::ConflictCategory::CONFLICT_CATEGORY_DECISION_CONTESTED
            }
            ConflictCategory::HumanDecisionsDisagree => {
                wire::ConflictCategory::CONFLICT_CATEGORY_HUMAN_DECISIONS_DISAGREE
            }
            ConflictCategory::EvidenceDisagreement => {
                wire::ConflictCategory::CONFLICT_CATEGORY_EVIDENCE_DISAGREEMENT
            }
            ConflictCategory::Refutation => wire::ConflictCategory::CONFLICT_CATEGORY_REFUTATION,
            ConflictCategory::ConstraintViolation => {
                wire::ConflictCategory::CONFLICT_CATEGORY_CONSTRAINT_VIOLATION
            }
        }
    }

    const fn status(status: ConflictStatus) -> wire::ConflictStatus {
        match status {
            ConflictStatus::Open => wire::ConflictStatus::CONFLICT_STATUS_OPEN,
            ConflictStatus::Acknowledged => wire::ConflictStatus::CONFLICT_STATUS_ACKNOWLEDGED,
            ConflictStatus::Resolved => wire::ConflictStatus::CONFLICT_STATUS_RESOLVED,
            ConflictStatus::Superseded => wire::ConflictStatus::CONFLICT_STATUS_SUPERSEDED,
        }
    }
}
