use precision_attribution::{AttributionRecord, DecisionOrigin};
use precision_claims::{
    Claim, ClaimId, ClaimOwner, Element, FactValue, KindPolicy, OverrideTarget, Policy,
    PolicyOverride, ProducerName, ResolvedFact, SourceActivation, SourceActivationOverride,
    SourceSelector,
};
use precision_journal::{ClaimEdit, EntityEdit};
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;

use super::Operations;
use crate::constants::PRODUCER_NAME;
use crate::decisions::{decision_claim, decision_source};
use crate::{ChangeReceipt, OperationError};

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Records an attributed decision on one independently resolved fact component.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// The same owner's prior decisions are retracted atomically; comments and aliases accumulate.
    /// Other components and owners retain their assertions.
    ///
    /// # Errors
    ///
    /// [`OperationError::InputNotAnalysed`] for an unregistered addressed input.
    /// [`OperationError::Claim`] for an assertion incompatible with its subject, and journal/project errors.
    pub fn decide_fact(
        &self,
        element: Element,
        value: FactValue,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        self.validate_subject(element)?;
        let tracked = self.tracked(who);
        let claim = decision_claim(
            element,
            value,
            who.decision_origin(),
            &tracked,
            None,
            &self.bounds,
        )?;
        let id = claim.id();
        let ControlFlow::Continue(outcome) = self.project.append(
            tracked,
            vec![EntityEdit::new(
                element,
                vec![ClaimEdit::replace_owned(claim)],
            )],
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(Some(id), outcome)
            .map(ControlFlow::Continue)
    }

    /// Every independently resolved fact and retained claim standing for the subject.
    /// A nested source stop returns `ControlFlow::Break` without facts.
    ///
    /// # Errors
    ///
    /// Project errors when the current claims or policy cannot be read.
    pub fn element_facts(
        &self,
        element: Element,
    ) -> Result<ControlFlow<(), Vec<ResolvedFact>>, OperationError> {
        let ControlFlow::Continue(resolution) = self.project.resolution()? else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(
            resolution
                .facts()
                .iter()
                .filter(|fact| fact.fact().element() == element)
                .cloned()
                .collect(),
        ))
    }

    /// Original canonical and derived assertions for the subject from one coherent view.
    /// A nested source stop returns `ControlFlow::Break` without claims.
    /// Retracted, inapplicable, unselected and pending assertions remain inspectable.
    ///
    /// # Errors
    ///
    /// Journal errors when the canonical and derived snapshot cannot be read.
    pub fn claims(&self, element: Element) -> Result<ControlFlow<(), Vec<Claim>>, OperationError> {
        let ControlFlow::Continue(snapshot) = self.project.journal().arbitration_snapshot()? else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(snapshot.claims_of_element(&element)?)
    }

    /// Retracts a decision owned by this producer and the recorded identity of `who`.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// Repeating an owned retraction leaves the journal unchanged.
    ///
    /// # Errors
    ///
    /// [`precision_journal::JournalError::UnknownClaim`] for an absent claim.
    /// [`precision_journal::JournalError::ClaimNotOwned`] for another recorded owner, and project errors.
    pub fn retract_claim(
        &self,
        element: Element,
        claim: ClaimId,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let tracked = self.tracked(who);
        let owner = ClaimOwner::builder()
            .source(decision_source(who.decision_origin()))
            .producer(ProducerName::new(PRODUCER_NAME)?)
            .attribution(tracked.clone())
            .build();
        let ControlFlow::Continue(outcome) = self.project.append(
            tracked,
            vec![EntityEdit::new(
                element,
                vec![ClaimEdit::retract_owned(claim, owner)],
            )],
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(Some(claim), outcome)
            .map(ControlFlow::Continue)
    }

    /// Replaces the project policy with an attributed, undoable human decision.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// # Errors
    ///
    /// [`OperationError::PolicyRequiresHuman`] for an LLM decision, and project errors.
    pub fn set_arbitration_policy(
        &self,
        policy: Policy,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Self::require_human_policy(who)?;
        let ControlFlow::Continue(outcome) = self.project.set_policy(policy, self.tracked(who))?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(None, outcome)
            .map(ControlFlow::Continue)
    }

    /// The complete current policy with every retained attributed override.
    ///
    /// # Errors
    /// Project errors when the manifest cannot be read.
    pub fn arbitration_policy(&self) -> Result<Policy, OperationError> {
        Ok(self.project.manifest()?.policy().clone())
    }

    /// Records one human override against the current transactional policy.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// # Errors
    /// [`OperationError::PolicyRequiresHuman`] for an LLM decision.
    /// Subject validation and project errors, including an incompatible combiner.
    pub fn override_arbitration_policy(
        &self,
        target: OverrideTarget,
        policy: KindPolicy,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Self::require_human_policy(who)?;
        if let OverrideTarget::Fact { fact } = target {
            self.validate_subject(fact.element())?;
        }
        let attribution = self.tracked(who);
        let entry = PolicyOverride::builder()
            .target(target)
            .policy(policy)
            .decided_by(attribution.clone())
            .build();
        let ControlFlow::Continue(outcome) = self.project.override_policy(entry, attribution)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(None, outcome)
            .map(ControlFlow::Continue)
    }

    /// Records a human activation control over retained source assertions.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// # Errors
    /// [`OperationError::PolicyRequiresHuman`] for an LLM decision.
    /// Subject validation and project errors, including canonical write admission.
    pub fn set_source_activation(
        &self,
        selector: SourceSelector,
        activation: SourceActivation,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Self::require_human_policy(who)?;
        if let Some(OverrideTarget::Fact { fact }) = selector.target() {
            self.validate_subject(fact.element())?;
        }
        let attribution = self.tracked(who);
        let entry = SourceActivationOverride::builder()
            .selector(selector)
            .activation(activation)
            .decided_by(attribution.clone())
            .build();
        let ControlFlow::Continue(outcome) = self
            .project
            .override_source_activation(entry, attribution)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(None, outcome)
            .map(ControlFlow::Continue)
    }

    fn require_human_policy(who: &AttributionRecord) -> Result<(), OperationError> {
        match who.decision_origin() {
            DecisionOrigin::Human => Ok(()),
            DecisionOrigin::Llm => Err(OperationError::PolicyRequiresHuman),
        }
    }
}
