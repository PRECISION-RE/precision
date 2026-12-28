use precision_claims::{ClaimStanding, EffectiveValue, ResolvedFact};
use precision_contract::precision::annotation::v1 as wire;

use super::{
    abi_mapping::AbiMapping, annotation_value_mapping::AnnotationValueMapping,
    claim_value_mapping::ClaimValueMapping, fact_reference_mapping::FactReferenceMapping,
    scalar_resolution_mapping::ScalarResolutionMapping,
    set_resolution_mapping::SetResolutionMapping, type_mapping::TypeMapping,
};

/// Complete computed fact values, unresolved evidence and retained claim standings.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedFactMapping;

impl ResolvedFactMapping {
    /// Every independently resolved slot in the supplied canonical fact order.
    #[must_use]
    pub fn facts(facts: &[ResolvedFact]) -> wire::GetFactsResponse {
        wire::GetFactsResponse {
            facts: facts.iter().map(Self::fact).collect(),
            ..wire::GetFactsResponse::default()
        }
    }

    /// One computed slot, preserving every contender and retained disposition.
    #[must_use]
    pub fn fact(fact: &ResolvedFact) -> wire::ResolvedFact {
        use wire::{claim_value::Value as Assertion, resolved_fact::Value};

        let value = match fact.value() {
            EffectiveValue::DataType { assertion } => {
                Value::from(ScalarResolutionMapping::assertion(assertion, |value| {
                    Assertion::from(TypeMapping::data(value))
                }))
            }
            EffectiveValue::Prototype { assertion } => {
                Value::from(ScalarResolutionMapping::assertion(assertion, |value| {
                    Assertion::from(TypeMapping::prototype(value))
                }))
            }
            EffectiveValue::CallingConvention {
                assertion,
                common_storage,
            } => Value::from(wire::ConventionResolution {
                assertion: ScalarResolutionMapping::assertion(assertion, |value| {
                    Assertion::from(AbiMapping::assertion(value))
                })
                .into(),
                common_storage: common_storage
                    .as_ref()
                    .map(|support| wire::StorageSupport {
                        storage: AbiMapping::storage(support.value()).into(),
                        claims: support.claims().iter().map(ToString::to_string).collect(),
                        ..wire::StorageSupport::default()
                    })
                    .into(),
                ..wire::ConventionResolution::default()
            }),
            EffectiveValue::SwitchLayout { layout } => Value::from(
                ScalarResolutionMapping::assertion(layout, ClaimValueMapping::layout),
            ),
            EffectiveValue::SwitchTargets { targets } | EffectiveValue::CallTargets { targets } => {
                Value::from(SetResolutionMapping::targets(targets))
            }
            EffectiveValue::CrossReferences { references } => {
                Value::from(SetResolutionMapping::references(references))
            }
            EffectiveValue::FunctionBoundaries { body } => Value::from(
                ScalarResolutionMapping::assertion(body, ClaimValueMapping::body),
            ),
            EffectiveValue::NoReturn { behavior } => {
                Value::from(ScalarResolutionMapping::assertion(behavior, |value| {
                    ClaimValueMapping::behavior(*value)
                }))
            }
            EffectiveValue::Name { primary, aliases } => {
                Value::from(AnnotationValueMapping::names(primary, aliases))
            }
            EffectiveValue::Comments { groups } => {
                Value::from(AnnotationValueMapping::comments(groups))
            }
        };
        wire::ResolvedFact {
            fact: FactReferenceMapping::fact(fact.fact()).into(),
            value: Some(value),
            standings: fact
                .standings()
                .iter()
                .map(|(claim, standing)| wire::ClaimDisposition {
                    claim_id: claim.to_string(),
                    standing: Self::standing(*standing).into(),
                    ..wire::ClaimDisposition::default()
                })
                .collect(),
            ..wire::ResolvedFact::default()
        }
    }

    const fn standing(standing: ClaimStanding) -> wire::ClaimStanding {
        match standing {
            ClaimStanding::Effective => wire::ClaimStanding::CLAIM_STANDING_EFFECTIVE,
            ClaimStanding::PartiallyEffective => {
                wire::ClaimStanding::CLAIM_STANDING_PARTIALLY_EFFECTIVE
            }
            ClaimStanding::Overruled => wire::ClaimStanding::CLAIM_STANDING_OVERRULED,
            ClaimStanding::Tied => wire::ClaimStanding::CLAIM_STANDING_TIED,
            ClaimStanding::Inapplicable => wire::ClaimStanding::CLAIM_STANDING_INAPPLICABLE,
            ClaimStanding::Unranked => wire::ClaimStanding::CLAIM_STANDING_UNRANKED,
            ClaimStanding::Retracted => wire::ClaimStanding::CLAIM_STANDING_RETRACTED,
            ClaimStanding::Disabled => wire::ClaimStanding::CLAIM_STANDING_DISABLED,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ClaimStanding, ResolvedFactMapping, wire};

    #[test]
    fn disabled_sources_have_a_distinct_lossless_wire_standing() {
        let standing = ResolvedFactMapping::standing(ClaimStanding::Disabled);
        assert_eq!(standing, wire::ClaimStanding::CLAIM_STANDING_DISABLED);
        assert_eq!(
            serde_json::to_value(standing).unwrap(),
            "CLAIM_STANDING_DISABLED"
        );
    }
}
