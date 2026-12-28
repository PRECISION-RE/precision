use std::collections::BTreeSet;
use std::ops::ControlFlow;

use super::super::Operations;
use super::recipe_check::check_selected_recipe;
use crate::OperationError;
use crate::constants::{LOAD_PASS_NAME, NATIVE_RECIPE_PASS_NAME, READ_INPUT_PASS_NAME};
use precision_claims::{NamespaceId, SelectedAnalysis};
use precision_journal::{AnalysisRevision, RecipeSource};
use precision_pass_host::{PassIdentity, PassTrigger};
use precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME;
use precision_store::Store;
use precision_version_control::VersionControl;

/// The built-in passes of the execution path of a native namespace.
const NATIVE_EXECUTION_PATH: [&str; 4] = [
    READ_INPUT_PASS_NAME,
    LOAD_PASS_NAME,
    NATIVE_RECIPE_PASS_NAME,
    RECURSIVE_ANALYSIS_PASS_NAME,
];

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Selected current namespaces whose recipe reproduces at open.
    ///
    /// A namespace that fails the check, or whose recipe no longer equals the stored one, is left out and the journal
    /// excludes it until its reconstruction. The check runs under the automatic trigger, so safe mode refuses it.
    /// A disabled pass of the execution path leaves every selected namespace out, since the recipe check does not
    /// run the recursive analysis.
    ///
    /// The set comes with the revision of the snapshot it was validated against, so the journal can refuse to trust it
    /// if the store moved before the exclusion is applied.
    ///
    /// # Errors
    ///
    /// [`OperationError::Journal`] when the arbitration snapshot cannot be read.
    pub(in crate::execution) fn validated_selected_namespaces(
        &self,
        context: &precision_pass_host::PassContext,
    ) -> Result<ControlFlow<(), (BTreeSet<NamespaceId>, AnalysisRevision)>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if self.execution_path_disabled() {
            tracing::warn!(
                "a pass of the native execution path is disabled; selected native output requires reconstruction"
            );
            let ControlFlow::Continue(revision) = self
                .project
                .journal()
                .visit_selected_current_recipes(context, |_, _| {
                    Ok::<_, OperationError>(ControlFlow::Continue(()))
                })?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let revision = revision?;
            context
                .resources()
                .validate_publication()
                .map_err(precision_pass_host::PassStop::from)
                .map_err(precision_journal::DerivedError::from)
                .map_err(precision_journal::JournalError::from)?;
            return Ok(ControlFlow::Continue((BTreeSet::new(), revision)));
        }
        let mut validated = BTreeSet::new();
        let ControlFlow::Continue(revision) = self
            .project
            .journal()
            .visit_selected_current_recipes(context, |selection, stored| {
                let namespace = selection.namespace;
                match self.selected_recipe_reproduces(selection, stored, context) {
                    Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                    Ok(ControlFlow::Continue(true)) => {
                        validated.insert(namespace);
                    }
                    Ok(ControlFlow::Continue(false)) => tracing::warn!(
                        namespace = ?namespace,
                        "selected native output no longer reproduces; reconstruction required"
                    ),
                    Err(
                        error @ (OperationError::Journal(_)
                        | OperationError::Bound(_)
                        | OperationError::ResourceAdmission(_)),
                    ) => return Err(error),
                    Err(error @ OperationError::Pass(_))
                        if matches!(
                            &error,
                            OperationError::Pass(failure) if matches!(
                                failure.kind(),
                                precision_pass_host::PassFailureKind::BudgetExceeded { .. }
                                    | precision_pass_host::PassFailureKind::Stopped(
                                        precision_pass_host::PassStop::DeadlineReached
                                            | precision_pass_host::PassStop::Bound(_)
                                            | precision_pass_host::PassStop::ResourceAdmission(_)
                                    )
                            )
                        ) =>
                    {
                        return Err(error);
                    }
                    Err(error) if context.checkpoint().is_err() => return Err(error),
                    Err(error) => tracing::warn!(
                        namespace = ?namespace,
                        %error,
                        "selected native output could not be validated; reconstruction required"
                    ),
                }
                Ok(ControlFlow::Continue(()))
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let revision = revision?;
        context
            .resources()
            .validate_publication()
            .map_err(precision_pass_host::PassStop::from)
            .map_err(precision_journal::DerivedError::from)
            .map_err(precision_journal::JournalError::from)?;
        Ok(ControlFlow::Continue((validated, revision)))
    }

    /// Whether a pass of the native execution path was disabled by the in-flight survivors of the previous process.
    fn execution_path_disabled(&self) -> bool {
        self.disabled_at_start().iter().any(|disabled| {
            NATIVE_EXECUTION_PATH
                .iter()
                .any(|name| PassIdentity::built_in(name).is_ok_and(|path| path == *disabled))
        })
    }

    /// Whether the recipe the running build produces for the selection equals the stored recipe.
    fn selected_recipe_reproduces(
        &self,
        selection: &SelectedAnalysis,
        stored: &RecipeSource<'_, '_, '_>,
        context: &precision_pass_host::PassContext,
    ) -> Result<ControlFlow<(), bool>, OperationError> {
        let ControlFlow::Continue(recipe) = self.native_recipe_in_context(
            selection.request.input,
            &selection.request.additional_entries,
            selection.request.minimum_string_characters,
            context,
            PassTrigger::Automatic,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        check_selected_recipe(selection, &recipe)?;
        stored.matches(&recipe).map_err(OperationError::from)
    }
}
