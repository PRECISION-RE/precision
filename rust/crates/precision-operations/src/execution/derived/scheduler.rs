use super::super::Operations;
use super::prepared_selected_analysis::PreparedSelectedAnalysis;
use crate::{
    InvocationObservation, InvocationState, NativeProducerError, OperationError,
    PreparedNativeAnalysis, ProjectedRecomputeBatch, RecomputeFailure, RecomputeProgress,
    RecomputeResult,
};
use precision_claims::{NamespaceId, SelectedAnalysis};
use precision_journal::{AnalysisRevision, NamespaceState};
use precision_pass_host::PassBudget;
use precision_store::Store;
use precision_version_control::VersionControl;
use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::sync::Arc;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Stable selected reconstruction with per-item outcomes and preserved global stops.
    /// A nested source stop returns `ControlFlow::Break` without a batch.
    ///
    /// # Errors
    /// Global snapshot, deadline or cumulative admission failure retains completed outcomes.
    pub fn recompute_selected(
        &self,
    ) -> Result<ControlFlow<(), Vec<RecomputeResult>>, RecomputeFailure> {
        match self
            .recompute_selected_with(
                |_| Ok(()),
                |_, _, _, _, _| Ok(()),
                |_, _, _| Ok(ControlFlow::Continue(())),
                |batch, _, _| batch.outcomes,
            )
            .map_err(|cause| {
                RecomputeFailure::builder()
                    .completed(Vec::new())
                    .cause(Box::new(cause).into())
                    .build()
            })? {
            ControlFlow::Continue(outcomes) => outcomes.map(ControlFlow::Continue),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }

    /// Selected reconstruction with shared-budget projection before each publication.
    /// A nested source stop returns `ControlFlow::Break` without completing the batch.
    ///
    /// Completion receives every original outcome and successful projection, even after a global stop.
    /// Completion borrows the original trusted resource owner after the coordinator lock is released.
    /// Initialization precedes preparation; item admission receives any actual preparation refusal before observation.
    /// Item and projection callbacks borrow every original completed outcome and successful projection.
    ///
    /// # Errors
    /// A prior projection protocol failure retains its original cause.
    pub fn recompute_selected_with<T, U>(
        &self,
        initialize: impl FnOnce(&mut PassBudget<'_>) -> Result<(), OperationError>,
        admit_item: impl FnMut(
            &SelectedAnalysis,
            AnalysisRevision,
            Option<&OperationError>,
            RecomputeProgress<'_, T>,
            &mut PassBudget<'_>,
        ) -> Result<(), OperationError>,
        project: impl FnMut(
            PreparedNativeAnalysis<'_>,
            RecomputeProgress<'_, T>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), T>, OperationError>,
        complete: impl FnOnce(
            ProjectedRecomputeBatch<T>,
            &mut PassBudget<'_>,
            &precision_resource_bounds::ResourceRunOwner,
        ) -> U,
    ) -> Result<ControlFlow<(), U>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (owner, context) = self.retention_scope();
        self.recompute_selected_in(&owner, &context, initialize, admit_item, project, complete)
    }

    fn recompute_selected_in<T, U>(
        &self,
        owner: &precision_resource_bounds::ResourceRunOwner,
        context: &precision_pass_host::PassContext,
        initialize: impl FnOnce(&mut PassBudget<'_>) -> Result<(), OperationError>,
        mut admit_item: impl FnMut(
            &SelectedAnalysis,
            AnalysisRevision,
            Option<&OperationError>,
            RecomputeProgress<'_, T>,
            &mut PassBudget<'_>,
        ) -> Result<(), OperationError>,
        mut project: impl FnMut(
            PreparedNativeAnalysis<'_>,
            RecomputeProgress<'_, T>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), T>, OperationError>,
        complete: impl FnOnce(
            ProjectedRecomputeBatch<T>,
            &mut PassBudget<'_>,
            &precision_resource_bounds::ResourceRunOwner,
        ) -> U,
    ) -> Result<ControlFlow<(), U>, OperationError> {
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let coordination_turn = Self::lock(&self.selected_coordination);
        let mut budget = PassBudget::new(context);
        let mut completed = Vec::new();
        let mut projections = Vec::new();
        let initialized = initialize(&mut budget);
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let result = initialized
            .and_then(|()| {
                self.coordinate_selected(
                    &mut completed,
                    &mut projections,
                    &mut budget,
                    &mut admit_item,
                    &mut project,
                )
            })
            .and_then(|flow| {
                if flow.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let checked = budget.checkpoint();
                if super::super::projection_entry::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                checked.map_err(NativeProducerError::from)?;
                owner
                    .validate_publication()
                    .map_err(precision_pass_host::PassStop::from)
                    .map_err(NativeProducerError::from)?;
                Ok(ControlFlow::Continue(()))
            });
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let outcomes = match result {
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Ok(ControlFlow::Continue(())) => Ok(completed),
            Err(cause) => Err(RecomputeFailure::builder()
                .completed(completed)
                .cause(Box::new(cause).into())
                .build()),
        };
        drop(coordination_turn);
        let completion = complete(
            ProjectedRecomputeBatch::builder()
                .outcomes(outcomes)
                .projections(projections)
                .build(),
            &mut budget,
            owner,
        );
        if super::super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(completion))
    }

    /// Whether the call was cancelled, in which case the observation of `namespace` is as `previous` again.
    fn withdrawn_if_cancelled(
        &self,
        namespace: NamespaceId,
        previous: Option<&InvocationObservation>,
    ) -> bool {
        let cancelled =
            precision_pass_host::Cancellation::current().is_some_and(|call| call.stopped());
        if cancelled {
            Self::lock(&self.invocations).withdraw(namespace, previous.cloned());
        }
        cancelled
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one scheduling pass keeps its states and their transitions in one body"
    )]
    fn coordinate_selected<T>(
        &self,
        completed: &mut Vec<RecomputeResult>,
        projections: &mut Vec<T>,
        budget: &mut PassBudget<'_>,
        admit_item: &mut impl FnMut(
            &SelectedAnalysis,
            AnalysisRevision,
            Option<&OperationError>,
            RecomputeProgress<'_, T>,
            &mut PassBudget<'_>,
        ) -> Result<(), OperationError>,
        project: &mut impl FnMut(
            PreparedNativeAnalysis<'_>,
            RecomputeProgress<'_, T>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), T>, OperationError>,
    ) -> Result<ControlFlow<()>, OperationError> {
        let mut attempted = BTreeSet::new();
        let mut refused = BTreeSet::new();
        loop {
            let ControlFlow::Continue(current) = self.project.journal().arbitration_snapshot()?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if current
                .manifest()
                .selected_analysis()
                .iter()
                .all(|selection| {
                    refused.contains(&selection.namespace)
                        || current
                            .namespace_state(selection.namespace)
                            .is_some_and(|state| *state == NamespaceState::Current)
                })
            {
                return Ok(ControlFlow::Continue(()));
            }
            let checked = budget.checkpoint();
            if super::super::projection_entry::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            checked.map_err(NativeProducerError::from)?;
            let ControlFlow::Continue(order) = current.analysis_order(budget)? else {
                return Ok(ControlFlow::Break(()));
            };
            let next = order.iter().find_map(|namespace| {
                if refused.contains(namespace)
                    || current
                        .namespace_state(*namespace)
                        .is_some_and(|state| *state == NamespaceState::Current)
                {
                    return None;
                }
                current
                    .manifest()
                    .selected_analysis()
                    .iter()
                    .find(|selection| selection.namespace == *namespace)
            });
            let Some(selection) = next else {
                return Ok(ControlFlow::Continue(()));
            };
            budget
                .charge::<RecomputeResult>(0)
                .map_err(NativeProducerError::from)?;
            budget
                .charge::<InvocationObservation>(0)
                .map_err(NativeProducerError::from)?;
            let revision = current.revision();
            PreparedSelectedAnalysis::reserve(budget)?;
            let preparation = self.prepare_selected(&current, selection, &mut attempted, budget);
            if super::super::projection_entry::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let prepared = match preparation {
                Ok(ControlFlow::Continue(prepared)) => Ok(prepared),
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(cause) => Err(cause),
            };
            let preparation_refused = prepared.is_err();
            let previous = Self::lock(&self.invocations)
                .lookup(&selection.namespace)
                .cloned();
            RecomputeProgress::<T>::reserve(budget).map_err(NativeProducerError::from)?;
            let admitted = admit_item(
                selection,
                revision,
                prepared.as_ref().err(),
                RecomputeProgress::new(completed, projections),
                budget,
            );
            if super::super::projection_entry::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            admitted?;
            let outcome = match prepared {
                Ok(prepared) => {
                    let invocation = self.invoke_selected(
                        &prepared,
                        revision,
                        &mut attempted,
                        budget,
                        &mut |prepared: PreparedNativeAnalysis<'_>, budget: &mut PassBudget<'_>| {
                            RecomputeProgress::<T>::reserve(&mut *budget)
                                .map_err(NativeProducerError::from)?;
                            let projected = project(
                                prepared,
                                RecomputeProgress::new(completed, projections),
                                budget,
                            );
                            if super::super::projection_entry::projection_entry()?.is_break() {
                                return Ok(ControlFlow::Break(()));
                            }
                            projected
                        },
                    );
                    if self.withdrawn_if_cancelled(selection.namespace, previous.as_ref())
                        || super::super::projection_entry::projection_entry()?.is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                    match invocation {
                        Ok(ControlFlow::Continue((result, projected))) => {
                            projections.push(projected);
                            Ok(result)
                        }
                        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                        Err(cause) => Err(Arc::new(cause)),
                    }
                }
                Err(cause) => Err(Arc::new(cause)),
            };
            // A cancelled batch changed nothing: it stops here, and records no refusal for the item it left.
            if self.withdrawn_if_cancelled(selection.namespace, previous.as_ref()) {
                return Ok(ControlFlow::Break(()));
            }
            let observed = match &outcome {
                Ok(result) => result.read_revision,
                Err(_) => Self::lock(&self.invocations).refusal_revision(
                    &selection.namespace,
                    revision,
                    preparation_refused,
                ),
            };
            let state = match &outcome {
                Ok(result) => InvocationState::Completed {
                    outcome: result.publication.clone(),
                },
                Err(cause) => InvocationState::Refused {
                    cause: Arc::clone(cause),
                },
            };
            let failed = outcome.is_err();

            completed.push(
                RecomputeResult::builder()
                    .observed_revision(observed)
                    .namespace(selection.namespace)
                    .outcome(outcome)
                    .build(),
            );
            let recorded = self.record_invocation(
                InvocationObservation::builder()
                    .namespace(selection.namespace)
                    .revision(observed)
                    .state(state)
                    .build(),
            );
            if self.withdrawn_if_cancelled(selection.namespace, previous.as_ref()) {
                return Ok(ControlFlow::Break(()));
            }
            recorded?;
            if failed {
                budget
                    .charge::<NamespaceId>(0)
                    .map_err(NativeProducerError::from)?;
                refused.insert(selection.namespace);
            }
        }
    }
}

impl<S: Store, V: VersionControl> super::super::RequestScope<S, V> {
    /// Recomputes selected analysis under this request's original authority.
    ///
    /// # Errors
    /// Original projection, admission, resource or deadline refusal.
    pub fn recompute_selected_with<T, U>(
        &self,
        initialize: impl FnOnce(&mut PassBudget<'_>) -> Result<(), OperationError>,
        admit_item: impl FnMut(
            &SelectedAnalysis,
            AnalysisRevision,
            Option<&OperationError>,
            RecomputeProgress<'_, T>,
            &mut PassBudget<'_>,
        ) -> Result<(), OperationError>,
        project: impl FnMut(
            PreparedNativeAnalysis<'_>,
            RecomputeProgress<'_, T>,
            &mut PassBudget<'_>,
        ) -> Result<ControlFlow<(), T>, OperationError>,
        complete: impl FnOnce(
            ProjectedRecomputeBatch<T>,
            &mut PassBudget<'_>,
            &precision_resource_bounds::ResourceRunOwner,
        ) -> U,
    ) -> Result<ControlFlow<(), U>, OperationError> {
        self.operations.recompute_selected_in(
            self.root.owner(),
            &self.context,
            initialize,
            admit_item,
            project,
            complete,
        )
    }
}
