use crate::RequestValidation;
use crate::mapping::{
    fact_metadata_mapping::FactMetadataMapping, fact_reference_mapping::FactReferenceMapping,
    input_validation::InputValidation,
};
use connectrpc::ConnectError;
use precision_claims::{Combiner, KindPolicy, OverrideTarget, RankEntry};
use precision_contract::precision::annotation::v1 as wire;
use precision_resource_bounds::ResourceBounds;

/// Checked scopes and ordered policy priorities decoded before durable decisions.
#[derive(Debug, Clone, Copy)]
pub struct PolicyInputMapping;
impl PolicyInputMapping {
    /// Validates a whole-kind or complete subject/component policy target.
    ///
    /// # Errors
    /// Missing scopes, malformed identities and unknown enums yield `invalid_argument`.
    pub fn target(target: &wire::PolicyTarget) -> Result<OverrideTarget, ConnectError> {
        use wire::policy_target::Target;
        RequestValidation::check(target)?;
        match target
            .target
            .as_ref()
            .ok_or_else(|| InputValidation::missing("policy.target"))?
        {
            Target::Kind(kind) => Ok(OverrideTarget::Kind {
                kind: FactMetadataMapping::parse_kind(*kind)?,
            }),
            Target::Fact(fact) => Ok(OverrideTarget::Fact {
                fact: FactReferenceMapping::parse(fact)?,
            }),
        }
    }

    /// Validates a policy and admits every incoming ranking entry before construction.
    ///
    /// # Errors
    /// Unknown enums yield `invalid_argument`; excessive entries yield `resource_exhausted`.
    pub fn policy(
        policy: &wire::KindArbitrationPolicy,
        bounds: &ResourceBounds,
    ) -> Result<KindPolicy, ConnectError> {
        RequestValidation::check(policy)?;
        InputValidation::entries(policy.ranking.len(), bounds)?;
        let combiner = match policy.combiner.as_known() {
            Some(wire::PolicyCombiner::POLICY_COMBINER_PRIMARY_WITH_ALIASES) => {
                Combiner::PrimaryWithAliases
            }
            Some(wire::PolicyCombiner::POLICY_COMBINER_KEEP_ALL) => Combiner::KeepAll,
            Some(wire::PolicyCombiner::POLICY_COMBINER_REFUTABLE_RETURN) => {
                Combiner::RefutableReturn
            }
            Some(wire::PolicyCombiner::POLICY_COMBINER_PICK_ONE) => Combiner::PickOne,
            Some(wire::PolicyCombiner::POLICY_COMBINER_PROVENANCE_UNION) => {
                Combiner::ProvenanceUnion
            }
            Some(wire::PolicyCombiner::POLICY_COMBINER_UNSPECIFIED) | None => {
                return Err(InputValidation::enumeration("policy.combiner"));
            }
        };
        let ranking = policy
            .ranking
            .iter()
            .map(|entry| {
                let source = FactMetadataMapping::parse_source(entry.source)?;
                Ok(match entry.evidence {
                    Some(evidence) => RankEntry::only()
                        .source(source)
                        .evidence(FactMetadataMapping::parse_evidence(evidence)?)
                        .build(),
                    None => RankEntry::any(source),
                })
            })
            .collect::<Result<Vec<_>, ConnectError>>()?;
        Ok(KindPolicy::builder()
            .combiner(combiner)
            .ranking(ranking)
            .build())
    }
}
