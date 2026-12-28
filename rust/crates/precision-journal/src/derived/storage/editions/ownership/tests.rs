use precision_project_format::encode_record;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_store::{Store, StoreRead, StoreWriter};

use super::*;
use crate::derived::storage::editions::identity::EditionIdentity;
use crate::derived::storage::editions::index_partition::{
    IndexPartition, verify_owned_index_partition,
};
use crate::derived::storage::editions::tests::item_fixture::item_fixture;
use crate::derived::tests::support::RecordingAdmission;
use crate::{NamespaceState, PendingCause};

struct ChangingControl<'read> {
    original: &'read precision_store_redb::RedbReader,
    selected: &'read precision_store_redb::RedbReader,
    namespace: &'read [u8; NAMESPACE_KEY_LEN],
    selected_key: &'read [u8; EDITION_KEY_BYTES],
    namespace_table: precision_store::TableName<'read>,
    attestation_table: precision_store::TableName<'read>,
    refuse_attestation: bool,
    refuse_control_after_delivery: std::cell::Cell<bool>,
    controls: std::cell::Cell<u8>,
    attestation: std::cell::Cell<bool>,
}

impl StoreRead for ChangingControl<'_> {
    fn visit(
        &self,
        table: precision_store::TableName<'_>,
        key: &[u8],
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<precision_store::VisitOutcome, precision_store::StoreError> {
        if table == self.namespace_table && key == self.namespace {
            let count = self.controls.get();
            self.controls.set(count + 1);
            let reader = if count == 0 {
                self.original
            } else {
                self.selected
            };
            let visited = reader.visit(table, key, visitor)?;
            if self.refuse_control_after_delivery.get() {
                return Err(precision_store::StoreError::Busy);
            }
            return Ok(visited);
        }
        assert_eq!(key, self.selected_key);
        if table == self.attestation_table {
            self.attestation.set(true);
            if self.refuse_attestation {
                return Err(precision_store::StoreError::Busy);
            }
        }
        self.selected.visit(table, key, visitor)
    }

    fn visit_table_metadata(
        &self,
        visitor: &mut precision_store::TableMetadataVisitor<'_>,
    ) -> Result<precision_store::VisitOutcome, precision_store::StoreError> {
        self.original.visit_table_metadata(visitor)
    }

    fn visit_range(
        &self,
        table: precision_store::TableName<'_>,
        start: std::ops::Bound<&[u8]>,
        end: std::ops::Bound<&[u8]>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<precision_store::VisitOutcome, precision_store::StoreError> {
        self.original.visit_range(table, start, end, visitor)
    }

    fn visit_last(
        &self,
        table: precision_store::TableName<'_>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<precision_store::VisitOutcome, precision_store::StoreError> {
        self.original.visit_last(table, visitor)
    }

    fn get(
        &self,
        table: precision_store::TableName<'_>,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>, precision_store::StoreError> {
        self.original.get(table, key)
    }

    fn scan_from(
        &self,
        table: precision_store::TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<precision_store::KeyValue>, precision_store::StoreError> {
        self.original.scan_from(table, start, limit)
    }

    fn scan_range(
        &self,
        table: precision_store::TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<precision_store::KeyValue>, precision_store::StoreError> {
        self.original.scan_range(table, start, end, limit)
    }

    fn last(
        &self,
        table: precision_store::TableName<'_>,
    ) -> Result<Option<precision_store::KeyValue>, precision_store::StoreError> {
        self.original.last(table)
    }

    fn inspect_table(
        &self,
        table: precision_store::TableName<'_>,
    ) -> Result<precision_store::TableInspection, precision_store::StoreError> {
        self.original.inspect_table(table)
    }
}

#[test]
fn original_attestation_keys_preserve_rechecked_role_and_backend_refusals() {
    use crate::derived::storage::editions::tests::item_fixture::item_fixture_with_qualification;
    use std::error::Error;

    let original = item_fixture();
    let alternate = item_fixture_with_qualification();
    assert_eq!(original.source.namespace, alternate.source.namespace);
    assert_ne!(original.source.edition, alternate.source.edition);
    let original_reader = original.store.read().unwrap();
    let alternate_reader = alternate.store.read().unwrap();
    let original_key = original.source.key();
    let alternate_key = alternate.source.key();
    let namespace = original.source.namespace.identity_ref().digest();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);

    for (different, refuse_attestation) in [(false, false), (true, false), (true, true)] {
        let reader = ChangingControl {
            original: &original_reader,
            selected: if different {
                &alternate_reader
            } else {
                &original_reader
            },
            namespace,
            selected_key: if different {
                &alternate_key
            } else {
                &original_key
            },
            namespace_table: original.tables.namespaces().unwrap(),
            attestation_table: original.tables.attestations().unwrap(),
            refuse_attestation,
            refuse_control_after_delivery: std::cell::Cell::new(false),
            controls: std::cell::Cell::new(0),
            attestation: std::cell::Cell::new(false),
        };
        assert_original_role(&reader, &original, &memory);

        reader.controls.set(0);
        reader.refuse_control_after_delivery.set(false);
        let result = verify_passive_attestation_owner(
            &reader,
            &original.tables,
            namespace,
            &original_key,
            &memory,
        );
        if !different {
            assert!(matches!(result, Ok(ControlFlow::Continue(None))));
        } else if refuse_attestation {
            assert!(matches!(
                result,
                Err(JournalError::Store(precision_store::StoreError::Busy))
            ));
        } else {
            let error = result.unwrap_err();
            let cause = error
                .source()
                .and_then(Error::source)
                .and_then(|source| source.downcast_ref::<ProductionOwnershipError>());
            assert!(
                matches!(cause, Some(ProductionOwnershipError::Substitution { expected, actual })
                if *expected == original.source && *actual == alternate.source),
                "{error:?}"
            );
        }
        assert_eq!(reader.controls.get(), 2);
        assert!(reader.attestation.get());
        assert_eq!(memory.retained_bytes(), 0);

        assert_rechecked_role(&reader, &original, &alternate, different, &memory);
    }
}

fn assert_original_role(
    reader: &ChangingControl<'_>,
    original: &crate::derived::storage::editions::tests::item_fixture::ItemFixture,
    memory: &ScopedMemory<'_, ResourceBounds>,
) {
    let namespace = reader.namespace;
    let mut cursor = memory.reserve(size_of::<u64>() as u64).unwrap();
    let edition = original.source.edition.digest();
    let role = NamespaceControl::read_original_role_in(
        reader,
        &original.tables,
        (namespace, edition),
        &mut cursor,
    )
    .unwrap();
    assert_eq!(role, ControlFlow::Continue(Some(NamespaceSource::Observed)));
    assert_eq!(reader.controls.get(), 1);
    assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);

    reader.controls.set(0);
    reader.refuse_control_after_delivery.set(true);
    let refusal = NamespaceControl::read_original_role_in(
        reader,
        &original.tables,
        (namespace, edition),
        &mut cursor,
    );
    assert!(matches!(
        refusal,
        Err(JournalError::Store(precision_store::StoreError::Busy))
    ));
    assert_eq!(reader.controls.get(), 1);
    assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
    drop(cursor);
}

fn assert_rechecked_role(
    reader: &ChangingControl<'_>,
    original: &crate::derived::storage::editions::tests::item_fixture::ItemFixture,
    alternate: &crate::derived::storage::editions::tests::item_fixture::ItemFixture,
    different: bool,
    memory: &ScopedMemory<'_, ResourceBounds>,
) {
    use std::error::Error;
    let namespace = reader.namespace;
    let edition = original.source.edition.digest();
    reader.controls.set(0);
    reader.attestation.set(false);
    let mut cursor = memory.reserve(size_of::<u64>() as u64).unwrap();
    let role = NamespaceControl::read_original_role_in(
        reader,
        &original.tables,
        (namespace, edition),
        &mut cursor,
    )
    .unwrap();
    let ControlFlow::Continue(Some(role)) = role else {
        panic!("original edition has no role");
    };
    let resumed = std::cell::Cell::new(false);
    let checked = with_rechecked_original_production(
        reader,
        &original.tables,
        (namespace, edition),
        role,
        memory,
        |_, _, found_namespace, (found_role, _), found_edition, _| {
            assert_eq!(found_role, role);
            assert!(std::ptr::eq(found_namespace, namespace));
            assert!(std::ptr::eq(found_edition, edition));
            resumed.set(true);
            Ok(ControlFlow::Continue(()))
        },
    );
    if !different {
        assert!(matches!(checked, Ok(ControlFlow::Continue(()))));
    } else if reader.refuse_attestation {
        assert!(matches!(
            checked,
            Err(JournalError::Store(precision_store::StoreError::Busy))
        ));
    } else {
        let error = checked.unwrap_err();
        let cause = error
            .source()
            .and_then(Error::source)
            .and_then(|source| source.downcast_ref::<ProductionOwnershipError>());
        assert!(
            matches!(cause, Some(ProductionOwnershipError::Substitution { expected, actual })
                if *expected == original.source && *actual == alternate.source),
            "{error:?}"
        );
    }
    assert_eq!(reader.controls.get(), 2);
    assert_eq!(reader.attestation.get(), different);
    assert_eq!(resumed.get(), !different);
    assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
}

#[test]
fn actual_reverse_indexes_validate_their_complete_role_bound_sources_on_readers_and_writers() {
    let fixture = item_fixture();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::builder().pass_memory_bytes(16_384).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        assert!(matches!(
            index_is_observed(&*reader, &fixture.tables, fixture.source, &memory).unwrap(),
            ControlFlow::Continue(true)
        ));
        assert_eq!(memory.retained_bytes(), 32);
        let ControlFlow::Continue(resolved) =
            read_owned_production(&*reader, &fixture.tables, fixture.source, &memory).unwrap()
        else {
            panic!("unexpected stop")
        };
        assert_eq!(resolved.location, fixture.source);
        assert!(!resolved.current());
        let retained = memory.retained_bytes();
        let mut total_bytes = 0;
        for partition in [IndexPartition::Owner, IndexPartition::Element] {
            let mut checkpoints = 0;
            let ControlFlow::Continue((count, bytes)) =
                verify_owned_index_partition(&*reader, &fixture.tables, partition, &memory, || {
                    checkpoints += 1;
                    Ok(())
                })
                .unwrap()
            else {
                panic!("unexpected stop")
            };
            assert_eq!(count, fixture.counts.claims);
            assert_eq!(checkpoints, fixture.counts.claims * 2);
            total_bytes += bytes;
            assert_eq!(memory.retained_bytes(), retained);
        }
        assert_eq!(total_bytes, fixture.index_bytes);
        drop(resolved);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn a_writer_reuses_index_ownership_only_until_the_view_can_change() {
    let fixture = item_fixture();
    let mut writer = fixture.store.write().unwrap();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: std::cell::Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    {
        let mut sources = IndexSourceVerification::new(&writer, &fixture.tables, &memory);
        let refused = sources.check(fixture.source, || {
            Err(DerivedError::UnaccountedIndexRow {
                namespace: fixture.source.namespace,
            }
            .into())
        });
        assert!(
            matches!(refused, Err(JournalError::Derived(DerivedError::UnaccountedIndexRow { namespace }))
            if namespace == fixture.source.namespace)
        );
        assert_eq!(
            memory.retained_bytes(),
            32,
            "a refused row retains no ownership proof"
        );
        assert!(
            sources
                .check(fixture.source, || Ok(ControlFlow::Continue(())))
                .unwrap()
                .is_continue()
        );
        let retained = memory.retained_bytes();
        assert!(admission.peak.get() > retained);
        admission.peak.set(retained);
        assert!(
            sources
                .check(fixture.source, || Ok(ControlFlow::Continue(())))
                .unwrap()
                .is_continue()
        );
        assert_eq!(
            admission.peak.get(),
            retained,
            "the same view needs no new source scratch"
        );
    }
    assert_eq!(memory.retained_bytes(), 32);

    let control = NamespaceControl {
        observed: EditionIdentity::new(precision_binary_model::InputIdentity::of_content(
            b"replacement production",
        )),
        confirmed: None,
        state: NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired,
        },
    };
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            fixture.source.namespace.identity().digest(),
            &encode_record(&control).unwrap(),
        )
        .unwrap();
    let mut sources = IndexSourceVerification::new(&writer, &fixture.tables, &memory);
    assert!(
        matches!(sources.check(fixture.source, || panic!("item lookup without ownership")),
        Err(JournalError::Derived(DerivedError::StoredRow(cause)))
            if matches!(cause.downcast_ref::<ProductionOwnershipError>(),
                Some(ProductionOwnershipError::Unowned { location }) if *location == fixture.source))
    );
    drop(sources);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn observed_index_resolution_fits_four_kib_and_reports_the_adjacent_refusal() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let completes = |limit| {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let result = index_is_observed(&reader, &fixture.tables, fixture.source, &memory);
        let completed = match result {
            Ok(ControlFlow::Continue(true)) => true,
            Err(JournalError::Derived(DerivedError::Bound(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::PassMemory,
                    limit: actual,
                    attempted,
                },
            ))) if actual == limit && attempted > limit => false,
            other => panic!("unexpected index resolution at {limit} bytes: {other:?}"),
        };
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
        completed
    };
    assert!(completes(8192));
    let mut accepted = 4096;
    let mut refused = 32;
    assert!(completes(accepted));
    assert!(!completes(refused));
    while accepted - refused > 1 {
        let candidate = refused + (accepted - refused) / 2;
        if completes(candidate) {
            accepted = candidate;
        } else {
            refused = candidate;
        }
    }
    assert!(completes(accepted));
    assert!(!completes(refused));
    eprintln!("observed reverse index admitted at {accepted} bytes after refusal at {refused}");
}

#[test]
fn physical_items_and_valid_indexes_do_not_authorize_an_edition_without_a_logical_role() {
    let fixture = item_fixture();
    let control = NamespaceControl {
        observed: EditionIdentity::new(precision_binary_model::InputIdentity::of_content(
            b"unrelated production",
        )),
        confirmed: None,
        state: NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired,
        },
    };
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            fixture.source.namespace.identity().digest(),
            &encode_record(&control).unwrap(),
        )
        .unwrap();
    writer.commit().unwrap();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for partition in [IndexPartition::Owner, IndexPartition::Element] {
            let failure =
                verify_owned_index_partition(&*reader, &fixture.tables, partition, &memory, || {
                    Ok(())
                })
                .unwrap_err();
            let JournalError::Derived(DerivedError::StoredRow(cause)) = &failure else {
                panic!("{failure:?}");
            };
            assert!(
                matches!(cause.downcast_ref::<ProductionOwnershipError>(),
                Some(ProductionOwnershipError::Unowned { location }) if *location == fixture.source),
                "{failure:?}"
            );
            assert_eq!(memory.retained_bytes(), 32);
        }
        assert!(
            matches!(index_is_observed(&*reader, &fixture.tables, fixture.source, &memory),
            Err(JournalError::Derived(DerivedError::StoredRow(cause)))
                if matches!(cause.downcast_ref::<ProductionOwnershipError>(),
                    Some(ProductionOwnershipError::Unowned { location }) if *location == fixture.source))
        );
        drop(sibling);
    }
}

#[test]
fn actual_reverse_source_checks_preserve_the_original_checkpoint_refusal() {
    let fixture = item_fixture();
    let writer = fixture.store.write().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut checkpoints = 0;
    let failure = verify_owned_index_partition(
        &writer,
        &fixture.tables,
        IndexPartition::Owner,
        &memory,
        || {
            checkpoints += 1;
            if checkpoints == 2 {
                Err(DerivedError::Bound(
                    precision_resource_bounds::ResourceBoundError::LimitReached {
                        bound: precision_resource_bounds::ResourceBound::PassTimeBudget,
                        limit: 7,
                        attempted: 8,
                    },
                )
                .into())
            } else {
                Ok(())
            }
        },
    )
    .unwrap_err();
    assert!(
        matches!(
            failure,
            JournalError::Derived(DerivedError::Bound(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::PassTimeBudget,
                    limit: 7,
                    attempted: 8,
                }
            ))
        ),
        "{failure:?}"
    );
    assert_eq!(checkpoints, 2);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
}

#[test]
fn reverse_ownership_preserves_the_actual_missing_producing_attestation_cause() {
    use std::error::Error;
    let fixture = item_fixture();
    let mut writer = fixture.store.write().unwrap();
    writer
        .delete(
            fixture.tables.attestations().unwrap(),
            &fixture.source.key(),
        )
        .unwrap();
    writer.commit().unwrap();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for partition in [IndexPartition::Owner, IndexPartition::Element] {
            let failure =
                verify_owned_index_partition(&*reader, &fixture.tables, partition, &memory, || {
                    Ok(())
                })
                .unwrap_err();
            assert!(
                matches!(failure, JournalError::Derived(DerivedError::Attestation(_))),
                "{failure:?}"
            );
            let cause = failure
                .source()
                .unwrap()
                .source()
                .unwrap()
                .downcast_ref::<crate::derived::DerivedAttestationError>()
                .unwrap();
            assert!(
                matches!(cause, crate::derived::DerivedAttestationError::Missing { namespace }
                if *namespace == fixture.source.namespace),
                "{failure:?}"
            );
            assert_eq!(memory.retained_bytes(), 32);
        }
        drop(sibling);
    }
}
