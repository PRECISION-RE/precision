#[cfg(feature = "test-support")]
use std::collections::BTreeMap;

use precision_claims::NamespaceId;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBounds, RunAttestation};
use precision_store::StoreRead;
use std::ops::ControlFlow;

#[cfg(feature = "test-support")]
use super::{DerivedAttestationError, DerivedCatalog};
use super::{DerivedRecipe, tables_of};
use crate::JournalError;

/// Observed producing capacities after the common reverse immutable-source census.
///
/// # Errors
/// Original source ownership, attestation, resource, route or backend refusal.
#[cfg(feature = "test-support")]
pub(crate) fn read_attestations(
    reader: &impl StoreRead,
    catalog: &DerivedCatalog,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), BTreeMap<NamespaceId, RunAttestation>>, JournalError> {
    let memory = ScopedMemory::new(bounds);
    let families = super::storage::ActiveFamilies::read(reader)?;
    let ControlFlow::Continue(fences) =
        super::storage::ScopedFences::read(reader, &memory, &|| Ok(()))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let mut outcomes = super::IsolationBuffer::new(&memory);
    if super::storage::verify_attestation_rows(
        reader,
        &families,
        &fences.view(),
        &memory,
        &|| Ok(()),
        |outcome| outcomes.push_checked(outcome),
    )?
    .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    drop(fences);
    let mut attestations = BTreeMap::new();
    for (namespace, held) in &catalog.namespaces {
        if outcomes
            .entries
            .iter()
            .any(|outcome| outcome.namespace == *namespace)
        {
            continue;
        }
        let tables = tables_of(reader, *namespace)?;
        let ControlFlow::Continue(attestation) =
            super::storage::read_observed_attestation(reader, &tables, *namespace, &memory)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        match attestation {
            Some(attestation) => {
                attestations.insert(*namespace, attestation);
            }
            None if held.read_revision().is_some() => {
                return Err(super::DerivedError::from(DerivedAttestationError::Missing {
                    namespace: *namespace,
                })
                .into());
            }
            None => {}
        }
    }
    Ok(ControlFlow::Continue(attestations))
}

/// First consumed resource also declared as part of the recipe identity.
pub(crate) fn attestation_identity_overlap(
    recipe: &DerivedRecipe,
    attestation: &RunAttestation,
) -> Option<ResourceBound> {
    attestation.iter().find_map(|(bound, _)| {
        recipe
            .bounds
            .iter()
            .any(|(identity, _)| identity == bound)
            .then_some(bound)
    })
}

/// Producing capacities of the actual observed immutable source in its routed family.
pub(crate) fn read_attestation_of(
    reader: &impl StoreRead,
    namespace: NamespaceId,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), Option<RunAttestation>>, JournalError> {
    let tables = tables_of(reader, namespace)?;
    let memory = ScopedMemory::new(bounds);
    super::storage::read_observed_attestation(reader, &tables, namespace, &memory)
}
