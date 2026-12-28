use precision_claims::{ClaimDecision, ConflictMember};
use precision_contract::precision::annotation::v1 as wire;

use super::{fact_metadata_mapping::FactMetadataMapping, stage_mapping::StageMapping};

/// Exact causal human scope in every retained assertion projection.
pub(super) struct ClaimDecisionMapping;

impl ClaimDecisionMapping {
    pub(super) fn decision(decision: &ClaimDecision) -> wire::ClaimDecision {
        wire::ClaimDecision {
            conflict: decision.conflict().to_string(),
            predecessors: decision
                .predecessors()
                .iter()
                .map(ToString::to_string)
                .collect(),
            member: decision.member().map(Self::member).into(),
            analysis: decision
                .analysis()
                .map(super::derived::ExaminedAnalysisMapping::analysis)
                .into(),
            ..wire::ClaimDecision::default()
        }
    }

    fn member(member: ConflictMember) -> wire::ConflictMemberIdentity {
        use wire::conflict_member_identity::Member;
        let member = match member {
            ConflictMember::CallTarget { target } => {
                Member::CallTarget(Box::new(StageMapping::address(target)))
            }
            ConflictMember::SwitchTarget { target } => {
                Member::SwitchTarget(Box::new(StageMapping::address(target)))
            }
            ConflictMember::CrossReference { reference } => {
                Member::from(wire::CrossReferenceIdentity {
                    kind: FactMetadataMapping::reference_kind(reference.kind()).into(),
                    target: StageMapping::address(reference.target()).into(),
                    ..wire::CrossReferenceIdentity::default()
                })
            }
        };
        wire::ConflictMemberIdentity {
            member: Some(member),
            ..wire::ConflictMemberIdentity::default()
        }
    }
}
