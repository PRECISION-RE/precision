use super::super::Operations;
use super::prepared_selected_analysis::PreparedSelectedAnalysis;
use crate::{
    InvocationObservation, InvocationState, NativeProducerError, OperationError,
    PreparedNativeAnalysis, QualifiedAnalysisResult,
};
use precision_journal::AnalysisRevision;
use precision_pass_host::PassBudget;
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;

impl<S: Store, V: VersionControl> Operations<S, V> {
    pub(super) fn recompute_selection<T>(
        &self,
        prepared: &PreparedSelectedAnalysis,
        expected: AnalysisRevision,
        budget: &mut PassBudget<'_>,
        project: impl FnOnce(
            PreparedNativeAnalysis<'_>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), T>, OperationError>,
    ) -> Result<ControlFlow<(), (QualifiedAnalysisResult, T)>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        self.record_invocation(
            InvocationObservation::builder()
                .namespace(prepared.namespace)
                .revision(expected)
                .state(InvocationState::Reconstructing)
                .build(),
        )?;
        self.record_invocation(
            InvocationObservation::builder()
                .namespace(prepared.namespace)
                .revision(expected)
                .state(InvocationState::Invoking)
                .build(),
        )?;
        self.execute_recipe_projected(
            &prepared.recipe,
            Some(expected),
            Some(budget),
            |prepared, budget| {
                if size_of::<T>() != 0 {
                    budget
                        .charge_storage::<T>(0)
                        .map_err(NativeProducerError::from)?;
                }
                project(prepared, budget)
            },
        )
    }
}
