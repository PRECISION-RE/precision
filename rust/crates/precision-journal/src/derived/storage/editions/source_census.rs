use std::ops::{Bound, ControlFlow};

use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::StoreRead;

use super::control::NamespaceControl;
use super::identity::EditionIdentity;
use super::location::EditionLocation;
use super::ownership::read_owned_production;
use super::resolve::read_production_facts;
use super::source_key::ReservedSourceKey;
use crate::derived::accounting::add;
use crate::derived::storage::cursor::namespace_of_key;
use crate::derived::storage::keys::NAMESPACE_KEY_LEN;
use crate::derived::storage::prepared_range::next_prepared;
use crate::derived::storage::stored_row::row_failure;
use crate::derived::{DerivedError, FamilyTables};
use crate::{JournalError, NamespaceSource};

/// Physical partition whose logical and immutable source ownership is being validated.
#[derive(Debug, Clone, Copy)]
pub(super) enum SourcePartition {
    Namespaces,
    Attestations,
}

/// Verified physical source-row counts and original key/value bytes with retained result admission.
#[derive(Debug)]
pub(super) struct ReservedSourceCensus<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    pub(super) controls: u64,
    pub(super) productions: u64,
    pub(super) attestations: u64,
    pub(super) bytes: u64,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

#[derive(Clone, Copy)]
enum SourceLinks {
    Control {
        namespace: NamespaceId,
        observed: EditionIdentity,
        confirmed: Option<EditionIdentity>,
    },
    Production(EditionLocation),
}

struct PreparedSource<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    links: SourceLinks,
    key: ReservedSourceKey<'memory, 'resources, A>,
    bytes: u64,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl SourcePartition {
    fn prepare<'memory, 'resources, A>(
        self,
        key: &[u8],
        value: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Result<ControlFlow<(), PreparedSource<'memory, 'resources, A>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let reservation = memory
            .reserve(
                (size_of::<PreparedSource<'_, '_, A>>() - size_of::<ReservedSourceKey<'_, '_, A>>())
                    as u64,
            )
            .map_err(Into::<DerivedError>::into)?;
        let continuation = ReservedSourceKey::new(key, memory)?;
        let links = match self {
            Self::Namespaces if key.len() == NAMESPACE_KEY_LEN => {
                let namespace = namespace_of_key(key)?;
                let ControlFlow::Continue(control) = NamespaceControl::read_source(value, memory)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                SourceLinks::Control {
                    namespace,
                    observed: control.references().observed(),
                    confirmed: control.references().confirmed(),
                }
            }
            _ => SourceLinks::Production(EditionLocation::from_key(key).map_err(row_failure)?),
        };
        Ok(ControlFlow::Continue(PreparedSource {
            links,
            key: continuation,
            bytes: add(key.len() as u64, value.len() as u64)?,
            _reservation: reservation,
        }))
    }
}

/// Validates every logical role and reverse production/attestation source without copying values.
///
/// All source lookups occur after the range guard ends, under the original account and checkpoint.
///
/// # Errors
/// Original key, control, complete producing source, attestation, admission, checkpoint or store refusal.
pub(super) fn verify_source_census<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    partition: SourcePartition,
    memory: &'memory ScopedMemory<'resources, A>,
    mut checkpoint: impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ReservedSourceCensus<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let reservation = memory
        .reserve(size_of::<ReservedSourceCensus<'_, '_, A>>() as u64)
        .map_err(Into::<DerivedError>::into)?;
    let _frame = memory
        .reserve(
            (size_of::<Option<ReservedSourceKey<'_, '_, A>>>()
                + size_of::<Option<PreparedSource<'_, '_, A>>>()) as u64,
        )
        .map_err(Into::<DerivedError>::into)?;
    let table = match partition {
        SourcePartition::Namespaces => tables.namespaces()?,
        SourcePartition::Attestations => tables.attestations()?,
    };
    let mut census = ReservedSourceCensus {
        controls: 0,
        productions: 0,
        attestations: 0,
        bytes: 0,
        _reservation: reservation,
    };
    let mut previous: Option<ReservedSourceKey<'_, '_, A>> = None;
    loop {
        let ControlFlow::Continue(prepared) = next_prepared(
            reader,
            table,
            previous
                .as_ref()
                .map_or(Bound::Unbounded, |key| Bound::Excluded(key.as_slice())),
            memory,
            |key, value| {
                checkpoint()?;
                partition.prepare(key, value, memory)
            },
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(row) = prepared else {
            return Ok(ControlFlow::Continue(census));
        };
        drop(previous.take());
        checkpoint()?;
        match row.links {
            SourceLinks::Control {
                namespace,
                observed,
                confirmed,
            } => {
                if read_production_facts(
                    reader,
                    tables,
                    namespace,
                    NamespaceSource::Observed,
                    memory,
                )?
                .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                if confirmed.is_some_and(|confirmed| confirmed != observed) {
                    checkpoint()?;
                    if read_production_facts(
                        reader,
                        tables,
                        namespace,
                        NamespaceSource::Confirmed,
                        memory,
                    )?
                    .is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                census.controls = add(census.controls, 1)?;
            }
            SourceLinks::Production(location) => {
                if read_owned_production(reader, tables, location, memory)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                match partition {
                    SourcePartition::Namespaces => {
                        census.productions = add(census.productions, 1)?;
                    }
                    SourcePartition::Attestations => {
                        census.attestations = add(census.attestations, 1)?;
                    }
                }
            }
        }
        census.bytes = add(census.bytes, row.bytes)?;
        previous = Some(row.key);
    }
}

#[cfg(test)]
mod tests;
