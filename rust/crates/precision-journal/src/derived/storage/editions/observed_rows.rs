use std::ops::{Bound, ControlFlow};

use precision_claims::{Claim, NamespaceId, NativeQualification};
use precision_project_format::decode_record;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::StoreRead;

use super::item_key::{EditionItemKey, EditionItemKeyBytes};
use super::resolve::{ResolvedProductionFacts, read_production_facts};
use crate::derived::FamilyTables;
use crate::derived::storage::catalog_view::CensusedObservedItems;
use crate::derived::storage::stored_row::row_failure;
use crate::derived::storage::{NamespaceHeader, RowKind};
use crate::{DerivedError, JournalError, NamespaceSource};

/// Complete validated observed payload, retaining its fixed source facts in the caller's account.
pub(in crate::derived::storage) struct ObservedRows<
    'tables,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    source: ResolvedProductionFacts<'memory, 'resources, A>,
    tables: &'tables FamilyTables,
    memory: &'memory ScopedMemory<'resources, A>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'tables, 'memory, 'resources, A> ObservedRows<'tables, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Validates the observed role, producing evidence and complete original item/index partition.
    pub(in crate::derived::storage) fn read(
        reader: &(impl StoreRead + ?Sized),
        tables: &'tables FamilyTables,
        namespace: NamespaceId,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        Self::read_in(reader, tables, namespace, memory, checkpoint, false)
    }

    /// Opens item parts already validated under the same catalogue view and admission.
    pub(in crate::derived::storage) fn read_from_census(
        items: CensusedObservedItems<'tables, 'memory, 'resources, impl StoreRead, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        let (reader, tables, namespace, memory) = items.into_parts();
        Self::read_in(reader, tables, namespace, memory, checkpoint, true)
    }

    fn read_in(
        reader: &(impl StoreRead + ?Sized),
        tables: &'tables FamilyTables,
        namespace: NamespaceId,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
        items_censused: bool,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = memory
            .reserve((size_of::<Self>() - size_of::<ResolvedProductionFacts<'_, '_, A>>()) as u64)
            .map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue(source) =
            read_production_facts(reader, tables, namespace, NamespaceSource::Observed, memory)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let source = source.ok_or(DerivedError::RouteWithoutHeader { namespace })?;
        source.verify_namespace_keys(reader, tables)?;
        if items_censused {
            if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        } else {
            let ControlFlow::Continue(verified) = source.verify_items(reader, checkpoint)? else {
                return Ok(ControlFlow::Break(()));
            };
            if let Some(outcome) = verified.unverified {
                return Err(DerivedError::NamespaceUnverified { outcome }.into());
            }
        }
        Ok(ControlFlow::Continue(Self {
            source,
            tables,
            memory,
            _reservation: reservation,
        }))
    }

    /// Materializes only the actual observed claims, without copying stored row buffers.
    pub(in crate::derived::storage) fn claims(
        &self,
        reader: &(impl StoreRead + ?Sized),
    ) -> Result<Vec<Claim>, JournalError> {
        // TODO: Retain all owned result allocations through complete caller consumption.
        let mut claims = Vec::new();
        self.visit_kind(reader, RowKind::Claim, |key, bytes, _| {
            let claim: Claim = decode_record(bytes).map_err(DerivedError::from)?;
            if claim.id().digest().as_slice() != key.suffix() {
                return Err(DerivedError::RowKeyMismatch {
                    namespace: self.source.location.namespace,
                }
                .into());
            }
            #[cfg(feature = "test-support")]
            crate::item_materialization_probe::record(
                &self.source.location.key(),
                RowKind::Claim.tag(),
                key.suffix(),
            );
            claims.push(claim);
            Ok(())
        })?;
        Ok(claims)
    }

    /// Materializes one observed ordinal kind in exact contiguous order.
    pub(in crate::derived::storage) fn ordinals<T>(
        &self,
        reader: &(impl StoreRead + ?Sized),
        kind: RowKind,
    ) -> Result<Vec<T>, JournalError>
    where
        T: serde::Serialize + serde::de::DeserializeOwned,
    {
        // TODO: Retain all owned result allocations through complete caller consumption.
        let mut values = Vec::new();
        self.visit_ordinals_with_key(reader, kind, |key, value| {
            #[cfg(feature = "test-support")]
            crate::item_materialization_probe::record(
                &self.source.location.key(),
                kind.tag(),
                key.suffix(),
            );
            #[cfg(not(feature = "test-support"))]
            let _ = key;
            values.push(value);
            Ok(())
        })?;
        Ok(values)
    }

    /// Consumes original ordinal rows while source and workspace reservations remain live.
    pub(in crate::derived::storage) fn visit_ordinals<T>(
        &self,
        reader: &(impl StoreRead + ?Sized),
        kind: RowKind,
        mut visit: impl FnMut(T) -> Result<(), JournalError>,
    ) -> Result<(), JournalError>
    where
        T: serde::Serialize + serde::de::DeserializeOwned,
    {
        self.visit_ordinals_with_key(reader, kind, |_, value| visit(value))
    }

    fn visit_ordinals_with_key<T>(
        &self,
        reader: &(impl StoreRead + ?Sized),
        kind: RowKind,
        mut visit: impl FnMut(&EditionItemKey<'_>, T) -> Result<(), JournalError>,
    ) -> Result<(), JournalError>
    where
        T: serde::Serialize + serde::de::DeserializeOwned,
    {
        self.visit_kind(reader, kind, |key, bytes, ordinal| {
            key.require_ordinal(ordinal).map_err(row_failure)?;
            visit(key, decode_record(bytes).map_err(DerivedError::from)?)
        })
    }

    /// Actual observed native qualification, with all four ordinal partitions sharing one source validation.
    pub(in crate::derived::storage) fn qualification(
        &self,
        reader: &(impl StoreRead + ?Sized),
        header: &NamespaceHeader,
    ) -> Result<Option<NativeQualification>, JournalError> {
        let Some(mapping) = header.mapping else {
            return Ok(None);
        };
        Ok(Some(NativeQualification {
            mapping,
            references: self.ordinals(reader, RowKind::Reference)?,
            return_reads: self.ordinals(reader, RowKind::ReturnRead)?,
            return_queries: self.ordinals(reader, RowKind::ReturnQuery)?,
            refusals: self.ordinals(reader, RowKind::Refusal)?,
        }))
    }

    fn visit_kind(
        &self,
        reader: &(impl StoreRead + ?Sized),
        kind: RowKind,
        mut visit: impl FnMut(&EditionItemKey<'_>, &[u8], u64) -> Result<(), JournalError>,
    ) -> Result<(), JournalError> {
        let _frame = self
            .memory
            .reserve(
                (size_of::<EditionItemKeyBytes>()
                    + size_of::<EditionItemKey<'_>>()
                    + size_of::<u64>()
                    + size_of::<Option<JournalError>>()
                    + size_of_val(&visit)) as u64,
            )
            .map_err(Into::<DerivedError>::into)?;
        let suffix = [0; super::super::keys::NAMESPACE_KEY_LEN];
        let start = EditionItemKeyBytes::new(
            self.source.location,
            kind,
            suffix.split_at(kind.item_width()).0,
        )
        .map_err(row_failure)?;
        let mut seen = 0;
        let mut failure = None;
        reader.visit_range(
            self.tables.items()?,
            Bound::Included(start.kind_prefix()),
            Bound::Unbounded,
            &mut |key, bytes| {
                if !key.starts_with(start.kind_prefix()) {
                    return ControlFlow::Break(());
                }
                let consumed = (|| {
                    let key =
                        EditionItemKey::read(key, self.source.location).map_err(row_failure)?;
                    if key.kind() != kind {
                        return Err(DerivedError::RowKeyMismatch {
                            namespace: self.source.location.namespace,
                        }
                        .into());
                    }
                    visit(&key, bytes, seen)?;
                    seen = crate::derived::accounting::add(seen, 1)?;
                    Ok(())
                })();
                match consumed {
                    Ok(()) => ControlFlow::Continue(()),
                    Err(cause) => {
                        failure = Some(cause);
                        ControlFlow::Break(())
                    }
                }
            },
        )?;
        if let Some(cause) = failure {
            return Err(cause);
        }
        let mut counts = self.source.measures.measures().counts;
        if seen != *counts.counter_mut(kind) {
            return Err(DerivedError::IncompleteNamespace {
                namespace: self.source.location.namespace,
            }
            .into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
