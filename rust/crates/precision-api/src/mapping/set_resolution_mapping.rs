use precision_binary_model::StageAddress;
use precision_claims::{CrossReference, SetValue};
use precision_contract::precision::annotation::v1 as wire;

use super::{
    fact_metadata_mapping::FactMetadataMapping, scalar_resolution_mapping::ScalarResolutionMapping,
    stage_mapping::StageMapping,
};

/// Typed per-member evidence and intact closure certificates.
pub(super) struct SetResolutionMapping;

impl SetResolutionMapping {
    pub(super) fn targets(targets: &SetValue<StageAddress>) -> wire::TargetSetResolution {
        wire::TargetSetResolution {
            entries: targets
                .entries()
                .iter()
                .map(|entry| wire::TargetMemberResolution {
                    target: StageMapping::address(*entry.member()).into(),
                    membership: ScalarResolutionMapping::membership(entry.membership()).into(),
                    ..wire::TargetMemberResolution::default()
                })
                .collect(),
            closed_by: targets
                .closed_by()
                .iter()
                .map(ToString::to_string)
                .collect(),
            ..wire::TargetSetResolution::default()
        }
    }

    pub(super) fn references(
        references: &SetValue<CrossReference>,
    ) -> wire::ReferenceSetResolution {
        wire::ReferenceSetResolution {
            entries: references
                .entries()
                .iter()
                .map(|entry| wire::ReferenceMemberResolution {
                    kind: FactMetadataMapping::reference_kind(entry.member().kind()).into(),
                    target: StageMapping::address(entry.member().target()).into(),
                    membership: ScalarResolutionMapping::membership(entry.membership()).into(),
                    ..wire::ReferenceMemberResolution::default()
                })
                .collect(),
            closed_by: references
                .closed_by()
                .iter()
                .map(ToString::to_string)
                .collect(),
            ..wire::ReferenceSetResolution::default()
        }
    }
}
