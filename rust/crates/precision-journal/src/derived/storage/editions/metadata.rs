use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_project_format::decode_record;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, RunAttestation, ScopedMemory};
use precision_store::StoreRead;

use super::super::namespace_measures::ProductionDigest;
use super::control::NamespaceControl;
use super::identity::EditionIdentity;
use super::location::EditionLocation;
use super::observed_attestation::read_verified_attestation;
use super::production::NamespaceProduction;
use super::resolve::{ConfirmedMetadata, ProductionEnvelope, read_production_facts};
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::derived::{FamilyTables, NamespaceHeader};
use crate::{DerivedError, JournalError, NamespaceSource};

/// Keeps the verified locators required for the stable page's metadata projection.
pub(super) struct HeaderSources<'scope, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    observed: Option<ObservedHeader>,
    confirmed: Option<InputIdentity>,
    held: bool,
    retained: &'scope mut MemoryReservation<'memory, 'resources, A>,
}

struct ObservedHeader {
    edition: EditionIdentity,
    confirmed: ConfirmedMetadata,
    has_producing_attestation: bool,
}

impl<A: ResourceAdmission + ?Sized> HeaderSources<'_, '_, '_, A> {
    // Each active role owns its grant until the slot is cleared.
    const EMPTY_BYTES: u64 =
        (size_of::<Self>() - size_of::<ObservedHeader>() - size_of::<InputIdentity>()) as u64;

    fn take_role_bytes(&mut self) -> u64 {
        let observed = if self.observed.take().is_some() {
            size_of::<ObservedHeader>()
        } else {
            0
        };
        let confirmed = if self.confirmed.take().is_some() {
            size_of::<InputIdentity>()
        } else {
            0
        };
        (observed + confirmed) as u64
    }
}

impl<'scope, 'memory, 'resources, A> HeaderSources<'scope, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(super) fn new(
        retained: &'scope mut MemoryReservation<'memory, 'resources, A>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        let opened = grow_projection_checked(retained, Self::EMPTY_BYTES)?;
        Ok(opened.map_continue(|()| Self {
            observed: None,
            confirmed: None,
            held: false,
            retained,
        }))
    }

    pub(super) fn hold(&mut self) -> Result<ControlFlow<()>, JournalError> {
        self.held = true;
        let bytes = self.take_role_bytes();
        if bytes != 0 {
            let released = self.retained.shrink(bytes);
            debug_assert!(released);
        }
        crate::derived::projection_entry()
    }

    pub(super) fn is_held(&self) -> bool {
        self.held
    }

    pub(super) fn accept<M: ProductionDigest>(
        &mut self,
        role: NamespaceSource,
        source: &ProductionEnvelope<'_, '_, '_, A, M>,
    ) -> Result<ControlFlow<()>, JournalError> {
        if self.held {
            return Ok(ControlFlow::Continue(()));
        }
        match role {
            NamespaceSource::Observed => {
                debug_assert!(self.observed.is_none());
                let bytes = size_of::<ObservedHeader>() as u64;
                if grow_projection_checked(self.retained, bytes)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                self.observed = Some(ObservedHeader {
                    edition: *source.edition(),
                    confirmed: source.confirmed_metadata(),
                    has_producing_attestation: source.has_producing_attestation(),
                });
            }
            NamespaceSource::Confirmed if self.observed.is_some() => {
                debug_assert!(self.confirmed.is_none());
                if grow_projection_checked(self.retained, size_of::<InputIdentity>() as u64)?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                self.confirmed = Some(source.content_digest());
            }
            NamespaceSource::Confirmed => {}
        }
        Ok(ControlFlow::Continue(()))
    }

    pub(super) fn materialize(
        &self,
        reader: &(impl StoreRead + ?Sized),
        tables: &FamilyTables,
        namespace: &NamespaceId,
    ) -> Result<ControlFlow<(), (NamespaceHeader, Option<RunAttestation>)>, JournalError> {
        let observed = self
            .observed
            .as_ref()
            .ok_or(DerivedError::MissingNamespace {
                namespace: *namespace,
            })?;
        let confirmed_content_digest = match &observed.confirmed {
            ConfirmedMetadata::Proved(digest) => *digest,
            ConfirmedMetadata::ReadSeparately => Some(
                self.confirmed
                    .ok_or(DerivedError::UnreportedSourceInspection)?,
            ),
        };
        let target = (namespace, &observed.edition);
        let header =
            materialize_namespace_metadata(reader, tables, target, confirmed_content_digest)?;
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let attestation = observed
            .has_producing_attestation
            .then(|| read_verified_attestation(reader, tables, target))
            .transpose()?;
        Ok(ControlFlow::Continue((header, attestation)))
    }
}

impl<A: ResourceAdmission + ?Sized> Drop for HeaderSources<'_, '_, '_, A> {
    fn drop(&mut self) {
        let bytes = Self::EMPTY_BYTES + self.take_role_bytes();
        let released = self.retained.shrink(bytes);
        debug_assert!(released);
    }
}

/// Materializes actual observed metadata and logical state without copying stored record values.
pub(in crate::derived::storage) fn read_namespace_metadata<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: NamespaceId,
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<(), NamespaceHeader>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let ControlFlow::Continue(observed) =
        read_production_facts(reader, tables, namespace, NamespaceSource::Observed, memory)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let observed = observed
        .ok_or(DerivedError::MissingNamespace { namespace })?
        .into_metadata_source(reader.has_stable_read_view());
    let confirmed_content_digest = match observed.confirmed {
        ConfirmedMetadata::Proved(digest) => digest,
        ConfirmedMetadata::ReadSeparately => {
            let ControlFlow::Continue(confirmed) = read_production_facts(
                reader,
                tables,
                namespace,
                NamespaceSource::Confirmed,
                memory,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            confirmed.map(|source| source.measures.content_digest())
        }
    };
    materialize_namespace_metadata(
        reader,
        tables,
        (&observed.location.namespace, &observed.location.edition),
        confirmed_content_digest,
    )
    .map(ControlFlow::Continue)
}

fn materialize_namespace_metadata(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, edition): (&NamespaceId, &EditionIdentity),
    confirmed_content_digest: Option<InputIdentity>,
) -> Result<NamespaceHeader, JournalError> {
    let production = read_production_record(reader, tables, (namespace, edition))?;
    let control = read_control_record(reader, tables, namespace)?;
    Ok(header_from_records(
        production,
        control,
        confirmed_content_digest,
    ))
}

/// Verified header with its producing attestation, absent when nothing was accepted.
pub(super) type AttestedHeader = (NamespaceHeader, Option<RunAttestation>);

/// Materializes the absent or shared confirmed role verified on this snapshot.
///
/// A distinct confirmed edition goes through the original admitted header reader.
pub(in crate::derived::storage) fn read_censused_header(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &NamespaceId,
) -> Result<ControlFlow<(), Option<AttestedHeader>>, JournalError> {
    debug_assert!(reader.has_stable_read_view());
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let control = read_control_record(reader, tables, namespace)?;
    let observed = control.observed;
    if control.confirmed.is_some_and(|edition| edition != observed) {
        return Ok(crate::derived::projection_entry()?.map_continue(|()| None));
    }
    let production = read_production_record(reader, tables, (namespace, &observed))?;
    let confirmed = control.confirmed.map(|_| production.content_digest);
    let attested = production.producing_attestation.is_some();
    let header = header_from_records(production, control, confirmed);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let attestation = attested
        .then(|| read_verified_attestation(reader, tables, (namespace, &observed)))
        .transpose()?;
    Ok(ControlFlow::Continue(Some((header, attestation))))
}

fn read_production_record(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, edition): (&NamespaceId, &EditionIdentity),
) -> Result<NamespaceProduction, JournalError> {
    let mut production = None;
    reader.visit(
        tables.namespaces()?,
        &EditionLocation::key_for(namespace, edition),
        &mut |key, bytes| {
            production = Some(
                EditionLocation::require_key_for(namespace, edition, key)
                    .map_err(super::super::stored_row::row_failure)
                    .and_then(|()| decode_record(bytes).map_err(Into::<DerivedError>::into)),
            );
            ControlFlow::Continue(())
        },
    )?;
    Ok(production.ok_or(DerivedError::MissingNamespace {
        namespace: *namespace,
    })??)
}

fn read_control_record(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &NamespaceId,
) -> Result<NamespaceControl, JournalError> {
    let mut control = None;
    let control_key = namespace.identity_ref().digest();
    reader.visit(tables.namespaces()?, control_key, &mut |key, bytes| {
        control = Some(if key == control_key {
            decode_record::<NamespaceControl>(bytes).map_err(DerivedError::from)
        } else {
            Err(super::super::stored_row::row_failure(
                super::error::ControlReadError::Key {
                    namespace: *namespace,
                },
            ))
        });
        ControlFlow::Continue(())
    })?;
    Ok(control.ok_or(DerivedError::MissingNamespace {
        namespace: *namespace,
    })??)
}

fn header_from_records(
    production: NamespaceProduction,
    control: NamespaceControl,
    confirmed_content_digest: Option<InputIdentity>,
) -> NamespaceHeader {
    // TODO: Retain original-account grants for every owned metadata field through complete caller consumption.
    NamespaceHeader {
        recipe: production.recipe,
        state: control.state,
        read_revision: production.read_revision,
        mapping: production.mapping,
        evidence: production.evidence,
        bytes: production.bytes,
        memory: production.memory,
        counts: production.counts,
        content_digest: production.content_digest,
        confirmed_content_digest,
    }
}

#[cfg(test)]
mod tests {
    use precision_resource_bounds::ResourceBounds;

    use super::*;

    #[test]
    fn header_staging_lends_back_the_original_route_debit() {
        let route_bytes = 32;
        let added = size_of::<HeaderSources<'_, '_, '_, ResourceBounds>>()
            - size_of::<ObservedHeader>()
            - size_of::<InputIdentity>();
        let limit = route_bytes + added as u64;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let mut route = memory.reserve(route_bytes).unwrap();
        let ControlFlow::Continue(mut sources) = HeaderSources::new(&mut route).unwrap() else {
            panic!("header source staging stopped");
        };
        assert_eq!(sources.retained.retained_bytes(), limit);
        assert_eq!(memory.retained_bytes(), limit);
        assert!(sources.hold().unwrap().is_continue());
        drop(sources);
        assert_eq!(route.retained_bytes(), route_bytes);
        assert_eq!(memory.retained_bytes(), route_bytes);
        drop(route);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
