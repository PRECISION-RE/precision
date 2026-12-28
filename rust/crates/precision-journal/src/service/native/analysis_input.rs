use precision_binary_model::InputIdentity;
use precision_claims::{ResolutionAdmissionError, ScopedResolvedFacts};
use precision_loader::HostedInput;
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::ScopedMemory;
use precision_static_analysis::NoReturnFunctions;
use precision_store::Store;

use super::return_facts::NativeReturnFacts;
use crate::{ArbitrationSnapshot, DerivedError, Journal, JournalError};

/// Native inputs acquired from an issued journal snapshot and an accepted loader invocation.
#[derive(Debug)]
pub(in crate::service) struct NativeAnalysisInput<'a> {
    snapshot: &'a ArbitrationSnapshot,
    loaded: &'a HostedInput,
    return_facts: NativeReturnFacts,
    context: PassContext,
}

impl<'a> NativeAnalysisInput<'a> {
    pub(super) const fn context(&self) -> &PassContext {
        &self.context
    }

    /// Exact arbitration view used to derive these inputs.
    #[must_use]
    pub(in crate::service) const fn snapshot(&self) -> &'a ArbitrationSnapshot {
        self.snapshot
    }

    /// Actual image, mapping and backing from the accepted loader.
    #[must_use]
    pub(in crate::service) const fn loaded(&self) -> &'a HostedInput {
        self.loaded
    }

    /// Witness of the exact addresses supplied to traversal and qualification.
    #[must_use]
    pub(in crate::service) const fn return_witness(&self) -> InputIdentity {
        self.return_facts.witness()
    }

    /// Borrows the same admitted addresses for traversal and qualification.
    ///
    /// # Errors
    ///
    /// Returns the original checkpoint refusal or an address ordering error.
    pub(in crate::service) fn no_return_functions(
        &self,
    ) -> Result<NoReturnFunctions<'_>, PassStop> {
        NoReturnFunctions::from_sorted(self.return_facts.addresses(), &self.context)
    }
}

impl<S: Store> Journal<S> {
    /// Admits actual native inputs from this journal's snapshot under the original pass budget.
    ///
    /// # Errors
    ///
    /// Returns a snapshot origin, scoped resolution, allocation or execution refusal.
    pub(super) fn native_analysis_input<'a, 'memory, 'resources>(
        &self,
        snapshot: &'a ArbitrationSnapshot,
        loaded: &'a HostedInput,
        memory: &'memory ScopedMemory<'resources, PassContext>,
        budget: &mut PassBudget<'_>,
    ) -> Result<
        (
            NativeAnalysisInput<'a>,
            ScopedResolvedFacts<'a, 'memory, 'resources, PassContext>,
        ),
        PassStop,
    > {
        budget.checkpoint()?;
        if !snapshot.belongs_to(self.instance) {
            return Err(PassStop::failed(JournalError::NativeSnapshotMismatch));
        }
        let context = budget.context();
        budget.charge_payload(
            size_of::<NativeAnalysisInput<'_>>() - size_of::<NativeReturnFacts>(),
        )?;
        tracing::debug!("native return witness resolution started");
        let facts = snapshot
            .scoped_resolution(memory, &mut || {
                context
                    .checkpoint()
                    .map_err(DerivedError::from)
                    .map_err(JournalError::from)
            })
            .map_err(|error| match error {
                ResolutionAdmissionError::Stopped(JournalError::Derived(DerivedError::Graph(
                    cause,
                ))) => cause,
                ResolutionAdmissionError::Stopped(JournalError::Derived(DerivedError::Bound(
                    cause,
                ))) => cause.into(),
                ResolutionAdmissionError::Stopped(cause) => PassStop::failed(cause),
                other => PassStop::failed(JournalError::ScopedResolution(Box::new(other))),
            })?;
        tracing::debug!("native return witness collection started");
        let image = loaded.image();
        let return_facts =
            NativeReturnFacts::collect(image.identity(), image.mapping(), &facts, budget)?;
        tracing::debug!("native return witness collection completed");
        Ok((
            NativeAnalysisInput {
                snapshot,
                loaded,
                return_facts,
                context: context.clone(),
            },
            facts,
        ))
    }
}
