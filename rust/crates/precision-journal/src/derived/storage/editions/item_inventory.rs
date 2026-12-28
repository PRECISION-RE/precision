use std::{cell::Cell, ops::ControlFlow};

use precision_binary_model::InputIdentity;
use precision_project_format::{SourceDocument, StoredObjectModel};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::{StoreError, StoreRead, TableName, VisitOutcome};

use super::error::SourceResolutionError;
use super::location::{EDITION_KEY_BYTES, EditionLocation};
use super::production::NamespaceProduction;
use crate::derived::storage::emission::{hash_passive_stored_bytes, passive_hash_workspace};
use crate::derived::storage::kind_counts::KindCounts;
use crate::derived::storage::namespace_measures::{NamespaceMeasures, ProductionField};
use crate::derived::storage::stored_row::{replay_source_failure, row_failure};
use crate::{DerivedError, JournalError};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InventoryState {
    Available,
    PreparationRefused,
    FieldRefused,
    RetentionRefused,
}

pub(super) fn can_replay_inventory(
    reader: &(impl StoreRead + ?Sized),
    memory: &ScopedMemory<'_, impl ResourceAdmission + ?Sized>,
) -> bool {
    let admission = memory.admission();
    admission.live_memory_admission_is_passive()
        && (admission.local_source_checkpoint_is_inert()
            || reader.has_stable_read_view() && reader.snapshot_values().is_some())
}

/// Inventory supplied either by a caller's materialized result or an immutable row.
pub(super) enum RecordedItemMeasures<
    'view,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    Reader: StoreRead + ?Sized,
> {
    Materialized(&'view NamespaceMeasures),
    Verified(&'view mut VerifiedItemInventory<'view, 'memory, 'resources, A, Reader>),
}

impl<A, Reader: StoreRead + ?Sized> RecordedItemMeasures<'_, '_, '_, A, Reader>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    #[expect(
        clippy::expect_used,
        reason = "the digest is released only after its single comparison"
    )]
    pub(super) fn digest(&self) -> &InputIdentity {
        match self {
            Self::Materialized(measures) => &measures.content_digest,
            Self::Verified(inventory) => inventory
                .digest
                .as_ref()
                .expect("item digest has not been compared"),
        }
    }

    pub(super) fn finish_digest(&mut self) {
        if let Self::Verified(inventory) = self {
            debug_assert!(inventory.digest.is_some());
            inventory.digest = None;
            let released = inventory
                .reservation
                .shrink(size_of::<InputIdentity>() as u64);
            debug_assert!(released);
        }
    }

    pub(super) fn counts_match(
        &mut self,
        walked: &KindCounts,
    ) -> Result<ControlFlow<(), Option<bool>>, JournalError> {
        match self {
            Self::Materialized(measures) => {
                Ok(ControlFlow::Continue(Some(&measures.counts == walked)))
            }
            Self::Verified(inventory) => inventory.counts_match(walked),
        }
    }

    pub(super) fn evidence_matches_mapping(
        &mut self,
    ) -> Result<ControlFlow<(), Option<bool>>, JournalError> {
        match self {
            Self::Materialized(measures) => Ok(ControlFlow::Continue(Some(
                measures.evidence_present == measures.mapping_present,
            ))),
            Self::Verified(inventory) => inventory.evidence_matches_mapping(),
        }
    }

    pub(super) fn bytes(&mut self) -> Result<ControlFlow<(), Option<u64>>, JournalError> {
        match self {
            Self::Materialized(measures) => Ok(ControlFlow::Continue(Some(measures.bytes))),
            Self::Verified(inventory) => inventory.amount(ProductionField::Bytes),
        }
    }

    pub(super) fn memory(&mut self) -> Result<ControlFlow<(), Option<u64>>, JournalError> {
        match self {
            Self::Materialized(measures) => Ok(ControlFlow::Continue(Some(measures.memory))),
            Self::Verified(inventory) => inventory.amount(ProductionField::Memory),
        }
    }
}

/// Reopens inventory fields from the exact production authenticated by its original key.
pub(super) struct VerifiedItemInventory<
    'view,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    Reader: StoreRead + ?Sized,
> {
    reader: &'view Reader,
    table: TableName<'view>,
    key: &'view [u8; EDITION_KEY_BYTES],
    digest: Option<InputIdentity>,
    memory: &'memory ScopedMemory<'resources, A>,
    refused: &'view Cell<InventoryState>,
    retain_refusal: &'view mut dyn FnMut(JournalError) -> Result<ControlFlow<()>, JournalError>,
    reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'view, 'memory, 'resources, A, Reader>
    VerifiedItemInventory<'view, 'memory, 'resources, A, Reader>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
{
    pub(super) fn of_verified_source(
        reader: &'view Reader,
        table: TableName<'view>,
        key: &'view [u8; EDITION_KEY_BYTES],
        (digest, reservation): (InputIdentity, MemoryReservation<'memory, 'resources, A>),
        memory: &'memory ScopedMemory<'resources, A>,
        refused: &'view Cell<InventoryState>,
        retain_refusal: &'view mut dyn FnMut(JournalError) -> Result<ControlFlow<()>, JournalError>,
    ) -> Self {
        Self {
            reader,
            table,
            key,
            digest: Some(digest),
            memory,
            refused,
            retain_refusal,
            reservation,
        }
    }

    fn counts_match(
        &mut self,
        walked: &KindCounts,
    ) -> Result<ControlFlow<(), Option<bool>>, JournalError> {
        type Counter = fn(&KindCounts) -> u64;
        static COUNTERS: [Counter; 6] = [
            |counts| counts.claims,
            |counts| counts.reads,
            |counts| counts.references,
            |counts| counts.refusals,
            |counts| counts.return_queries,
            |counts| counts.return_reads,
        ];
        let names = <KindCounts as StoredObjectModel<6>>::MEMBERS.iter();
        let counting = size_of::<(&str, Counter)>() + unsigned_workspace::<2>();
        self.read(counting, move |fields| {
            for (&name, count) in names.zip(&COUNTERS) {
                let ControlFlow::Continue(expected) =
                    fields.unsigned(&[ProductionField::Counts.name(), name])?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if expected != count(walked) {
                    return Ok(ControlFlow::Continue(false));
                }
            }
            Ok(ControlFlow::Continue(true))
        })
    }

    pub(super) fn evidence_matches_mapping(
        &mut self,
    ) -> Result<ControlFlow<(), Option<bool>>, JournalError> {
        self.read(size_of::<[&str; 1]>() + size_of::<bool>(), |fields| {
            let ControlFlow::Continue(mapping) = fields.present(ProductionField::Mapping)? else {
                return Ok(ControlFlow::Break(()));
            };
            Ok(fields
                .present(ProductionField::Evidence)?
                .map_continue(|evidence| evidence == mapping))
        })
    }

    pub(super) fn amount(
        &mut self,
        field: ProductionField,
    ) -> Result<ControlFlow<(), Option<u64>>, JournalError> {
        self.read(unsigned_workspace::<1>(), |fields| {
            fields.unsigned(&[field.name()])
        })
    }

    fn read<T>(
        &mut self,
        working: usize,
        project: impl FnOnce(
            &InventoryFields<'_, '_, '_, A>,
        ) -> Result<ControlFlow<(), T>, DerivedError>,
    ) -> Result<ControlFlow<(), Option<T>>, JournalError> {
        if self.refused.get() != InventoryState::Available {
            return Ok(ControlFlow::Continue(None));
        }
        match self.read_source(working, project) {
            Ok(result) => Ok(result.map_continue(Some)),
            Err(error) => {
                self.refused.set(InventoryState::FieldRefused);
                // A scoped inventory refusal leaves the item and index checks
                // active. A hard source error still leaves immediately.
                let retained = (self.retain_refusal)(error);
                if retained.is_err() {
                    self.refused.set(InventoryState::RetentionRefused);
                }
                Ok(retained?.map_continue(|()| None))
            }
        }
    }

    fn read_source<T>(
        &self,
        working: usize,
        project: impl FnOnce(
            &InventoryFields<'_, '_, '_, A>,
        ) -> Result<ControlFlow<(), T>, DerivedError>,
    ) -> Result<ControlFlow<(), T>, JournalError> {
        let mut project = Some(project);
        let destination = size_of::<Option<Result<ControlFlow<(), T>, DerivedError>>>();
        let reading = size_of::<InventoryFields<'_, '_, '_, A>>()
            + size_of::<Result<ControlFlow<(), T>, DerivedError>>()
            + working;
        let snapshot = self
            .reader
            .has_stable_read_view()
            .then(|| self.reader.snapshot_values())
            .flatten();
        let backend = if snapshot.is_some() {
            size_of::<Result<(), StoreError>>()
        } else {
            size_of::<Result<VisitOutcome, StoreError>>()
        };
        let delivery = destination + backend;
        let pending_backend = if snapshot.is_some() { 0 } else { backend };
        // A generic reader can substitute rows between visits. Reuse the
        // current reply for the original key check and complete byte proof.
        let verifying = if snapshot.is_some() {
            0
        } else {
            let hashing = passive_hash_workspace() + size_of::<&MemoryReservation<'_, '_, A>>();
            let comparing =
                size_of::<(InputIdentity, &[u8; 32])>() + size_of::<Result<(), DerivedError>>();
            let key = size_of::<Result<EditionLocation, super::location::EditionKeyError>>();
            hashing.max(comparing).max(key) + size_of::<Option<&[u8]>>()
        };
        let temporary = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<&Self>(),
                size_of_val(&snapshot),
                size_of_val(&project),
                delivery.max(reading.max(verifying) + pending_backend),
            ],
        )
        .map_err(DerivedError::from)?;
        let frame = self.memory.reserve(temporary);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = frame.map_err(Into::<DerivedError>::into)?;
        let mut result = None;
        let mut receive = |actual: Option<&[u8]>, bytes: &[u8]| {
            let Some(project) = project.take() else {
                result = Some(Err(DerivedError::UnreportedSourceInspection));
                return ControlFlow::Break(());
            };
            let opened = (|| {
                if let Some(key) = actual
                    && self.verify_original_row(key, bytes, &frame)?.is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                let document =
                    SourceDocument::parse(bytes, self.memory).map_err(replay_source_failure)?;
                project(&InventoryFields { bytes, document })
            })();
            let flow = if matches!(&opened, Ok(ControlFlow::Continue(_))) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            };
            result = Some(opened);
            flow
        };
        let missing = if let Some(snapshot) = snapshot {
            // The snapshot capability completes backend selection first.
            snapshot.visit_value(self.table, self.key, &mut |bytes| {
                let _ = receive(None, bytes);
            })?;
            false
        } else {
            let visited = self.reader.visit(self.table, self.key, &mut |key, bytes| {
                receive(Some(key), bytes)
            });
            match &result {
                None => matches!(visited?, VisitOutcome::Absent | VisitOutcome::Exhausted),
                Some(Ok(ControlFlow::Continue(_))) => {
                    visited?;
                    false
                }
                Some(_) => false,
            }
        };
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        match result {
            Some(projected) => projected.map_err(JournalError::from),
            None if missing => {
                let location = EditionLocation::from_key(self.key).map_err(row_failure)?;
                Err(row_failure(SourceResolutionError::MissingProduction { location }).into())
            }
            None => Err(DerivedError::UnreportedSourceInspection.into()),
        }
    }

    fn verify_original_row(
        &self,
        actual: &[u8],
        bytes: &[u8],
        frame: &MemoryReservation<'_, '_, A>,
    ) -> Result<ControlFlow<()>, DerivedError> {
        if actual != self.key {
            let location = EditionLocation::from_key(self.key).map_err(row_failure)?;
            return Err(row_failure(SourceResolutionError::ProductionKey {
                location,
            }));
        }
        let ControlFlow::Continue(identity) = hash_passive_stored_bytes(bytes, frame)? else {
            return Ok(ControlFlow::Break(()));
        };
        let actual = identity.ok_or(DerivedError::UnreportedSourceInspection)?;
        let (_, expected) = EditionLocation::key_digests(self.key).map_err(row_failure)?;
        NamespaceProduction::require_identity_digest(actual, expected)?;
        Ok(ControlFlow::Continue(()))
    }
}

fn unsigned_workspace<const N: usize>() -> usize {
    size_of::<[&str; N]>()
        + size_of::<Result<&str, std::str::Utf8Error>>()
            .max(size_of::<Result<u64, std::num::ParseIntError>>())
}

struct InventoryFields<'source, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    bytes: &'source [u8],
    document: SourceDocument<'source, 'memory, 'resources, A>,
}

impl<A> InventoryFields<'_, '_, '_, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    fn field(&self, path: &[&str]) -> Result<ControlFlow<(), &[u8]>, DerivedError> {
        let ControlFlow::Continue(span) = self
            .document
            .object_member_span(path)
            .map_err(replay_source_failure)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        span.and_then(|span| self.bytes.get(span))
            .map(ControlFlow::Continue)
            .ok_or(DerivedError::UnreportedSourceInspection)
    }

    fn unsigned(&self, path: &[&str]) -> Result<ControlFlow<(), u64>, DerivedError> {
        let ControlFlow::Continue(bytes) = self.field(path)? else {
            return Ok(ControlFlow::Break(()));
        };
        // The model proved the canonical numeric spelling before the walk.
        let text =
            std::str::from_utf8(bytes).map_err(|_| DerivedError::UnreportedSourceInspection)?;
        text.parse()
            .map(ControlFlow::Continue)
            .map_err(|_| DerivedError::UnreportedSourceInspection)
    }

    fn present(&self, field: ProductionField) -> Result<ControlFlow<(), bool>, DerivedError> {
        Ok(self
            .field(&[field.name()])?
            .map_continue(|bytes| bytes != b"null"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use precision_store::{
        EntryVisitor, KeyValue, SnapshotKeySource, SnapshotValues, TableInspection,
        TableMetadataVisitor,
    };
    use std::ops::Bound;

    #[derive(Default)]
    struct InventoryReader<'row> {
        lookups: Cell<usize>,
        row: Option<(&'row [u8], &'row [u8])>,
        borrowed: bool,
    }

    impl SnapshotValues for InventoryReader<'_> {
        fn visit_value_with_key(
            &self,
            _: TableName<'_>,
            _: &mut SnapshotKeySource<'_>,
            _: &mut dyn FnMut(&[u8]),
        ) -> Result<(), StoreError> {
            self.lookups.set(self.lookups.get() + 1);
            Err(StoreError::Busy)
        }
    }

    impl StoreRead for InventoryReader<'_> {
        fn has_stable_read_view(&self) -> bool {
            !self.borrowed
        }

        fn snapshot_values(&self) -> Option<&dyn SnapshotValues> {
            (!self.borrowed).then_some(self)
        }

        fn visit(
            &self,
            _: TableName<'_>,
            _: &[u8],
            visitor: &mut EntryVisitor<'_>,
        ) -> Result<VisitOutcome, StoreError> {
            self.lookups.set(self.lookups.get() + 1);
            let Some((key, bytes)) = self.row else {
                return Ok(VisitOutcome::Absent);
            };
            Ok(if visitor(key, bytes).is_break() {
                VisitOutcome::Stopped
            } else {
                VisitOutcome::Exhausted
            })
        }

        fn visit_table_metadata(
            &self,
            _: &mut TableMetadataVisitor<'_>,
        ) -> Result<VisitOutcome, StoreError> {
            Err(StoreError::Busy)
        }

        fn visit_range(
            &self,
            _: TableName<'_>,
            _: Bound<&[u8]>,
            _: Bound<&[u8]>,
            _: &mut EntryVisitor<'_>,
        ) -> Result<VisitOutcome, StoreError> {
            Err(StoreError::Busy)
        }

        fn visit_last(
            &self,
            _: TableName<'_>,
            _: &mut EntryVisitor<'_>,
        ) -> Result<VisitOutcome, StoreError> {
            Err(StoreError::Busy)
        }

        fn get(&self, _: TableName<'_>, _: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
            Err(StoreError::Busy)
        }

        fn scan_from(
            &self,
            _: TableName<'_>,
            _: &[u8],
            _: usize,
        ) -> Result<Vec<KeyValue>, StoreError> {
            Err(StoreError::Busy)
        }

        fn scan_range(
            &self,
            _: TableName<'_>,
            _: &[u8],
            _: &[u8],
            _: usize,
        ) -> Result<Vec<KeyValue>, StoreError> {
            Err(StoreError::Busy)
        }

        fn last(&self, _: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
            Err(StoreError::Busy)
        }

        fn inspect_table(&self, _: TableName<'_>) -> Result<TableInspection, StoreError> {
            Err(StoreError::Busy)
        }
    }

    #[test]
    fn borrowed_inventory_proves_the_original_key_and_bytes_again() {
        let original = br#"{"bytes":91}"#.as_slice();
        let changed = br#"{"bytes":92}"#.as_slice();
        let original_digest = InputIdentity::of_content(original);
        let mut key = [0; EDITION_KEY_BYTES];
        key.last_chunk_mut::<32>()
            .unwrap()
            .copy_from_slice(original_digest.digest());
        let mut wrong_key = key;
        wrong_key[0] = 1;
        let table = precision_store::table_name!("namespace-inventory");
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for (row, valid) in [
            (Some((key.as_slice(), original)), true),
            (Some((wrong_key.as_slice(), original)), false),
            (Some((key.as_slice(), changed)), false),
            (None, false),
        ] {
            let reader = InventoryReader {
                row,
                borrowed: true,
                ..InventoryReader::default()
            };
            let state = Cell::new(InventoryState::Available);
            let mut propagate = Err;
            let mut inventory = VerifiedItemInventory::of_verified_source(
                &reader,
                table,
                &key,
                (original_digest, memory.reserve(0).unwrap()),
                &memory,
                &state,
                &mut propagate,
            );
            let amount = inventory.amount(ProductionField::Bytes);
            if valid {
                assert!(matches!(amount, Ok(ControlFlow::Continue(Some(91)))));
            } else if row.is_none() {
                let Err(JournalError::Derived(DerivedError::StoredRow(cause))) = amount else {
                    panic!("expected a missing production: {amount:?}");
                };
                assert!(matches!(cause.downcast_ref::<SourceResolutionError>(),
                    Some(SourceResolutionError::MissingProduction { location })
                        if *location == EditionLocation::from_key(&key).unwrap()));
            } else {
                assert!(matches!(
                    amount,
                    Err(JournalError::Derived(DerivedError::StoredRow(_)))
                ));
            }
            assert_eq!(reader.lookups.get(), 1);
            assert_eq!(memory.retained_bytes(), 32);
        }
        drop(sibling);
    }

    #[test]
    fn exact_inventory_lookup_preserves_backend_and_admission_refusals() {
        let view = InventoryReader::default();
        let refused = Cell::new(InventoryState::Available);
        let key = [0; EDITION_KEY_BYTES];
        let digest = InputIdentity::of_content(b"production inventory");
        let table = precision_store::table_name!("namespace-inventory");
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut propagate = |cause| Err(cause);
        let mut inventory = VerifiedItemInventory::of_verified_source(
            &view,
            table,
            &key,
            (digest, memory.reserve(0).unwrap()),
            &memory,
            &refused,
            &mut propagate,
        );

        assert!(matches!(
            inventory.amount(ProductionField::Bytes),
            Err(JournalError::Store(StoreError::Busy))
        ));
        assert!(refused.replace(InventoryState::Available) == InventoryState::RetentionRefused);
        assert_eq!(view.lookups.get(), 1);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);

        let limited = ResourceBounds::builder().pass_memory_bytes(32).build();
        let memory = ScopedMemory::new(&limited);
        let sibling = memory.reserve(32).unwrap();
        let mut inventory = VerifiedItemInventory::of_verified_source(
            &view,
            table,
            &key,
            (digest, memory.reserve(0).unwrap()),
            &memory,
            &refused,
            &mut propagate,
        );
        assert!(matches!(
            inventory.amount(ProductionField::Bytes),
            Err(JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 32,
                    ..
                }
            )))
        ));
        assert!(refused.get() == InventoryState::RetentionRefused);
        assert_eq!(view.lookups.get(), 1);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_scoped_inventory_refusal_does_not_retry_later_inventory_fields() {
        let view = InventoryReader::default();
        let state = Cell::new(InventoryState::Available);
        let key = [0; EDITION_KEY_BYTES];
        let digest = InputIdentity::of_content(b"scoped production inventory");
        let table = precision_store::table_name!("namespace-inventory");
        let limited = ResourceBounds::builder().pass_memory_bytes(32).build();
        let memory = ScopedMemory::new(&limited);
        let sibling = memory.reserve(32).unwrap();
        let retained = Cell::new(0);
        let mut retain = |cause| {
            assert!(matches!(
                cause,
                JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 32,
                    ..
                }))
            ));
            retained.set(retained.get() + 1);
            Ok(ControlFlow::Continue(()))
        };
        let mut inventory = VerifiedItemInventory::of_verified_source(
            &view,
            table,
            &key,
            (digest, memory.reserve(0).unwrap()),
            &memory,
            &state,
            &mut retain,
        );
        assert!(matches!(
            inventory.amount(ProductionField::Bytes),
            Ok(ControlFlow::Continue(None))
        ));
        drop(sibling);
        assert!(matches!(
            inventory.amount(ProductionField::Memory),
            Ok(ControlFlow::Continue(None))
        ));
        assert_eq!(retained.get(), 1);
        assert_eq!(view.lookups.get(), 0);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
