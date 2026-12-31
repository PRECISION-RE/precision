use super::Operations;
use crate::cache::StaticAnalysisResult;
use crate::error::OperationError;
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_journal::{
    AcceptedNativeAnalysis, NativeExecutionRequest, NativeRunError, PreparedAnalysis,
};
use precision_pass_host::PassBudget;
use precision_static_analysis::StaticAnalysis;
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;

#[cfg(test)]
mod admission_tests;

impl<S: Store, V: VersionControl> Operations<S, V> {
    pub(crate) fn native_providers(&self) -> precision_journal::NativeProviders<'_> {
        precision_journal::NativeProviders::builder()
            .decoder(self.parts.primary_decoder())
            .maybe_metadata(self.parts.msvc_metadata())
            .maybe_artifact(self.parts.native_analysis_artifact())
            .build()
    }

    /// Recovers function candidates without accepting them as project claims.
    /// A nested source stop returns `ControlFlow::Break` without a report.
    ///
    /// # Errors
    ///
    /// Returns loading, journal snapshot, resource admission or pass execution failures.
    pub fn analyze_static(
        &self,
        input: InputIdentity,
        additional_entries: &[VirtualAddress],
        minimum_string_characters: u32,
    ) -> Result<ControlFlow<(), StaticAnalysis>, OperationError> {
        self.analyze_static_cached(input, additional_entries, minimum_string_characters)
            .map(|flow| flow.map_continue(StaticAnalysisResult::into_report))
    }

    /// Recovers a native snapshot report with observable persisted reuse and publication.
    /// A nested source stop returns `ControlFlow::Break` without a report.
    ///
    /// Publication follows successful host acceptance and creates no canonical project assertions.
    ///
    /// # Errors
    ///
    /// Loading, snapshot, hosted preparation, journal admission or uncertain publication failures.
    pub fn analyze_static_cached(
        &self,
        input: InputIdentity,
        additional_entries: &[VirtualAddress],
        minimum_string_characters: u32,
    ) -> Result<ControlFlow<(), StaticAnalysisResult>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if self.refuse_blocked_pending_writes()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(loaded) = self.image(input)? else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(snapshot) = self.project.journal().arbitration_snapshot()? else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue((accepted, ())) = self.execute_native_with(
            crate::native::NativeExecutionInput::builder()
                .loaded(&loaded)
                .snapshot(&snapshot)
                .additional_entries(additional_entries)
                .minimum_string_characters(minimum_string_characters)
                .build(),
            None,
            |_, _| Ok(ControlFlow::Continue(())),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if precision_pass_host::commit_call_change().is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // A publication needs every recorded entry in the tree.
        self.project.write_pending()?;
        let ControlFlow::Continue(published) = self
            .project
            .journal()
            .publish_accepted_native_analysis(accepted)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(
            StaticAnalysisResult::builder()
                .report(published.report)
                .cache(published.cache)
                .maybe_stored(published.stored)
                .retained_bytes(published.retained_bytes)
                .build(),
        ))
    }

    pub(super) fn execute_native_with<'a, T>(
        &'a self,
        input: crate::native::NativeExecutionInput<'a>,
        budget: Option<&mut PassBudget<'_>>,
        project: impl FnOnce(
            &PreparedAnalysis,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), T>, OperationError>,
    ) -> Result<ControlFlow<(), (AcceptedNativeAnalysis<'a>, T)>, OperationError> {
        let hosted = input
            .loaded
            .hosted()
            .ok_or(crate::NativeProducerError::UnacceptedInput)?;
        let context = match budget {
            Some(budget) => budget.context().clone(),
            None => self.retention_scope().1,
        };
        let request = NativeExecutionRequest::builder()
            .loaded(hosted)
            .snapshot(input.snapshot)
            .providers(self.native_providers())
            .additional_entries(input.additional_entries)
            .minimum_string_characters(input.minimum_string_characters)
            .maybe_capability(input.capability)
            .build();
        self.project
            .journal()
            .run_native_analysis_with(&self.host, &context, &self.bounds, request, project)
            .map_err(Self::native_run_failure)
    }

    /// The operation failure of a hosted native run or stored report read.
    pub(crate) fn native_run_failure(error: NativeRunError) -> OperationError {
        match error {
            NativeRunError::Identity(cause) => cause.into(),
            NativeRunError::Pass(cause) => cause.into(),
        }
    }

    /// Decoder contributing instruction semantics to analysis.
    pub fn primary_decoder_name(&self) -> &str {
        self.parts.primary_decoder().name()
    }
}
