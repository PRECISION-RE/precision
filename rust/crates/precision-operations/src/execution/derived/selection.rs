use super::super::Operations;
use crate::native::NativeProducerError;
use crate::{ChangeReceipt, OperationError};
use precision_attribution::{AttributionRecord, DecisionOrigin};
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::{NamespaceId, SelectedAnalysis, SelectedAnalysisError, SelectedAnalysisSet};
use precision_journal::{AnalysisRevision, JournalError, ManifestEdit, RecoveryConfirmation};
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Explicit attributed selection of one actual native recipe at the examined view.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// # Errors
    /// Nonhuman origin, actual recipe refusal, conflicting configuration or changed transactional view.
    pub fn select_native_analysis(
        &self,
        input: InputIdentity,
        additional_entries: &[VirtualAddress],
        minimum_string_characters: u32,
        expected: AnalysisRevision,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if who.decision_origin() != DecisionOrigin::Human {
            return Err(NativeProducerError::HumanSelectionRequired.into());
        }
        let ControlFlow::Continue(recipe) =
            self.native_recipe(input, additional_entries, minimum_string_characters)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let namespace = recipe.namespace().map_err(JournalError::from)?;
        let ControlFlow::Continue(snapshot) = self.project.journal().arbitration_snapshot()? else {
            return Ok(ControlFlow::Break(()));
        };
        let tracked = self.tracked(who);
        let mut selected = snapshot.manifest().selected_analysis().to_vec();
        if let Some(existing) = selected
            .iter()
            .find(|selection| selection.namespace == namespace)
        {
            if existing.request != recipe.request {
                return Err(NativeProducerError::from(
                    SelectedAnalysisError::ConflictingNamespace { namespace },
                )
                .into());
            }
        } else {
            selected.push(
                SelectedAnalysis::builder()
                    .namespace(namespace)
                    .request(recipe.request)
                    .selected_by(tracked.clone())
                    .build(),
            );
        }
        let selected = SelectedAnalysisSet::new(selected).map_err(NativeProducerError::from)?;
        let ControlFlow::Continue(outcome) = self.project.commit_changes_on_view(
            tracked,
            Vec::new(),
            vec![ManifestEdit::set_selected_analysis(selected)],
            Vec::new(),
            Some(expected),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(None, outcome)
            .map(ControlFlow::Continue)
    }

    /// Confirms the drifted native output of `namespace` as its new baseline at the examined view.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// # Errors
    /// Nonhuman origin, a namespace that is not pending drift, or a changed transactional view.
    pub fn confirm_drifted_analysis(
        &self,
        namespace: NamespaceId,
        expected: AnalysisRevision,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if who.decision_origin() != DecisionOrigin::Human {
            return Err(NativeProducerError::HumanSelectionRequired.into());
        }
        let ControlFlow::Continue(outcome) =
            self.project
                .confirm_drift_on_view(self.tracked(who), namespace, expected)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(None, outcome)
            .map(ControlFlow::Continue)
    }

    /// Confirms the candidate output of a namespace that has no trusted baseline as its new baseline, at the
    /// examined view.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// The confirmation is bound to the candidate digest and the evidence address it names; the namespace must still
    /// hold exactly that candidate.
    ///
    /// # Errors
    /// Nonhuman origin, a namespace that holds no such candidate, or a changed transactional view.
    pub fn confirm_recovered_analysis(
        &self,
        confirmation: RecoveryConfirmation,
        expected: AnalysisRevision,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if who.decision_origin() != DecisionOrigin::Human {
            return Err(NativeProducerError::HumanSelectionRequired.into());
        }
        let ControlFlow::Continue(outcome) =
            self.project
                .confirm_recovery_on_view(self.tracked(who), confirmation, expected)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(None, outcome)
            .map(ControlFlow::Continue)
    }

    /// Withdraws selected support while retaining the exact original namespace evidence.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// # Errors
    /// Nonhuman origin, invalid configuration or changed transactional view.
    pub fn deselect_analysis(
        &self,
        namespace: NamespaceId,
        expected: AnalysisRevision,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if who.decision_origin() != DecisionOrigin::Human {
            return Err(NativeProducerError::HumanSelectionRequired.into());
        }
        let ControlFlow::Continue(snapshot) = self.project.journal().arbitration_snapshot()? else {
            return Ok(ControlFlow::Break(()));
        };
        let selected = snapshot
            .manifest()
            .selected_analysis()
            .iter()
            .filter(|selection| selection.namespace != namespace)
            .cloned()
            .collect();
        let selected = SelectedAnalysisSet::new(selected).map_err(NativeProducerError::from)?;
        let ControlFlow::Continue(outcome) = self.project.commit_changes_on_view(
            self.tracked(who),
            Vec::new(),
            vec![ManifestEdit::set_selected_analysis(selected)],
            Vec::new(),
            Some(expected),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.change_receipt(None, outcome)
            .map(ControlFlow::Continue)
    }
}
