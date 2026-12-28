use std::num::NonZeroU64;

use precision_binary_model::InputIdentity;
use precision_project_format::encode_record;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};

use super::ReservedProductionCount;
use crate::constants::STATE_TABLE;
use crate::derived::FamilyTables;
use crate::derived::storage::FamilyDirectory;
use crate::derived::storage::editions::tests::item_fixture::item_fixture;
use crate::derived::tests::support::stored_header;
use crate::schema::{FamilyDescriptor, FamilyGeneration};
use crate::{DerivedError, JournalError};

#[test]
fn physical_inventory_excludes_only_valid_controls_and_counts_malformed_and_sealed_headers() {
    let fixture = item_fixture();
    let second = FamilyGeneration::new(NonZeroU64::new(2).unwrap());
    let sealed = FamilyTables::of(second);
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            STATE_TABLE,
            &FamilyDescriptor::key(fixture.tables.generation()),
            &FamilyDescriptor::active(fixture.tables.generation()).encode(),
        )
        .unwrap();
    writer
        .put(
            STATE_TABLE,
            &FamilyDescriptor::key(second),
            &FamilyDescriptor::active(second).sealed(66).encode(),
        )
        .unwrap();
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            InputIdentity::of_content(b"disguised full header").digest(),
            &encode_record(&stored_header()).unwrap(),
        )
        .unwrap();
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            b"malformed physical key",
            b"{}",
        )
        .unwrap();
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            InputIdentity::of_content(b"invalid control").digest(),
            b"{}",
        )
        .unwrap();
    writer
        .put(sealed.namespaces().unwrap(), &fixture.source.key(), b"{}")
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let directory = FamilyDirectory::read(&reader).unwrap();
    assert_eq!(
        directory
            .iter()
            .map(|tables| tables.generation())
            .collect::<Vec<_>>(),
        [fixture.tables.generation(), second]
    );
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut checkpoints = 0;
    let count = ReservedProductionCount::read(&reader, &directory, &memory, &mut || {
        checkpoints += 1;
        Ok(())
    })
    .unwrap()
    .continue_value()
    .expect("physical inventory completes");
    assert_eq!(count.count(), 5);
    assert_eq!(count.sealed_count(), 1);
    // The fence index checks entry once. The static name checks once and the formatted name checks twice.
    let entry_and_name_checks = 4;
    assert_eq!(checkpoints - entry_and_name_checks, 6);
    let control_bytes = reader
        .get(
            fixture.tables.namespaces().unwrap(),
            fixture.source.namespace.identity().digest(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(count.control_bytes(), 32 + control_bytes.len() as u64);
    let namespace = ReservedProductionCount::read_namespace(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        &memory,
        &mut || Ok(()),
    )
    .unwrap()
    .continue_value()
    .expect("namespace inventory completes");
    assert_eq!(namespace.count(), 1);
    assert_eq!(namespace.control_bytes(), count.control_bytes());
    drop(namespace);
    assert_eq!(
        memory.retained_bytes(),
        32 + std::mem::size_of_val(&count) as u64
    );
    drop(count);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn source_stop_during_control_projection_prevents_later_rows_and_figures() {
    use precision_resource_bounds::ResourceAdmission;
    use std::cell::Cell;

    struct StopOnSource<'a> {
        capture: &'a precision_wire_model::TypedFailureCapture,
        armed: Cell<bool>,
        attempted: Cell<bool>,
        bounds: ResourceBounds,
    }
    impl ResourceAdmission for StopOnSource<'_> {
        type Error = ResourceBoundError;

        type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
        fn prepare_diagnostic_retention(
            &self,
            reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
            resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            reservations.continue_live(resume);
            Ok(())
        }
        fn resource_refusal(&self, source: ResourceBoundError) -> Self::Error {
            source
        }
        fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
            self.bounds.check(bound, attempted)
        }
        fn checked_total(
            &self,
            bound: ResourceBound,
            current: u64,
            additional: u64,
        ) -> Result<u64, Self::Error> {
            if self.armed.replace(false) {
                self.attempted.set(true);
                assert_eq!(self.capture.capture(), Ok(true));
            }
            self.bounds.checked_total(bound, current, additional)
        }
        fn admit_source_scratch(
            &self,
            current: u64,
            additional: u64,
            _: &mut Option<precision_resource_bounds::LiveMemoryReservation>,
        ) -> Result<(), Self::Error> {
            self.checked_total(ResourceBound::PassMemory, current, additional)
                .map(|_| ())
        }
    }

    let fixture = item_fixture();
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            STATE_TABLE,
            &FamilyDescriptor::key(fixture.tables.generation()),
            &FamilyDescriptor::active(fixture.tables.generation()).encode(),
        )
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let account = StopOnSource {
            capture,
            armed: Cell::new(false),
            attempted: Cell::new(false),
            bounds: ResourceBounds::default(),
        };
        let memory = ScopedMemory::new(&account);
        let checkpoints = Cell::new(0);
        let result = ReservedProductionCount::read_namespace(
            &reader,
            &fixture.tables,
            fixture.source.namespace,
            &memory,
            &mut || {
                checkpoints.set(checkpoints.get() + 1);
                account.armed.set(true);
                Ok(())
            },
        );
        assert!(matches!(result, Ok(std::ops::ControlFlow::Break(()))));
        assert!(account.attempted.get());
        assert_eq!(checkpoints.get(), 1);
        assert_eq!(memory.retained_bytes(), 0);
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

#[test]
fn unadmitted_control_classification_never_returns_a_zero_inventory() {
    let fixture = item_fixture();
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            STATE_TABLE,
            &FamilyDescriptor::key(fixture.tables.generation()),
            &FamilyDescriptor::active(fixture.tables.generation()).encode(),
        )
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let directory = FamilyDirectory::read(&reader).unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(128).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let result = ReservedProductionCount::read(&reader, &directory, &memory, &mut || Ok(()));
    assert!(
        matches!(result, Err(JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory, limit: 128, attempted,
    }))) if attempted > 128)
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn physical_count_keeps_the_original_checkpoint_cause_and_account_after_refusal() {
    let fixture = item_fixture();
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            STATE_TABLE,
            &FamilyDescriptor::key(fixture.tables.generation()),
            &FamilyDescriptor::active(fixture.tables.generation()).encode(),
        )
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let directory = FamilyDirectory::read(&reader).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut visited = 0;
    let first_row = 3; // Enter the fence index, resolve the static name, and visit the first row.
    let result = ReservedProductionCount::read(&reader, &directory, &memory, &mut || {
        visited += 1;
        if visited == first_row {
            return Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 7,
                    attempted: 8,
                },
            ));
        }
        Ok(())
    });
    assert_eq!(visited, first_row);
    assert!(matches!(
        result,
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 7,
                attempted: 8,
            }
        ))
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
