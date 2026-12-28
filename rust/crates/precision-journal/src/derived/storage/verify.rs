//! Common immutable-role integrity entrances.

use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceAdmission;
#[cfg(feature = "test-support")]
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_store::StoreRead;

#[cfg(feature = "test-support")]
use super::CatalogRoot;
use super::NamespaceUnverified;
use crate::JournalError;
use crate::derived::FamilyTables;

/// Verifies complete catalogue integrity under the shared namespace census.
///
/// # Errors
/// Original root, source, index, resource, checkpoint or backend refusal.
#[cfg(feature = "test-support")]
pub(crate) fn verify_catalog(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), CatalogRoot>, JournalError> {
    let memory = ScopedMemory::new(bounds);
    let verified = super::catalog_validation::verify_catalogue(
        reader,
        &memory,
        &|| Ok(()),
        &mut false,
        |root| root,
        |_, _, _grant| Ok(ControlFlow::Continue(())),
    )?;
    Ok(verified.map_continue(super::catalog_root::ReservedCatalogRoot::into_inner))
}

/// Validates both retained production roles with the common namespace census.
///
/// # Errors
/// Original source, index, resource or backend refusal.
pub(crate) fn verify_namespace_source<A>(
    reader: &impl StoreRead,
    tables: &FamilyTables,
    namespace: NamespaceId,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<NamespaceUnverified>>, JournalError>
where
    A: ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
{
    let ControlFlow::Continue(assessment) = super::editions::NamespaceRead::builder()
        .namespace(&namespace)
        .tables(tables)
        .memory(memory)
        .build()
        .assess_with_checkpoint(reader, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    match assessment.visit(&mut |outcome| Ok(std::ops::ControlFlow::Break(outcome)))? {
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        ControlFlow::Continue(ControlFlow::Break(outcome)) => {
            Ok(ControlFlow::Continue(Some(outcome)))
        }
        ControlFlow::Continue(ControlFlow::Continue(())) => Ok(ControlFlow::Continue(None)),
    }
}

#[cfg(test)]
mod tests;
