use precision_claims::{Claim, ClaimStatus};
use precision_contract::precision::annotation::v1 as wire;

use super::{
    claim_decision_mapping::ClaimDecisionMapping, claim_value_mapping::ClaimValueMapping,
    fact_metadata_mapping::FactMetadataMapping, fact_reference_mapping::FactReferenceMapping,
    stage_mapping::StageMapping, tracked_attribution_mapping::TrackedAttributionMapping,
};

/// Full typed retained claim projection, including provenance and withdrawn assertions.
#[derive(Debug, Clone, Copy)]
pub struct ClaimMapping;

impl ClaimMapping {
    /// Every retained assertion in the supplied canonical order.
    #[must_use]
    pub fn claims(claims: &[Claim]) -> wire::GetClaimsResponse {
        wire::GetClaimsResponse {
            claims: claims.iter().map(Self::claim).collect(),
            ..wire::GetClaimsResponse::default()
        }
    }

    /// Complete retained record without computed applicability or ranking substitutions.
    #[must_use]
    pub fn claim(claim: &Claim) -> wire::ClaimRecord {
        let content = claim.content();
        wire::ClaimRecord {
            id: claim.id().to_string(),
            fact: FactReferenceMapping::fact(content.fact()).into(),
            value: ClaimValueMapping::value(content.value()).into(),
            source: FactMetadataMapping::source_class(content.source()).into(),
            producer: content.producer().name().as_str().to_owned(),
            producer_version: content.producer().version().as_str().to_owned(),
            attribution: TrackedAttributionMapping::attribution(content.attribution()).into(),
            evidence: FactMetadataMapping::evidence(content.evidence()).into(),
            anchor: content
                .anchor()
                .map(|anchor| wire::ClaimImageAnchor {
                    input: anchor.input().to_string(),
                    stage: StageMapping::stage(anchor.stage()).into(),
                    ..wire::ClaimImageAnchor::default()
                })
                .into(),
            decision: content
                .decision()
                .map(ClaimDecisionMapping::decision)
                .into(),
            detail: content.detail().map(|detail| detail.as_str().to_owned()),
            dependencies: content
                .dependencies()
                .iter()
                .copied()
                .map(FactReferenceMapping::fact)
                .collect(),
            status: match claim.status() {
                ClaimStatus::Active => wire::ClaimStatus::CLAIM_STATUS_ACTIVE,
                ClaimStatus::Retracted => wire::ClaimStatus::CLAIM_STATUS_RETRACTED,
            }
            .into(),
            ..wire::ClaimRecord::default()
        }
    }
}
