use super::*;
use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_resource_bounds::{
    DiagnosticContinuation, DiagnosticReservations, ResourceBound, ResourceBoundError,
    ResourceBounds,
};
use precision_store::{Store, StoreWriter};

use crate::derived::storage::editions::location::EditionLocation;
use crate::derived::storage::editions::tests::item_fixture::item_fixture;
use crate::derived::storage::editions::tests::raw_tables::snapshot;

#[test]
fn a_stop_during_count_admission_restores_the_original_grant() {
    struct InterruptedAdmission<'capture> {
        bounds: ResourceBounds,
        capture: &'capture precision_wire_model::TypedFailureCapture,
    }

    impl ResourceAdmission for InterruptedAdmission<'_> {
        type Error = ResourceBoundError;
        type Registration = ();

        fn resource_refusal(&self, cause: Self::Error) -> Self::Error {
            cause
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
            self.bounds.checked_total(bound, current, additional)
        }

        fn prepare_diagnostic_retention(
            &self,
            reservations: DiagnosticReservations<'_, '_>,
            resume: &mut DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            reservations.continue_live(resume);
            Ok(())
        }

        fn admit_source_scratch(
            &self,
            current: u64,
            additional: u64,
            registration: &mut (),
        ) -> Result<(), Self::Error> {
            self.admit_live_memory(current, additional, registration)
        }

        fn admit_live_memory(
            &self,
            current: u64,
            additional: u64,
            registration: &mut (),
        ) -> Result<(), Self::Error> {
            if current != 0 {
                assert_eq!(self.capture.capture(), Ok(true));
            }
            self.bounds
                .admit_live_memory(current, additional, registration)
        }
    }

    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let admission = InterruptedAdmission {
            bounds: ResourceBounds::default(),
            capture,
        };
        let memory = ScopedMemory::new(&admission);
        let mut residency = memory.reserve(17).unwrap();
        let stopped = with_family_counts(1, &memory, Some(&mut residency), |_, _| {
            panic!("family consumer after the original typed stop")
        })
        .unwrap();
        assert_eq!(stopped, ControlFlow::<(), ()>::Break(()));
        assert_eq!(memory.retained_bytes(), 17);
        drop(residency);
        assert_eq!(memory.retained_bytes(), 0);
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
        if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

#[test]
fn the_static_family_census_owns_its_count_guard_only_during_counting() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(8).unwrap();
    let outcome = with_family_counts(1, &memory, None, |rows, census| {
        assert_eq!(rows.len(), 1);
        let guard = size_of::<MemoryReservation<'_, '_, ResourceBounds>>() as u64;
        let rows = size_of::<AccountedRows>() as u64;
        assert_eq!(census.retained_bytes(), guard + rows);
        assert_eq!(memory.retained_bytes(), 8 + guard + rows);
        Ok(ControlFlow::Continue(()))
    })
    .unwrap();
    assert!(outcome.is_continue());
    assert_eq!(memory.retained_bytes(), 8);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn opening_rejects_unrouted_production_metadata_even_when_the_root_excludes_it_and_retains_all_bytes()
 {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let bounds = ResourceBounds::default();
    assert!(matches!(
        verify_catalogue(
            &fixture.store.read().unwrap(),
            &ScopedMemory::new(&bounds),
            &|| Ok(()),
            &mut false,
            |_| (),
            |_, _, _grant| { panic!("fixture has no unverified namespaces") }
        )
        .unwrap(),
        std::ops::ControlFlow::Continue(())
    ));
    let orphan = EditionLocation {
        namespace: NamespaceId::new(InputIdentity::from_digest([0; 32])),
        edition: fixture.source.edition,
    };
    assert!(orphan.namespace < fixture.source.namespace);
    let mut writer = fixture.store.write().unwrap();
    let value = b"original orphan producing envelope";
    writer
        .put(fixture.tables.namespaces().unwrap(), &orphan.key(), value)
        .unwrap();
    writer.commit().unwrap();
    let original = snapshot(&fixture.store.read().unwrap());
    assert_metadata_refusal(&fixture.store.read().unwrap(), &bounds, orphan.namespace);
    assert_metadata_refusal(&fixture.store.write().unwrap(), &bounds, orphan.namespace);
    assert_eq!(snapshot(&fixture.store.read().unwrap()), original);
    let review = super::super::generation::review_routes(
        &fixture.store.read().unwrap(),
        [fixture.tables.generation()].into_iter(),
        &ScopedMemory::new(&bounds),
        &|| Ok(()),
    )
    .unwrap()
    .continue_value()
    .expect("fixture has no projection stop");
    assert_eq!(review.missing, 1);
    assert_eq!(review.dangling, 0);
}

fn assert_metadata_refusal(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
    namespace: NamespaceId,
) {
    let refusal = verify_catalogue(
        reader,
        &ScopedMemory::new(bounds),
        &|| Ok(()),
        &mut false,
        |_| (),
        |_, _, _grant| panic!("corruption is not an unverified namespace"),
    )
    .unwrap_err();
    assert!(
        matches!(refusal, JournalError::Derived(DerivedError::HeaderWithoutRoute { namespace: actual })
        if actual == namespace)
    );
}
