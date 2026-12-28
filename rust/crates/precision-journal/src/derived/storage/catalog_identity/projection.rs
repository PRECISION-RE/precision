//! The revision of the committed reader precedes all consumer-specific storage.

use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_claims::{NamespaceId, SelectedAnalysisSet};
use precision_resource_bounds::{ResourceAdmission, ScopedMemory};
use precision_store::StoreRead;

use super::super::{
    ActiveFamilies, CatalogRoot, FamilyTables, NamespaceUnverified, ScopedFences,
    visit_routed_namespaces_until,
};
use super::{
    CensusBudget, CensusCatalogRoot, CensusCharges, CensusView, OutcomeProgress, SoleMetadata,
    census_identity_with_plan,
};
use crate::derived::IsolationBuffer;
use crate::{DerivedError, JournalError};

/// Routes of the original census, excluding only the namespaces whose metadata could not be verified.
pub(crate) struct CatalogProjection<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    pub(crate) root: CensusCatalogRoot<'memory, 'resources, A>,
    pub(crate) view: InputIdentity,
    sole: Option<SoleMetadata>,
    reader: &'memory dyn StoreRead,
    memory: &'memory ScopedMemory<'resources, A>,
    held: IsolationBuffer<'memory, 'resources, A, NamespaceId>,
}

impl<A> CatalogProjection<'_, '_, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(super) fn into_identity(
        self,
    ) -> Result<ControlFlow<(), CensusView<CatalogRoot>>, JournalError> {
        drop(self.held);
        Ok(self
            .root
            .into_inner()?
            .map_continue(|root| (root, self.view, self.sole)))
    }

    /// A page cannot retain more positions than this census made visible.
    pub(crate) fn page_capacity(&self, requested: usize) -> usize {
        let visible = self.root.namespace_count() - self.held.entries.len() as u64;
        requested.min(usize::try_from(visible).unwrap_or(usize::MAX))
    }
}

impl<A, C: CensusCharges<A>> CatalogProjection<'_, '_, CensusBudget<'_, '_, A, C>>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Replays routes without repeating either the header assessment or the item verification.
    pub(crate) fn visit(
        &self,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        mut visit: impl FnMut(NamespaceId, &FamilyTables) -> OutcomeProgress,
    ) -> OutcomeProgress {
        let families = ActiveFamilies::read(self.reader)?;
        let parent = self.memory.admission().parent();
        let ControlFlow::Continue(visited) =
            ScopedFences::with_read_in(self.reader, parent, checkpoint, |fences| {
                visit_routed_namespaces_until(
                    self.reader,
                    &families,
                    fences,
                    parent,
                    checkpoint,
                    |namespace, tables| {
                        checkpoint()?;
                        if self.held.entries.binary_search(&namespace).is_ok() {
                            return Ok(ControlFlow::Continue(()));
                        }
                        visit(namespace, tables)
                    },
                )
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(actual) = visited else {
            return Ok(ControlFlow::Break(()));
        };
        let expected = self.root.namespace_count();
        if actual != expected {
            return Err(DerivedError::NamespaceCountMismatch { expected, actual }.into());
        }
        Ok(ControlFlow::Continue(()))
    }
}

/// All readers charge the same ordered exclusions. A row refusal alone leaves the metadata visible.
pub(crate) fn catalog_projection<'memory, 'resources, 'parent, 'account, A, C: CensusCharges<A>>(
    reader: &'memory impl StoreRead,
    selected: &SelectedAnalysisSet,
    memory: &'memory ScopedMemory<'resources, CensusBudget<'parent, 'account, A, C>>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut outcome: Option<&mut impl FnMut(NamespaceUnverified) -> OutcomeProgress>,
) -> Result<
    ControlFlow<(), CatalogProjection<'memory, 'resources, CensusBudget<'parent, 'account, A, C>>>,
    JournalError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut held = IsolationBuffer::new(memory);
    let census = census_identity_with_plan(
        reader,
        selected,
        memory,
        checkpoint,
        true,
        &mut outcome,
        &mut |namespace, _, verified| {
            if verified {
                Ok(ControlFlow::Continue(()))
            } else {
                held.push_checked(namespace)
            }
        },
    )
    .map_err(|error| match error {
        JournalError::Derived(DerivedError::CensusAdmission(bound)) => {
            DerivedError::Bound(bound).into()
        }
        other => other,
    })?;
    memory.admission().retain(memory.retained_bytes());
    Ok(census.map_continue(|(root, view, sole)| CatalogProjection {
        root,
        view,
        sole,
        reader,
        memory,
        held,
    }))
}
