use super::super::Operations;
use crate::native::{
    NativeExecutionInput, NativeProducerError, PreparedNativeAnalysis, QualifiedAnalysisResult,
};
use crate::{OperationError, StaticAnalysisResult};
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_journal::{AnalysisRevision, DerivedRecipe, JournalError};
use precision_pass_host::{PassBudget, PassTrigger};
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Host-accepted complete native scope without implicit user selection.
    /// A nested source stop returns `ControlFlow::Break` without a result.
    ///
    /// # Errors
    /// Actual recipe provenance, loading, host, admission or atomic publication refusal.
    pub fn produce_native(
        &self,
        input: InputIdentity,
        additional_entries: &[VirtualAddress],
        minimum_string_characters: u32,
    ) -> Result<ControlFlow<(), QualifiedAnalysisResult>, OperationError> {
        self.produce_native_with(
            input,
            additional_entries,
            minimum_string_characters,
            |_, _| Ok(ControlFlow::Continue(())),
        )
        .map(|flow| flow.map_continue(|(result, ())| result))
    }

    /// Native production with caller projection admitted before publication.
    /// A nested source stop returns `ControlFlow::Break` without a result.
    ///
    /// Projection shares execution accounting, host containment and deadline acceptance.
    ///
    /// # Errors
    /// Recipe, loading, host, projection admission or atomic publication refusal.
    #[tracing::instrument(level = "info", skip_all, err)]
    pub fn produce_native_with<T>(
        &self,
        input: InputIdentity,
        additional_entries: &[VirtualAddress],
        minimum_string_characters: u32,
        project: impl FnOnce(
            PreparedNativeAnalysis<'_>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), T>, OperationError>,
    ) -> Result<ControlFlow<(), (QualifiedAnalysisResult, T)>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        tracing::debug!(phase = "retention scope", "native production phase entered");
        let (owner, context) = self.retention_scope();
        tracing::debug!(
            phase = "retention scope",
            "native production phase completed"
        );
        let mut budget = PassBudget::new(&context);
        let ControlFlow::Continue(recipe) = self.native_recipe_in_context(
            input,
            additional_entries,
            minimum_string_characters,
            &context,
            PassTrigger::Requested,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(result) =
            self.execute_recipe_projected(&recipe, None, Some(&mut budget), project)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        owner
            .validate_publication()
            .map_err(precision_pass_host::PassStop::from)
            .map_err(NativeProducerError::from)?;
        Ok(ControlFlow::Continue(result))
    }

    #[tracing::instrument(level = "info", skip_all, err)]
    pub(super) fn execute_recipe_projected<T>(
        &self,
        recipe: &DerivedRecipe,
        expected: Option<AnalysisRevision>,
        mut budget: Option<&mut PassBudget<'_>>,
        project: impl FnOnce(
            PreparedNativeAnalysis<'_>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), T>, OperationError>,
    ) -> Result<ControlFlow<(), (QualifiedAnalysisResult, T)>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if self
            .validate_native_recipe(recipe, budget.as_deref().map(PassBudget::context))?
            .is_break()
            || self.refuse_blocked_pending_writes()?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let journal = self.project.journal();
        let capability = journal.register_native_producer(recipe.clone())?;
        let ControlFlow::Continue(loaded) = self.image(recipe.request.input)? else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue((snapshot, namespace_id)) =
            self.production_snapshot(recipe, expected)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let read_revision = snapshot.revision();
        tracing::debug!(phase = "native producer", "native production phase entered");
        let ControlFlow::Continue((accepted, projected)) = self.execute_native_with(
            NativeExecutionInput::builder()
                .loaded(&loaded)
                .snapshot(&snapshot)
                .additional_entries(&recipe.request.additional_entries)
                .minimum_string_characters(recipe.request.minimum_string_characters)
                .capability(&capability)
                .build(),
            budget.as_deref_mut(),
            |prepared, budget| {
                if !prepared.is_qualified() {
                    return Err(NativeProducerError::MissingPreparation.into());
                }
                budget
                    .charge::<QualifiedAnalysisResult>(0)
                    .map_err(NativeProducerError::from)?;
                project(
                    PreparedNativeAnalysis::builder()
                        .input(recipe.request.input)
                        .namespace(namespace_id)
                        .read_revision(read_revision)
                        .report(prepared.report())
                        .cache(prepared.cache())
                        .build(),
                    budget,
                )
            },
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        tracing::debug!(
            phase = "native producer",
            "native production phase completed"
        );
        if let Some(budget) = budget.as_deref() {
            let checked = budget.checkpoint();
            if super::super::projection_entry::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            checked.map_err(NativeProducerError::from)?;
            Self::validate_publication(budget)?;
        }
        if precision_pass_host::commit_call_change().is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // A publication needs every recorded entry in the tree.
        self.project.write_pending()?;
        tracing::debug!(
            phase = "candidate publication",
            "native production phase entered"
        );
        let ControlFlow::Continue(published) =
            journal.publish_accepted_native_analysis(accepted)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        tracing::debug!(
            phase = "candidate publication",
            "native production phase completed"
        );
        let publication = published
            .namespace
            .ok_or(NativeProducerError::MissingPreparation)?;
        Ok(ControlFlow::Continue((
            QualifiedAnalysisResult::builder()
                .input(recipe.request.input)
                .namespace(namespace_id)
                .read_revision(read_revision)
                .analysis(
                    StaticAnalysisResult::builder()
                        .report(published.report)
                        .cache(published.cache)
                        .build(),
                )
                .publication(publication)
                .build(),
            projected,
        )))
    }

    fn validate_publication(budget: &PassBudget<'_>) -> Result<(), NativeProducerError> {
        budget
            .context()
            .resources()
            .validate_publication()
            .map_err(precision_pass_host::PassStop::from)
            .map_err(NativeProducerError::from)
    }

    /// Checks the publication namespace and expected revision against the same snapshot.
    fn production_snapshot(
        &self,
        recipe: &DerivedRecipe,
        expected: Option<AnalysisRevision>,
    ) -> Result<
        ControlFlow<
            (),
            (
                precision_journal::ArbitrationSnapshot,
                precision_claims::NamespaceId,
            ),
        >,
        OperationError,
    > {
        tracing::debug!(
            phase = "arbitration snapshot",
            "native production phase entered"
        );
        let ControlFlow::Continue(snapshot) = self.project.journal().arbitration_snapshot()? else {
            return Ok(ControlFlow::Break(()));
        };
        tracing::debug!(
            phase = "arbitration snapshot",
            "native production phase completed"
        );
        let read_revision = snapshot.revision();
        let namespace_id = recipe.namespace().map_err(JournalError::from)?;
        snapshot
            .require_namespace_metadata(namespace_id)
            .map_err(JournalError::from)?;
        if let Some(expected) = expected
            && expected != read_revision
        {
            return Err(JournalError::from(
                precision_journal::AnalysisRevisionConflict::builder()
                    .expected(expected)
                    .actual(read_revision)
                    .build(),
            )
            .into());
        }
        Ok(ControlFlow::Continue((snapshot, namespace_id)))
    }
}
