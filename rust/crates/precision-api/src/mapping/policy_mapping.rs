use super::{
    SourceControlMapping, fact_metadata_mapping::FactMetadataMapping,
    fact_reference_mapping::FactReferenceMapping,
    tracked_attribution_mapping::TrackedAttributionMapping,
};
use precision_claims::{Combiner, FactKind, KindPolicy, OverrideTarget, Policy, PolicyOverride};
use precision_contract::precision::annotation::v1 as wire;

/// Complete project policy projection preserving retained attribution and ranking order.
#[derive(Debug, Clone, Copy)]
pub struct PolicyMapping;
impl PolicyMapping {
    /// Every base row and attributed override in stable application order.
    #[must_use]
    pub fn policy(policy: &Policy) -> wire::ArbitrationPolicy {
        let base_rows = FactKind::ALL
            .into_iter()
            .map(|kind| wire::PolicyBaseRow {
                kind: FactMetadataMapping::fact_kind(kind).into(),
                policy: Self::kind_policy(policy.base(kind)).into(),
                ..Default::default()
            })
            .collect();
        let overrides = policy
            .overrides()
            .iter()
            .map(Self::override_record)
            .collect();
        wire::ArbitrationPolicy {
            base_rows,
            overrides,
            source_overrides: policy
                .source_overrides()
                .iter()
                .map(SourceControlMapping::override_record)
                .collect(),
            ..Default::default()
        }
    }

    /// Complete targeted policy decision with its original tracked decider.
    #[must_use]
    pub fn override_record(entry: &PolicyOverride) -> wire::ArbitrationPolicyOverride {
        wire::ArbitrationPolicyOverride {
            target: Self::target(*entry.target()).into(),
            policy: Self::kind_policy(entry.policy()).into(),
            decided_by: TrackedAttributionMapping::attribution(entry.decided_by()).into(),
            ..Default::default()
        }
    }

    /// Exact whole-kind or subject/component target.
    #[must_use]
    pub fn target(target: OverrideTarget) -> wire::PolicyTarget {
        use wire::policy_target::Target;
        let target = match target {
            OverrideTarget::Kind { kind } => {
                Target::Kind(FactMetadataMapping::fact_kind(kind).into())
            }
            OverrideTarget::Fact { fact } => Target::from(FactReferenceMapping::fact(fact)),
        };
        wire::PolicyTarget {
            target: Some(target),
            ..Default::default()
        }
    }

    /// Complete combiner and ordered source/evidence priorities.
    #[must_use]
    pub fn kind_policy(policy: &KindPolicy) -> wire::KindArbitrationPolicy {
        let combiner = match policy.combiner() {
            Combiner::PrimaryWithAliases => {
                wire::PolicyCombiner::POLICY_COMBINER_PRIMARY_WITH_ALIASES
            }
            Combiner::KeepAll => wire::PolicyCombiner::POLICY_COMBINER_KEEP_ALL,
            Combiner::RefutableReturn => wire::PolicyCombiner::POLICY_COMBINER_REFUTABLE_RETURN,
            Combiner::PickOne => wire::PolicyCombiner::POLICY_COMBINER_PICK_ONE,
            Combiner::ProvenanceUnion => wire::PolicyCombiner::POLICY_COMBINER_PROVENANCE_UNION,
        };
        wire::KindArbitrationPolicy {
            combiner: combiner.into(),
            ranking: policy
                .ranking()
                .iter()
                .map(|entry| wire::PolicyRankEntry {
                    source: FactMetadataMapping::source_class(entry.source()).into(),
                    evidence: entry
                        .evidence()
                        .map(|evidence| FactMetadataMapping::evidence(evidence).into()),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }
}
