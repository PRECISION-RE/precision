use precision_claims::NamespaceId;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceAdmission, RunAttestation};
use precision_store::StoreRead;
use std::ops::ControlFlow;

use super::super::emission::hash_value_checked;
use super::resolve::read_production_facts;
use crate::derived::storage::generation::tables_of;
use crate::{DerivedError, JournalError, NamespaceSource};

/// Exact producing-attestation equality after validating the actual observed source binding.
pub(crate) fn observed_attestation_matches<A>(
    reader: &impl StoreRead,
    namespace: NamespaceId,
    attestation: &RunAttestation,
    admission: &A,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), bool>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    checkpoint()?;
    let memory = ScopedMemory::new(admission);
    let tables = tables_of(reader, namespace)?;
    let ControlFlow::Continue(source) = read_production_facts(
        reader,
        &tables,
        namespace,
        NamespaceSource::Observed,
        &memory,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let source = source.ok_or(DerivedError::RouteWithoutHeader { namespace })?;
    let ControlFlow::Continue(candidate) = hash_value_checked(attestation, &memory, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    checkpoint()?;
    Ok(ControlFlow::Continue(
        source.producing_attestation == Some(candidate),
    ))
}
