use super::super::Operations;
use super::prepared_selected_analysis::PreparedSelectedAnalysis;
use super::recipe_check::check_selected_recipe;
use super::scheduling_witness::scheduling_witness;
use crate::{NativeProducerError, OperationError, PreparedNativeAnalysis, QualifiedAnalysisResult};
use precision_binary_model::InputIdentity;
use precision_claims::{NamespaceId, SelectedAnalysis};
use precision_journal::{
    AnalysisRevision, ArbitrationSnapshot, JournalError, NamespaceState, PendingCause,
};
use precision_pass_host::{PassBudget, PassTrigger};
use precision_store::Store;
use precision_version_control::VersionControl;
use std::collections::BTreeSet;
use std::ops::ControlFlow;

impl<S: Store, V: VersionControl> Operations<S, V> {
    pub(super) fn prepare_selected(
        &self,
        current: &ArbitrationSnapshot,
        selection: &SelectedAnalysis,
        attempted: &mut BTreeSet<(NamespaceId, InputIdentity)>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ControlFlow<(), PreparedSelectedAnalysis>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        current
            .require_namespace_metadata(selection.namespace)
            .map_err(JournalError::from)?;
        if let Some(NamespaceState::Pending {
            cause:
                cause @ (PendingCause::Cycle { .. }
                | PendingCause::Drift { .. }
                | PendingCause::BaselineUnavailable { .. }),
        }) = current.namespace_state(selection.namespace)
        {
            return Err(NativeProducerError::Dependency(cause.clone()).into());
        }
        if let Some(hold) = current.retention_hold(selection.namespace) {
            return Err(NativeProducerError::HeldAboveRetentionBound {
                namespace: selection.namespace,
                bound: hold.limit,
                limit: hold.limit_value,
                measure: hold.measure,
            }
            .into());
        }
        let ControlFlow::Continue(witness) = scheduling_witness(current, selection, budget)? else {
            return Ok(ControlFlow::Break(()));
        };
        budget
            .charge::<(NamespaceId, InputIdentity)>(0)
            .map_err(NativeProducerError::from)?;
        if !attempted.insert((selection.namespace, witness)) {
            return Err(NativeProducerError::RepeatedState {
                namespace: selection.namespace,
                witness,
            }
            .into());
        }
        let ControlFlow::Continue(recipe) = self.native_recipe_in_context(
            selection.request.input,
            &selection.request.additional_entries,
            selection.request.minimum_string_characters,
            budget.context(),
            PassTrigger::Requested,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        check_selected_recipe(selection, &recipe)?;
        Ok(ControlFlow::Continue(
            PreparedSelectedAnalysis::builder()
                .namespace(selection.namespace)
                .witness(witness)
                .recipe(recipe)
                .build(),
        ))
    }

    pub(super) fn invoke_selected<T>(
        &self,
        prepared: &PreparedSelectedAnalysis,
        expected: AnalysisRevision,
        attempted: &mut BTreeSet<(NamespaceId, InputIdentity)>,
        budget: &mut PassBudget<'_>,
        project: impl FnOnce(
            PreparedNativeAnalysis<'_>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), T>, OperationError>,
    ) -> Result<ControlFlow<(), (QualifiedAnalysisResult, T)>, OperationError> {
        let ControlFlow::Continue((result, projected)) =
            self.recompute_selection(prepared, expected, budget, project)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if matches!(
            result.publication,
            precision_journal::PublicationOutcome::Stale { .. }
        ) {
            attempted.remove(&(prepared.namespace, prepared.witness));
        }
        Ok(ControlFlow::Continue((result, projected)))
    }
}
