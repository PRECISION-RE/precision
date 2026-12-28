use precision_claims::{Membership, ScalarValue, ValueSupport};
use precision_contract::precision::annotation::v1 as wire;

use super::{claim_value_mapping::ClaimValueMapping, fact_metadata_mapping::FactMetadataMapping};

/// Complete scalar and per-member resolution states with every supporting claim.
pub(super) struct ScalarResolutionMapping;

impl ScalarResolutionMapping {
    pub(super) fn assertion<T>(
        value: &ScalarValue<T>,
        project: impl Fn(&T) -> wire::claim_value::Value,
    ) -> wire::ScalarResolution {
        use wire::scalar_resolution::State;

        let support = |support: &ValueSupport<T>| wire::AssertionSupport {
            value: ClaimValueMapping::wrap(project(support.value())).into(),
            claims: support.claims().iter().map(ToString::to_string).collect(),
            ..wire::AssertionSupport::default()
        };
        let state = match value {
            ScalarValue::Absent => State::Absent(true),
            ScalarValue::Resolved { support: selected } => State::from(support(selected)),
            ScalarValue::Unresolved { candidates } => State::from(wire::AssertionContenders {
                candidates: candidates.iter().map(support).collect(),
                ..wire::AssertionContenders::default()
            }),
        };
        wire::ScalarResolution {
            state: Some(state),
            ..wire::ScalarResolution::default()
        }
    }

    pub(super) fn membership(value: &ScalarValue<Membership>) -> wire::MembershipResolution {
        use wire::membership_resolution::State;

        let support = |support: &ValueSupport<Membership>| wire::MembershipSupport {
            membership: FactMetadataMapping::membership(*support.value()).into(),
            claims: support.claims().iter().map(ToString::to_string).collect(),
            ..wire::MembershipSupport::default()
        };
        let state = match value {
            ScalarValue::Absent => State::Absent(true),
            ScalarValue::Resolved { support: selected } => State::from(support(selected)),
            ScalarValue::Unresolved { candidates } => State::from(wire::MembershipContenders {
                candidates: candidates.iter().map(support).collect(),
                ..wire::MembershipContenders::default()
            }),
        };
        wire::MembershipResolution {
            state: Some(state),
            ..wire::MembershipResolution::default()
        }
    }
}
