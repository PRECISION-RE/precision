use serde::{Deserialize, Serialize};

use super::default_rankings::{
    default_boundary_policy, default_call_target_policy, default_comment_policy,
    default_name_policy, default_no_return_policy, default_reference_policy,
    default_switch_layout_policy, default_switch_target_policy,
};
use super::error::PolicyError;
use super::kind_policy::KindPolicy;
use super::override_target::OverrideTarget;
use super::policy_override::PolicyOverride;
use super::policy_wire::PolicyWire;
use super::source::{SourceActivation, SourceActivationOverride};
use crate::claims::ClaimContent;
use crate::facts::{FactKey, FactKind};
use crate::provenance::{EvidenceClass, SourceClass};

mod policy_projection;

impl precision_wire_model::WireValue for Policy {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        if !matches!(
            precision_wire_model::projection_checkpoint(),
            Ok(std::ops::ControlFlow::Continue(()))
        ) {
            return std::ops::ControlFlow::Break(());
        }
        precision_wire_model::WireValue::visit_root(
            &policy_projection::PolicyProjection::of(self),
            visitor,
        )
    }
}

/// The arbitration policy: the project policy of each kind of fact and the overrides decided by humans.
///
/// Built with [`Policy::builder`], or taken from [`Policy::default`], the default per-kind policy.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "PolicyWire")]
pub struct Policy {
    names: KindPolicy,
    comments: KindPolicy,
    #[serde(skip_serializing_if = "super::default_rankings::is_default_no_return_policy")]
    no_return: KindPolicy,
    #[serde(skip_serializing_if = "super::default_rankings::is_default_boundary_policy")]
    function_boundaries: KindPolicy,
    #[serde(skip_serializing_if = "super::default_rankings::is_default_call_target_policy")]
    call_targets: KindPolicy,
    #[serde(skip_serializing_if = "super::default_rankings::is_default_reference_policy")]
    cross_references: KindPolicy,
    #[serde(skip_serializing_if = "super::default_rankings::is_default_switch_layout_policy")]
    switch_layout: KindPolicy,
    #[serde(skip_serializing_if = "super::default_rankings::is_default_switch_target_policy")]
    switch_targets: KindPolicy,
    #[serde(skip_serializing_if = "super::default_rankings::is_default_convention_policy")]
    calling_convention: KindPolicy,
    #[serde(skip_serializing_if = "super::default_rankings::is_default_data_type_policy")]
    data_type: KindPolicy,
    #[serde(skip_serializing_if = "super::default_rankings::is_default_prototype_policy")]
    prototype: KindPolicy,
    overrides: Vec<PolicyOverride>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    source_overrides: Vec<SourceActivationOverride>,
}

#[bon::bon]
impl Policy {
    /// Policy with the given kind policies and overrides.
    ///
    /// Among overrides that cover the same fact slot, the last one in `overrides` is in force;
    /// an override of one fact slot is in force before an override of its kind.
    ///
    /// # Errors
    ///
    /// [`PolicyError::CombinerMismatch`] when a policy names a combiner that cannot combine the claims of its kind.
    #[builder(finish_fn = build)]
    pub fn new(
        names: KindPolicy,
        comments: KindPolicy,
        #[builder(default = default_no_return_policy())] no_return: KindPolicy,
        #[builder(default = default_boundary_policy())] function_boundaries: KindPolicy,
        #[builder(default = default_call_target_policy())] call_targets: KindPolicy,
        #[builder(default = default_reference_policy())] cross_references: KindPolicy,
        #[builder(default = default_switch_layout_policy())] switch_layout: KindPolicy,
        #[builder(default = default_switch_target_policy())] switch_targets: KindPolicy,
        #[builder(default = super::default_rankings::default_convention_policy())]
        calling_convention: KindPolicy,
        #[builder(default = super::default_rankings::default_data_type_policy())]
        data_type: KindPolicy,
        #[builder(default = super::default_rankings::default_prototype_policy())]
        prototype: KindPolicy,
        #[builder(default)] overrides: Vec<PolicyOverride>,
        #[builder(default)] source_overrides: Vec<SourceActivationOverride>,
    ) -> Result<Self, PolicyError> {
        names.validate_for(FactKind::Name)?;
        comments.validate_for(FactKind::Comment)?;
        no_return.validate_for(FactKind::NoReturn)?;
        function_boundaries.validate_for(FactKind::FunctionBoundaries)?;
        call_targets.validate_for(FactKind::CallTargets)?;
        cross_references.validate_for(FactKind::CrossReferences)?;
        switch_layout.validate_for(FactKind::SwitchLayout)?;
        switch_targets.validate_for(FactKind::SwitchTargets)?;
        calling_convention.validate_for(FactKind::CallingConvention)?;
        data_type.validate_for(FactKind::DataType)?;
        prototype.validate_for(FactKind::Prototype)?;
        for entry in &overrides {
            entry.policy().validate_for(entry.target().kind())?;
        }
        Ok(Self {
            names,
            comments,
            no_return,
            function_boundaries,
            call_targets,
            cross_references,
            switch_layout,
            switch_targets,
            calling_convention,
            data_type,
            prototype,
            overrides,
            source_overrides,
        })
    }
}

impl Policy {
    /// The policy in force for `fact`.
    #[must_use]
    pub fn for_fact(&self, fact: &FactKey) -> &KindPolicy {
        match self.for_fact_checked(fact, &mut || Ok::<_, std::convert::Infallible>(())) {
            Ok(policy) => policy,
            Err(never) => match never {},
        }
    }

    /// Selects the same override while checking each retained decision.
    pub(crate) fn for_fact_checked<E>(
        &self,
        fact: &FactKey,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<&KindPolicy, E> {
        checkpoint()?;
        for scope_is_fact in [true, false] {
            for entry in self.overrides.iter().rev() {
                checkpoint()?;
                if matches!(entry.target(), OverrideTarget::Fact { .. }) == scope_is_fact
                    && entry.target().covers(fact)
                {
                    return Ok(entry.policy());
                }
            }
        }
        Ok(self.base(fact.kind()))
    }

    /// Whether `claim` outranks `other` where the two speak of one thing from different fact slots.
    ///
    /// The policy of the slot of `claim` compares them, on their rank and then their evidence.
    /// The policy of the slot of `other` compares them when the first gives one of them no rank.
    /// Two claims that neither policy ranks together do not outrank each other.
    /// The evidence compared is the one each claim retains, as arbitration ranks a claim about an address.
    #[must_use]
    pub fn outranks(&self, claim: &ClaimContent, other: &ClaimContent) -> bool {
        self.outranks_statement(claim, &other.fact(), other.source(), other.evidence())
    }

    /// Whether `claim` outranks a statement of `source` and `evidence` made in the slot `fact` about the same
    /// thing, such as one a producer has yet to record as a claim.
    ///
    /// The two are compared as [`Self::outranks`] compares two claims.
    #[must_use]
    pub fn outranks_statement(
        &self,
        claim: &ClaimContent,
        fact: &FactKey,
        source: SourceClass,
        evidence: EvidenceClass,
    ) -> bool {
        [claim.fact(), *fact]
            .iter()
            .find_map(|slot| {
                let ranking = self.for_fact(slot);
                let key = |source, evidence| {
                    ranking
                        .rank_of(source, evidence)
                        .map(|rank| rank.contest_key(evidence))
                };
                Some(key(claim.source(), claim.evidence())? < key(source, evidence)?)
            })
            .unwrap_or(false)
    }

    /// The project policy of `kind`, without the overrides.
    #[must_use]
    pub const fn base(&self, kind: FactKind) -> &KindPolicy {
        match kind {
            FactKind::Name => &self.names,
            FactKind::Comment => &self.comments,
            FactKind::NoReturn => &self.no_return,
            FactKind::FunctionBoundaries => &self.function_boundaries,
            FactKind::CallTargets => &self.call_targets,
            FactKind::CrossReferences => &self.cross_references,
            FactKind::SwitchLayout => &self.switch_layout,
            FactKind::SwitchTargets => &self.switch_targets,
            FactKind::CallingConvention => &self.calling_convention,
            FactKind::Prototype => &self.prototype,
            FactKind::DataType => &self.data_type,
        }
    }

    /// The overrides, in the order they were decided.
    #[must_use]
    pub fn overrides(&self) -> &[PolicyOverride] {
        &self.overrides
    }

    /// Retains a checked override after earlier decisions, preserving their attribution.
    ///
    /// Repeating the latest identical decision for its exact target leaves the policy unchanged.
    ///
    /// # Errors
    /// [`PolicyError::CombinerMismatch`] when the override cannot combine its target's claims.
    pub fn with_override(mut self, entry: PolicyOverride) -> Result<Self, PolicyError> {
        entry.policy().validate_for(entry.target().kind())?;
        if self
            .overrides
            .iter()
            .rev()
            .find(|previous| previous.target() == entry.target())
            != Some(&entry)
        {
            self.overrides.push(entry);
        }
        Ok(self)
    }

    /// Original source activation decisions in retained decision order.
    #[must_use]
    pub fn source_overrides(&self) -> &[SourceActivationOverride] {
        &self.source_overrides
    }

    /// Latest matching activation; absent controls leave the source enabled.
    #[must_use]
    pub fn source_activation(&self, content: &ClaimContent) -> SourceActivation {
        match self.source_activation_checked(content, &mut || Ok::<_, std::convert::Infallible>(()))
        {
            Ok(activation) => activation,
            Err(never) => match never {},
        }
    }

    /// Selects the latest matching source control with a checkpoint per decision.
    pub(crate) fn source_activation_checked<E>(
        &self,
        content: &ClaimContent,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<SourceActivation, E> {
        checkpoint()?;
        for entry in self.source_overrides.iter().rev() {
            checkpoint()?;
            if entry.selector().covers(content) {
                return Ok(entry.activation());
            }
        }
        Ok(SourceActivation::Enabled)
    }

    /// Retains a source control unless the latest overlapping decision is identical.
    #[must_use]
    pub fn with_source_override(mut self, entry: SourceActivationOverride) -> Self {
        if self
            .source_overrides
            .iter()
            .rev()
            .find(|previous| previous.selector().overlaps(entry.selector()))
            != Some(&entry)
        {
            self.source_overrides.push(entry);
        }
        self
    }
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            names: default_name_policy(),
            comments: default_comment_policy(),
            no_return: default_no_return_policy(),
            function_boundaries: default_boundary_policy(),
            call_targets: default_call_target_policy(),
            cross_references: default_reference_policy(),
            switch_layout: default_switch_layout_policy(),
            switch_targets: default_switch_target_policy(),
            calling_convention: super::default_rankings::default_convention_policy(),
            data_type: super::default_rankings::default_data_type_policy(),
            prototype: super::default_rankings::default_prototype_policy(),
            overrides: Vec::new(),
            source_overrides: Vec::new(),
        }
    }
}

impl TryFrom<PolicyWire> for Policy {
    type Error = PolicyError;

    fn try_from(wire: PolicyWire) -> Result<Self, Self::Error> {
        Self::builder()
            .names(wire.names)
            .comments(wire.comments)
            .no_return(wire.no_return)
            .function_boundaries(wire.function_boundaries)
            .call_targets(wire.call_targets)
            .cross_references(wire.cross_references)
            .switch_layout(wire.switch_layout)
            .switch_targets(wire.switch_targets)
            .calling_convention(wire.calling_convention)
            .data_type(wire.data_type)
            .prototype(wire.prototype)
            .overrides(wire.overrides)
            .source_overrides(wire.source_overrides)
            .build()
    }
}

#[cfg(test)]
mod tests {
    use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};

    use super::{Policy, PolicyError};
    use crate::facts::{Element, FactKey, FactKind};
    use crate::policies::{Combiner, KindPolicy, OverrideTarget, PolicyOverride, RankEntry};
    use crate::provenance::{EvidenceClass, SourceClass};

    fn fact(address: u64) -> FactKey {
        FactKey::builder()
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(address)),
            ))
            .kind(FactKind::Name)
            .build()
    }

    fn heuristic_only() -> KindPolicy {
        KindPolicy::builder()
            .combiner(Combiner::PrimaryWithAliases)
            .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
            .build()
    }

    fn reviewer() -> precision_attribution::TrackedAttribution {
        let record = AttributionRecord::builder()
            .client(ClientName::new("cli").unwrap())
            .author(AuthorName::new("operator").unwrap())
            .build();
        TrackingLevel::Complete.project(&record)
    }

    fn decision(target: OverrideTarget, policy: KindPolicy) -> PolicyOverride {
        PolicyOverride::builder()
            .target(target)
            .policy(policy)
            .decided_by(reviewer())
            .build()
    }

    fn with_overrides(overrides: Vec<PolicyOverride>) -> Policy {
        let base = Policy::default();
        Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .overrides(overrides)
            .build()
            .unwrap()
    }

    fn ranks_debug_information(policy: &KindPolicy) -> bool {
        policy
            .rank_of(SourceClass::DebugInformation, EvidenceClass::Exact)
            .is_some()
    }

    #[test]
    fn without_an_override_the_project_policy_is_in_force() {
        let policy = Policy::default();
        assert!(ranks_debug_information(policy.for_fact(&fact(1))));
    }

    #[test]
    fn a_kind_override_replaces_the_project_policy_for_every_fact_of_the_kind() {
        let policy = with_overrides(vec![decision(
            OverrideTarget::Kind {
                kind: FactKind::Name,
            },
            heuristic_only(),
        )]);
        assert!(!ranks_debug_information(policy.for_fact(&fact(1))));
        assert!(!ranks_debug_information(policy.for_fact(&fact(2))));
    }

    #[test]
    fn a_fact_override_beats_a_kind_override_whatever_their_order() {
        let kind = decision(
            OverrideTarget::Kind {
                kind: FactKind::Name,
            },
            heuristic_only(),
        );
        let slot = decision(
            OverrideTarget::Fact { fact: fact(1) },
            Policy::default().base(FactKind::Name).clone(),
        );
        for overrides in [vec![kind.clone(), slot.clone()], vec![slot, kind]] {
            let policy = with_overrides(overrides);
            assert!(ranks_debug_information(policy.for_fact(&fact(1))));
            assert!(!ranks_debug_information(policy.for_fact(&fact(2))));
        }
    }

    #[test]
    fn the_last_override_of_one_target_is_in_force() {
        let target = OverrideTarget::Kind {
            kind: FactKind::Name,
        };
        let policy = with_overrides(vec![
            decision(target, heuristic_only()),
            decision(target, Policy::default().base(FactKind::Name).clone()),
        ]);
        assert!(ranks_debug_information(policy.for_fact(&fact(1))));
    }

    #[test]
    fn a_combiner_that_cannot_combine_the_kind_is_refused() {
        let wrong = KindPolicy::builder()
            .combiner(Combiner::KeepAll)
            .ranking(Vec::new())
            .build();
        let policy = Policy::builder()
            .names(wrong)
            .comments(Policy::default().base(FactKind::Comment).clone())
            .build();
        assert_eq!(
            policy.unwrap_err(),
            PolicyError::CombinerMismatch {
                kind: FactKind::Name,
                combiner: Combiner::KeepAll
            }
        );
    }

    #[test]
    fn an_override_with_a_combiner_that_cannot_combine_its_kind_is_refused() {
        let base = Policy::default();
        let policy = Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .overrides(vec![decision(
                OverrideTarget::Kind {
                    kind: FactKind::Comment,
                },
                heuristic_only(),
            )])
            .build();
        assert!(policy.is_err());
    }

    #[test]
    fn a_policy_round_trips_through_json_and_deserialisation_validates_it() {
        let policy = Policy::default();
        let json = serde_json::to_string(&policy).unwrap();
        assert_eq!(serde_json::from_str::<Policy>(&json).unwrap(), policy);
        let invalid = json.replacen("primary_with_aliases", "keep_all", 1);
        assert!(serde_json::from_str::<Policy>(&invalid).is_err());
    }

    #[test]
    fn appended_overrides_retain_history_and_repeat_only_the_current_decision() {
        let target = OverrideTarget::Kind {
            kind: FactKind::Name,
        };
        let first = decision(target, heuristic_only());
        let changed = decision(target, Policy::default().base(FactKind::Name).clone());
        let other = decision(OverrideTarget::Fact { fact: fact(1) }, heuristic_only());
        let policy = Policy::default()
            .with_override(first.clone())
            .unwrap()
            .with_override(other.clone())
            .unwrap();
        assert_eq!(policy.clone().with_override(first.clone()).unwrap(), policy);
        let policy = policy.with_override(changed.clone()).unwrap();
        assert_eq!(policy.overrides(), &[first.clone(), other.clone(), changed]);
        let policy = policy.with_override(first.clone()).unwrap();
        assert_eq!(policy.overrides().len(), 4);
        assert_eq!(policy.overrides().last(), Some(&first));
        assert_eq!(policy.for_fact(&fact(1)), other.policy());
    }

    #[test]
    fn appended_overrides_validate_the_combiner_before_retention() {
        let invalid = decision(
            OverrideTarget::Kind {
                kind: FactKind::Comment,
            },
            heuristic_only(),
        );
        assert_eq!(
            Policy::default().with_override(invalid).unwrap_err(),
            PolicyError::CombinerMismatch {
                kind: FactKind::Comment,
                combiner: Combiner::PrimaryWithAliases,
            }
        );
    }

    fn source_decision(
        selector: crate::SourceSelector,
        activation: crate::SourceActivation,
    ) -> crate::SourceActivationOverride {
        crate::SourceActivationOverride::builder()
            .selector(selector)
            .activation(activation)
            .decided_by(reviewer())
            .build()
    }

    fn source_content() -> crate::ClaimContent {
        crate::ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(fact(1).element())
            .value(crate::FactValue::Name {
                name: crate::SymbolName::new("retained").unwrap(),
                role: crate::NameRole::Primary,
            })
            .source(SourceClass::DebugInformation)
            .producer(
                crate::Producer::builder()
                    .name(crate::ProducerName::new("parser").unwrap())
                    .version(crate::ProducerVersion::new("1").unwrap())
                    .build(),
            )
            .attribution(reviewer())
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap()
    }

    #[test]
    fn checked_policy_scans_preserve_selection_and_first_stop() {
        use crate::{SourceActivation, SourceSelector};
        let content = source_content();
        let policy = with_overrides(vec![decision(
            OverrideTarget::Fact {
                fact: content.fact(),
            },
            heuristic_only(),
        )])
        .with_source_override(source_decision(
            SourceSelector::builder()
                .source(SourceClass::DebugInformation)
                .build(),
            SourceActivation::Disabled,
        ));
        assert_eq!(
            policy
                .for_fact_checked(&content.fact(), &mut || Ok::<_, ()>(()))
                .unwrap(),
            policy.for_fact(&content.fact()),
        );
        assert_eq!(
            policy
                .source_activation_checked(&content, &mut || Ok::<_, ()>(()))
                .unwrap(),
            policy.source_activation(&content),
        );
        assert!(matches!(
            policy.for_fact_checked(&content.fact(), &mut || Err("stop")),
            Err("stop")
        ));
        assert!(matches!(
            policy.source_activation_checked(&content, &mut || Err("stop")),
            Err("stop")
        ));
    }

    #[test]
    fn source_activation_preserves_default_bytes_and_uses_the_last_matching_control() {
        use crate::{SourceActivation, SourceSelector};
        let content = source_content();
        let base = Policy::default();
        assert_eq!(base.source_activation(&content), SourceActivation::Enabled);
        assert_eq!(
            serde_json::to_value(&base).unwrap().get("source_overrides"),
            None
        );
        let broad = SourceSelector::builder()
            .source(SourceClass::DebugInformation)
            .build();
        let narrow = SourceSelector::builder()
            .source(SourceClass::DebugInformation)
            .producer(content.producer().name().clone())
            .version(content.producer().version().clone())
            .target(OverrideTarget::Fact {
                fact: content.fact(),
            })
            .build();
        let policy =
            base.with_source_override(source_decision(broad.clone(), SourceActivation::Disabled));
        assert_eq!(
            policy.source_activation(&content),
            SourceActivation::Disabled
        );
        let policy =
            policy.with_source_override(source_decision(narrow, SourceActivation::Enabled));
        assert_eq!(
            policy.source_activation(&content),
            SourceActivation::Enabled
        );
        let policy =
            policy.with_source_override(source_decision(broad, SourceActivation::Disabled));
        assert_eq!(
            policy.source_activation(&content),
            SourceActivation::Disabled
        );
        assert_eq!(policy.source_overrides().len(), 3);
        assert_eq!(
            serde_json::from_value::<Policy>(serde_json::to_value(&policy).unwrap()).unwrap(),
            policy
        );
        assert_eq!(policy.source_overrides()[0].decided_by(), &reviewer());
    }

    #[test]
    fn source_repeats_skip_disjoint_changes_but_reassert_after_intersecting_controls() {
        use crate::{SourceActivation, SourceSelector};
        let broad = SourceSelector::builder()
            .source(SourceClass::DebugInformation)
            .build();
        let first = source_decision(broad, SourceActivation::Disabled);
        let other = source_decision(
            SourceSelector::builder()
                .source(SourceClass::AnalysisHeuristic)
                .build(),
            SourceActivation::Disabled,
        );
        let policy = Policy::default()
            .with_source_override(first.clone())
            .with_source_override(other);
        assert_eq!(policy.clone().with_source_override(first.clone()), policy);
        let overlapping = source_decision(
            SourceSelector::builder()
                .source(SourceClass::DebugInformation)
                .producer(crate::ProducerName::new("parser").unwrap())
                .build(),
            SourceActivation::Enabled,
        );
        let policy = policy.with_source_override(overlapping);
        let reapplied = policy.clone().with_source_override(first.clone());
        assert_eq!(
            reapplied.source_overrides().len(),
            policy.source_overrides().len() + 1
        );
        assert_eq!(reapplied.source_overrides().last(), Some(&first));
        assert_eq!(
            reapplied.source_activation(&source_content()),
            SourceActivation::Disabled
        );
    }
}
