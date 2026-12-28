use precision_project_format::encode_record;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{
    ResourceBound, ResourceBoundError, ResourceBounds, RunAttestation,
};
use precision_store::{Store, StoreRead, StoreWriter};

use super::*;
use crate::DerivedError;
use crate::derived::DerivedAttestationError;
use crate::derived::storage::editions::ownership::owned_production_request_bytes;
use crate::derived::storage::editions::tests::item_fixture::{
    item_fixture, item_fixture_with_attestation, item_fixture_with_header,
};
use crate::derived::tests::support::stored_header_with_frozen_inputs;

const WORKSPACE_BYTES: u64 = 16 * 1024;
const SIBLING_BYTES: u64 = 32;

#[test]
fn a_pending_source_stop_precedes_inverse_role_admission() {
    use crate::derived::storage::editions::resolve::verify_original_attestation;
    use crate::derived::tests::support::RecordingAdmission;
    use precision_wire_model::{TypedFailureBoundaryError, with_typed_failure_scope};

    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: std::cell::Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let result = with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        let stopped = verify_original_attestation(
            &reader,
            &fixture.tables,
            fixture.source.namespace.identity_ref().digest(),
            (crate::NamespaceSource::Observed, false),
            &fixture.source.key(),
            &memory,
        )
        .unwrap();
        assert!(stopped.is_break());
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(result, Err(TypedFailureBoundaryError::Operation(cause))
        if cause.kind() == std::io::ErrorKind::Interrupted)
    );
    assert_eq!(admission.peak.get(), SIBLING_BYTES);
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn opening_retains_a_real_attestation_outcome_and_the_integrity_only_read_releases_it() {
    use std::cell::Cell;

    use crate::constants::STATE_TABLE;
    use crate::derived::{
        DERIVED_INITIALIZED_KEY, DERIVED_INITIALIZED_VALUE, read_catalog_if_initialized,
        read_opening_outcomes,
    };

    let fixture = item_fixture();
    fixture.install_catalogue();
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            STATE_TABLE,
            DERIVED_INITIALIZED_KEY,
            DERIVED_INITIALIZED_VALUE,
        )
        .unwrap();
    writer.commit().unwrap();
    // Inject the refusal at the write view's physical ownership request.
    let reader = fixture.store.write().unwrap();
    let tiny = ResourceBounds::builder().pass_memory_bytes(1).build();
    let refused = read_opening_outcomes(
        &reader,
        &ScopedMemory::new(&tiny),
        &crate::OpeningCheckpoint::journal(&|| {
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 17,
                    attempted: 18,
                },
            ))
        }),
        &mut None,
    );
    assert!(matches!(
        refused,
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 17,
                attempted: 18,
            }
        ))
    ));
    let admission = AttestationAdmission {
        bounds: ResourceBounds::default(),
        refusal: Cell::new(None),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();

    assert!(matches!(
        read_catalog_if_initialized(&reader, &memory, &crate::OpeningCheckpoint::infallible())
            .unwrap(),
        ControlFlow::Continue(true)
    ));
    assert!(admission.refusal.replace(None).is_some());
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);

    let outcomes = read_opening_outcomes(
        &reader,
        &memory,
        &crate::OpeningCheckpoint::infallible(),
        &mut None,
    )
    .unwrap()
    .continue_value()
    .expect("opening completes")
    .expect("initialized catalogue");
    let (limit, attempted) = admission
        .refusal
        .get()
        .expect("the reverse frame was refused");
    assert_eq!(
        outcomes.iter().collect::<Vec<_>>(),
        [NamespaceUnverified {
            namespace: fixture.source.namespace,
            operation: UnverifiedOperation::AttestationRow,
            limit,
            figure: crate::UnverifiedFigure::LowerBound(attempted),
        }]
    );
    let bytes = outcomes.owned_outcome_bytes();
    assert!(bytes > 0);
    assert!(memory.retained_bytes() >= SIBLING_BYTES + bytes);
    drop(outcomes);
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

struct AttestationAdmission {
    bounds: ResourceBounds,
    refusal: std::cell::Cell<Option<(u64, u64)>>,
}

impl ResourceAdmission for AttestationAdmission {
    type Error = ResourceBoundError;
    type Registration = ();

    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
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

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        registration: &mut (),
    ) -> Result<(), Self::Error> {
        self.bounds
            .admit_source_scratch(current, additional, registration)
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
        resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        self.bounds
            .prepare_diagnostic_retention(reservations, resume)
    }

    fn admit_live_memory(
        &self,
        current: u64,
        additional: u64,
        registration: &mut (),
    ) -> Result<(), Self::Error> {
        if additional == owned_production_request_bytes::<Self>() && self.refusal.get().is_none() {
            let attempted = current + additional;
            let limit = attempted - 1;
            self.refusal.set(Some((limit, attempted)));
            return Err(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit,
                attempted,
            });
        }
        self.bounds
            .admit_live_memory(current, additional, registration)
    }
}

#[test]
fn short_attestation_key_keeps_its_complete_source_length() {
    use std::error::Error;
    let fixture = item_fixture();
    fixture.install_catalogue();
    let mut writer = fixture.store.write().unwrap();
    let short = b"short";
    writer
        .put(fixture.tables.attestations().unwrap(), short, b"{}")
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let families = ActiveFamilies::read(&reader).unwrap();
    let fences = Fences::read(&reader).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let failure = verify_attestation_rows(&reader, &families, &fences, &memory, &|| Ok(()), |_| {
        panic!("a malformed key is not an unverified namespace")
    })
    .unwrap_err();
    let mut cause: &(dyn Error + 'static) = &failure;
    loop {
        if let Some(EditionKeyError::Length { actual, expected }) =
            cause.downcast_ref::<EditionKeyError>()
        {
            assert_eq!(*actual, short.len());
            assert_eq!(*expected, EDITION_KEY_BYTES);
            break;
        }
        cause = cause
            .source()
            .expect("the source key length remains in the cause chain");
    }
}

#[test]
fn fenced_attestation_suffix_remains_opaque_to_family_fault_scan() {
    use crate::schema::NamespaceFence;
    use std::cell::Cell;
    let fixture = item_fixture();
    fixture.install_catalogue();
    let namespace = fixture.source.namespace;
    let generation = fixture.tables.generation();
    let mut malformed = namespace.identity().digest().to_vec();
    malformed.push(7);
    malformed.resize(64 * 1024, 0x8f);
    let fence = NamespaceFence::of(generation, 0, 0, 0, 0);
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            fixture.tables.attestations().unwrap(),
            &malformed,
            b"damaged",
        )
        .unwrap();
    for suffix in [0x10, 0x20, 0x30] {
        let mut key = namespace.identity_ref().digest().to_vec();
        key.push(suffix);
        writer
            .put(fixture.tables.attestations().unwrap(), &key, b"opaque")
            .unwrap();
    }
    writer
        .put(
            crate::constants::STATE_TABLE,
            &NamespaceFence::key(namespace.identity().digest(), generation),
            &fence.encode(),
        )
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(16 * 1024)
        .build();
    let std::ops::ControlFlow::Continue(faults) =
        crate::derived::storage::generation::scan_family_faults(
            &reader,
            &ScopedMemory::new(&bounds),
            &|| Ok(()),
        )
        .unwrap()
    else {
        panic!("family fault scan stopped");
    };
    assert!(
        faults.is_empty(),
        "fenced attestation suffix must stay opaque: {faults:?}"
    );
    let families = ActiveFamilies::read(&reader).unwrap();
    let fences = Fences::read(&reader).unwrap();
    let memory = ScopedMemory::new(&bounds);
    let checkpoints = Cell::new(0);
    let checkpoint = || {
        checkpoints.set(checkpoints.get() + 1);
        Ok(())
    };
    assert!(matches!(
        verify_attestation_rows(&reader, &families, &fences, &memory, &checkpoint, |_| {
            panic!("fenced rows are not revalidated")
        })
        .unwrap(),
        std::ops::ControlFlow::Continue(())
    ));
    assert_eq!(checkpoints.get(), 2);
    assert_eq!(
        reader
            .get(fixture.tables.attestations().unwrap(), &malformed)
            .unwrap()
            .as_deref(),
        Some(&b"damaged"[..])
    );
}

#[test]
fn reverse_attestation_rows_require_their_exact_physical_family_route() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let namespace = fixture.source.namespace;
    let routed = crate::schema::FamilyGeneration::new(
        std::num::NonZeroU64::new(fixture.tables.generation().get() + 1).unwrap(),
    );
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            crate::constants::STATE_TABLE,
            &crate::schema::NamespaceRoute::key(namespace.identity().digest()),
            &crate::schema::NamespaceRoute::of(routed).encode(),
        )
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let families = ActiveFamilies::read(&reader).unwrap();
    let fences = Fences::read(&reader).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let failure = verify_attestation_rows(&reader, &families, &fences, &memory, &|| Ok(()), |_| {
        panic!("corruption is not an unverified namespace")
    })
    .unwrap_err();
    assert!(
        matches!(failure, JournalError::Derived(DerivedError::RowOutsideRoute {
        namespace: actual, found, routed: actual_route
    }) if actual == namespace && found == fixture.tables.generation().get() && actual_route == routed.get())
    );
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn actual_reverse_attestation_validation_borrows_large_producing_recipes() {
    let header = stored_header_with_frozen_inputs(1_000);
    assert!(encode_record(&header).unwrap().len() as u64 > WORKSPACE_BYTES);
    let fixture = item_fixture_with_header(&header);
    fixture.install_catalogue();
    assert_borrowed(&fixture.store.read().unwrap(), false);
    assert_borrowed(&fixture.store.write().unwrap(), true);
}

fn assert_borrowed(reader: &impl StoreRead, writing: bool) {
    assert_eq!(reader.snapshot_ranges().is_none(), writing);
    let families = ActiveFamilies::read(reader).unwrap();
    let fences = Fences::read(reader).unwrap();
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(WORKSPACE_BYTES)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            verify_attestation_rows(reader, &families, &fences, &memory, &|| Ok(()), |outcome| {
                panic!("unexpected unverified namespace: {outcome:?}")
            })
            .unwrap(),
            std::ops::ControlFlow::Continue(())
        ));
    });
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    eprintln!(
        "writer={writing} reverse_attestation_allocation_peak_bytes={}",
        allocations.bytes_max
    );
    assert!(allocations.bytes_max <= WORKSPACE_BYTES, "{allocations:?}");
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn reverse_source_admission_precedes_even_a_malformed_producing_envelope() {
    let fixture = item_fixture();
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            &fixture.source.key(),
            b"{",
        )
        .unwrap();
    writer.commit().unwrap();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        let frame = owned_production_request_bytes::<ResourceBounds>();
        let limit = SIBLING_BYTES + frame - 1;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(SIBLING_BYTES).unwrap();
        let failure =
            read_owned_production(&*reader, &fixture.tables, fixture.source, &memory).unwrap_err();
        assert!(matches!(failure, JournalError::Derived(DerivedError::Bound(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual_limit, attempted }
        )) if actual_limit == limit && attempted == SIBLING_BYTES + frame));
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn actual_reverse_attestation_overlap_names_the_complete_producing_recipe_namespace() {
    let mut header = stored_header_with_frozen_inputs(0);
    header.recipe.bounds = serde_json::from_value(serde_json::json!({
        ResourceBound::DeclaredStructureSize.name(): "1024"
    }))
    .unwrap();
    let attestation: RunAttestation = serde_json::from_value(serde_json::json!({
        ResourceBound::DeclaredStructureSize.name(): "16"
    }))
    .unwrap();
    let fixture = item_fixture_with_attestation(&header, &attestation);
    fixture.install_catalogue();
    assert_overlap(&fixture.store.read().unwrap(), fixture.source.namespace);
    assert_overlap(&fixture.store.write().unwrap(), fixture.source.namespace);
}

fn assert_overlap(reader: &impl StoreRead, expected: precision_claims::NamespaceId) {
    use std::error::Error;
    let families = ActiveFamilies::read(reader).unwrap();
    let fences = Fences::read(reader).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(SIBLING_BYTES).unwrap();
    let failure = verify_attestation_rows(reader, &families, &fences, &memory, &|| Ok(()), |_| {
        panic!("corruption is not an unverified namespace")
    })
    .unwrap_err();
    let mut cause: &(dyn Error + 'static) = &failure;
    loop {
        if let Some(DerivedAttestationError::IdentityOverlap { namespace, bound }) =
            cause.downcast_ref::<DerivedAttestationError>()
        {
            assert_eq!(*namespace, expected);
            assert_eq!(*bound, ResourceBound::DeclaredStructureSize);
            break;
        }
        cause = cause
            .source()
            .expect("the original producing overlap remains walkable");
    }
    assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
