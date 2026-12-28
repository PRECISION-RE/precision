use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBounds, RunAttestation};
use precision_store::StoreRead;

use super::identity::EditionIdentity;
use super::location::EditionLocation;
use super::resolve::read_production_facts;
use crate::derived::{DerivedAttestationError, FamilyTables};
use crate::{DerivedError, JournalError, NamespaceSource};

/// Producing capacities of the actual observed source, absent before an accepted execution.
pub(crate) fn read_observed_attestation(
    reader: &impl StoreRead,
    tables: &FamilyTables,
    namespace: NamespaceId,
    memory: &ScopedMemory<'_, ResourceBounds>,
) -> Result<ControlFlow<(), Option<RunAttestation>>, JournalError> {
    let ControlFlow::Continue(source) =
        read_production_facts(reader, tables, namespace, NamespaceSource::Observed, memory)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let source = source.ok_or(DerivedError::RouteWithoutHeader { namespace })?;
    if source.producing_attestation.is_none() {
        return Ok(ControlFlow::Continue(None));
    }
    read_verified_attestation(
        reader,
        tables,
        (&source.location.namespace, &source.location.edition),
    )
    .map(|attestation| ControlFlow::Continue(Some(attestation)))
}

/// Materializes the producing capacities of an edition whose binding is already verified.
pub(super) fn read_verified_attestation(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, edition): (&NamespaceId, &EditionIdentity),
) -> Result<RunAttestation, JournalError> {
    // TODO: Retain owned producing-capacity allocations through complete caller consumption.
    let mut attestation = None;
    let visited = reader.visit(
        tables.attestations()?,
        &EditionLocation::key_for(namespace, edition),
        &mut |key, bytes| {
            attestation = Some(
                EditionLocation::require_key_for(namespace, edition, key)
                    .map_err(super::super::stored_row::row_failure)
                    .and_then(|()| {
                        serde_json::from_slice(bytes).map_err(|source| {
                            DerivedError::from(DerivedAttestationError::Decoding {
                                namespace: *namespace,
                                source,
                            })
                        })
                    }),
            );
            ControlFlow::Continue(())
        },
    );
    let attestation = match attestation {
        Some(Err(source)) => return Err(source.into()),
        Some(Ok(attestation)) => attestation,
        None => {
            visited?;
            return Err(DerivedError::from(DerivedAttestationError::Missing {
                namespace: *namespace,
            })
            .into());
        }
    };
    visited?;
    Ok(attestation)
}
