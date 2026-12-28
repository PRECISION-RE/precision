use super::*;
use precision_resource_bounds::{ResourceBound, ResourceBoundError};
use precision_store::{Store, StoreWriter};

use precision_claims::ClaimId;

use crate::derived::storage::editions::tests::item_fixture::{ItemFixture, item_fixture};
use crate::derived::storage::editions::tests::raw_tables::snapshot;
use crate::derived::storage::generation::scan_family_faults;

#[test]
fn structural_fault_scan_counts_large_malformed_keys_without_retaining_them() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let mut writer = fixture.store.write().unwrap();
    let owners = fixture.tables.owners().unwrap();
    let malformed = [vec![0xa4; 64 * 1024], vec![0xb4; 64 * 1024]];
    for key in &malformed {
        writer.put(owners, key, b"raw evidence").unwrap();
    }
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(16 * 1024)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let faults = scan_family_faults(&writer, &memory, &|| Ok(()))
        .unwrap()
        .continue_value()
        .expect("family scan completes");
    assert_eq!(
        &*faults,
        &[crate::FamilyFault {
            generation: fixture.tables.generation(),
            site: crate::FamilyFaultSite::OwnerKey,
            rows: 2,
        }]
    );
    for key in &malformed {
        let mut intact = false;
        writer
            .visit(owners, key, &mut |_, value| {
                intact = value == b"raw evidence";
                ControlFlow::Break(())
            })
            .unwrap();
        assert!(intact);
    }
    drop(faults);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn immutable_sources_have_no_false_damage_and_real_index_loss_is_attributed_without_mutation() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let bounds = ResourceBounds::default();
    let original = snapshot(&fixture.store.read().unwrap());
    assert_healthy(&fixture.store.read().unwrap(), &bounds);
    assert_healthy(&fixture.store.write().unwrap(), &bounds);
    assert_eq!(snapshot(&fixture.store.read().unwrap()), original);
    let mut writer = fixture.store.write().unwrap();
    writer
        .delete(fixture.tables.owners().unwrap(), &fixture.claim_owner)
        .unwrap();
    writer.commit().unwrap();
    let damaged = snapshot(&fixture.store.read().unwrap());
    assert_ne!(damaged, original);
    assert_missing_owner(&fixture.store.read().unwrap(), &fixture, &bounds);
    assert_missing_owner(&fixture.store.write().unwrap(), &fixture, &bounds);
    assert_eq!(snapshot(&fixture.store.read().unwrap()), damaged);
}

#[test]
fn immutable_index_fault_scan_retains_the_original_resource_refusal_and_raised_progress() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let original = snapshot(&fixture.store.read().unwrap());
    assert_original_resource(&fixture.store.read().unwrap());
    assert_original_resource(&fixture.store.write().unwrap());
    assert_eq!(snapshot(&fixture.store.read().unwrap()), original);
}

/// Identifiers one mismatched claim shows: the declared one, the derived one and the one of its key.
type MismatchedClaim = (ClaimId, ClaimId, ClaimId);

/// Expects `cause` to be the refusal of `claim` in the exact production it belongs to.
fn assert_identity_cause(
    cause: &JournalError,
    namespace: NamespaceId,
    generation: crate::FamilyGeneration,
    edition: precision_binary_model::InputIdentity,
    (declared, derived, key): MismatchedClaim,
) {
    use crate::StoredModelRefusal;
    use precision_claims::{Claim, ClaimError};
    use precision_wire_model::SourceModel;
    use std::error::Error;

    let JournalError::Derived(DerivedError::StoredClaimIdentity(proof)) = cause else {
        panic!("unexpected cause {cause:?}")
    };
    assert_eq!(proof.namespace(), &namespace);
    assert_eq!(proof.generation(), &generation);
    assert_eq!(proof.edition(), &edition);
    assert_eq!(proof.claim(), &key);
    let error = proof
        .original()
        .source()
        .unwrap()
        .downcast_ref::<StoredModelRefusal<<Claim as SourceModel>::Error>>()
        .expect("original stored-root model refusal");
    assert!(
        matches!(error.source.source().and_then(|source| source.downcast_ref::<ClaimError>()),
        Some(ClaimError::IdMismatch { declared: actual, derived: expected })
            if *actual == declared && *expected == derived)
    );
}

/// Expects the scan of `reader` to attribute one identity fault and to return its memory.
fn assert_identity_fault(
    reader: &impl StoreRead,
    fixture: &ItemFixture,
    bounds: &ResourceBounds,
    claim: MismatchedClaim,
) {
    let memory = ScopedMemory::new(bounds);
    let ControlFlow::Continue(faults) =
        scan_namespace_faults(reader, &[], &memory, &|| Ok(())).unwrap()
    else {
        panic!("namespace fault scan stopped")
    };
    assert_eq!(faults.len(), 1);
    let fault = &faults[0];
    assert_eq!(fault.namespace, fixture.source.namespace);
    assert_eq!(fault.generation, fixture.tables.generation());
    assert_identity_cause(
        &fault.cause,
        fixture.source.namespace,
        fixture.tables.generation(),
        fixture.source.edition.identity(),
        claim,
    );
    drop(faults);
    assert_eq!(memory.retained_bytes(), 0);
    let failure = scan_namespace_faults(reader, &[], &memory, &|| {
        Err(DerivedError::RevisionExhausted.into())
    });
    assert!(matches!(
        failure,
        Err(JournalError::Derived(DerivedError::RevisionExhausted))
    ));
}

/// A stopped open leaves the store intact. A successful retry isolates only the faulty namespace.
fn assert_isolated_claim(fixture: ItemFixture, check: impl FnOnce(&crate::FamilyIsolation)) {
    let before = snapshot(&fixture.store.read().unwrap());
    let bounds = ResourceBounds::default();
    let namespace = fixture.source.namespace;
    let generation = fixture.tables.generation();
    let (directory, database) = fixture.into_project_parts();
    let memory = ScopedMemory::new(&bounds);
    let refused = crate::Journal::open(database, directory.path(), bounds, &memory, &|| {
        Err(DerivedError::RevisionExhausted.into())
    });
    assert!(matches!(
        refused,
        Err(JournalError::Derived(DerivedError::RevisionExhausted))
    ));
    let database = crate::derived::tests::support::store(&directory);
    assert_eq!(snapshot(&database.read().unwrap()), before);
    let mut declarations = precision_pass_host::PassBudget::resource_declarations();
    declarations.declare(
        ResourceBound::PassMemory,
        precision_resource_bounds::BoundRole::Attestation,
    );
    let (scope, _frame, scratch) = precision_resource_bounds::RootResourceScope::new(
        &bounds,
        &declarations,
        size_of::<precision_resource_bounds::RootResourceScope>(),
        0,
    )
    .unwrap();
    drop(scratch);
    let run = scope.owner().resources();
    let registered = ScopedMemory::new(&run);
    let ControlFlow::Continue(journal) =
        crate::Journal::open(database, directory.path(), bounds, &registered, &|| Ok(())).unwrap()
    else {
        panic!("valid isolation stopped")
    };
    let isolations = journal.family_isolations();
    assert_eq!(isolations.len(), 1);
    let isolation = &isolations[0];
    assert_eq!(isolation.faults.len(), 0);
    assert_eq!(isolation.advance.sealed.len(), 0);
    assert_eq!(isolation.fenced.len(), 1);
    let fault = &isolation.fenced[0];
    assert_eq!(fault.namespace, namespace);
    assert_eq!(fault.generation, generation);
    check(isolation);
    assert_eq!(
        registered.retained_bytes(),
        0,
        "accepted exact owners leave no live scratch while reports survive"
    );
}

fn assert_isolated_identity(fixture: ItemFixture, claim: MismatchedClaim) {
    let namespace = fixture.source.namespace;
    let generation = fixture.tables.generation();
    let edition = fixture.source.edition.identity();
    assert_isolated_claim(fixture, |isolation| {
        let JournalError::Derived(DerivedError::ClaimIdentityRevalidation(proof)) =
            &*isolation.cause
        else {
            panic!("unexpected revalidation cause {:?}", isolation.cause)
        };
        let (_, _, key) = claim;
        assert_eq!(proof.namespace(), &namespace);
        assert_eq!(proof.generation(), &generation);
        assert_eq!(proof.edition(), &edition);
        assert_eq!(proof.claim(), &key);
        assert_identity_cause(
            &isolation.fenced[0].cause,
            namespace,
            generation,
            edition,
            claim,
        );
    });
}

#[test]
fn an_invalid_claim_in_the_original_digest_keeps_both_object_refusals() {
    use crate::derived::storage::editions::tests::item_fixture::item_fixture_with_unknown_claim_member;
    use precision_binary_model::InputIdentity;
    use precision_claims::Claim;
    use precision_wire_model::SourceModel;
    use std::error::Error;

    let fixture = item_fixture_with_unknown_claim_member();
    fixture.install_catalogue();
    let mut key = fixture.source.key().to_vec();
    key.push(1);
    key.extend_from_slice(&fixture.claim_owner[..32]);
    let original_key = InputIdentity::of_content(&key);
    assert_isolated_claim(fixture, |isolation| {
        let JournalError::Derived(DerivedError::ClaimShapeRevalidation(initial)) =
            &*isolation.cause
        else {
            panic!("unexpected initial refusal {:?}", isolation.cause)
        };
        let fault = &isolation.fenced[0];
        let JournalError::Derived(DerivedError::StoredClaimShape(indexed)) = &*fault.cause else {
            panic!("unexpected indexed refusal {:?}", fault.cause)
        };
        for proof in [initial, indexed] {
            assert_eq!(proof.generation(), &fault.generation);
            assert_eq!(proof.namespace(), &fault.namespace);
            assert_eq!(proof.item_key(), &original_key);
            let error = proof
                .original()
                .source()
                .unwrap()
                .downcast_ref::<crate::StoredModelRefusal<<Claim as SourceModel>::Error>>()
                .expect("original Claim refusal");
            assert!(error.source.rejects_stored_shape());
        }
    });
}

#[test]
fn original_claim_identity_failure_is_attributed_through_its_verified_index() {
    use crate::derived::storage::editions::tests::item_fixture::{
        RetainedClaimKey, item_fixture_with_claim_identity_mismatch,
    };

    for key in [RetainedClaimKey::Derived, RetainedClaimKey::Declared] {
        let fixture = item_fixture_with_claim_identity_mismatch(key);
        fixture.install_catalogue();
        let before_scan = snapshot(&fixture.store.read().unwrap());
        let bounds = ResourceBounds::default();
        let (declared, derived) = fixture.identity_violation.unwrap();
        let expected_key = match key {
            RetainedClaimKey::Derived => derived,
            RetainedClaimKey::Declared => declared,
        };
        let claim = (declared, derived, expected_key);
        assert_identity_fault(&fixture.store.read().unwrap(), &fixture, &bounds, claim);
        assert_identity_fault(&fixture.store.write().unwrap(), &fixture, &bounds, claim);
        assert_eq!(snapshot(&fixture.store.read().unwrap()), before_scan);
        assert_isolated_identity(fixture, claim);
    }
}

fn assert_healthy(reader: &impl StoreRead, bounds: &ResourceBounds) {
    assert!(matches!(
        scan_family_faults(reader, &ScopedMemory::new(bounds), &|| Ok(())).unwrap(),
        std::ops::ControlFlow::Continue(faults) if faults.is_empty()
    ));
    assert!(matches!(
        scan_namespace_faults(reader, &[], &ScopedMemory::new(bounds), &|| Ok(())).unwrap(),
        std::ops::ControlFlow::Continue(faults) if faults.is_empty()
    ));
}

fn assert_missing_owner(
    reader: &impl StoreRead,
    fixture: &crate::derived::storage::editions::tests::item_fixture::ItemFixture,
    bounds: &ResourceBounds,
) {
    assert!(matches!(
        scan_family_faults(reader, &ScopedMemory::new(bounds), &|| Ok(())).unwrap(),
        std::ops::ControlFlow::Continue(faults) if faults.is_empty()
    ));
    let std::ops::ControlFlow::Continue(faults) =
        scan_namespace_faults(reader, &[], &ScopedMemory::new(bounds), &|| Ok(())).unwrap()
    else {
        panic!("namespace fault scan stopped");
    };
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0].namespace, fixture.source.namespace);
    assert_eq!(faults[0].generation, fixture.tables.generation());
    assert!(matches!(&*faults[0].cause,
        JournalError::Derived(DerivedError::MissingIndexRow { namespace }) if *namespace == fixture.source.namespace));
}

fn assert_original_resource(reader: &impl StoreRead) {
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let refused =
        scan_namespace_faults(reader, &[], &ScopedMemory::new(&bounds), &|| Ok(())).unwrap_err();
    assert!(
        matches!(refused, JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory, limit: 0, attempted,
    })) if attempted > 0)
    );
    assert_healthy(reader, &ResourceBounds::default());
}

#[test]
fn prior_typed_stop_propagates_through_family_and_namespace_fault_scans() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(
            scan_family_faults(&reader, &ScopedMemory::new(&bounds), &|| Ok(()))
                .unwrap()
                .is_break()
        );
        assert!(
            scan_namespace_faults(&reader, &[], &ScopedMemory::new(&bounds), &|| Ok(()))
                .unwrap()
                .is_break()
        );
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(matches!(
        outcome,
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted
    ));
}

#[test]
fn fault_isolation_borrows_large_header_metadata_on_readers_and_writers() {
    let (_directory, store, _, header) =
        crate::derived::tests::support::pending_header_catalogue(1_000);
    let bytes = precision_project_format::encode_record(&header).unwrap();
    assert!(bytes.len() > 16 * 1024);
    drop(bytes);
    drop(header);
    let reader = store.read().unwrap();
    assert_borrowed_fault_scan(&reader, false);
    drop(reader);
    let writer = store.write().unwrap();
    assert_borrowed_fault_scan(&writer, true);
}

fn assert_borrowed_fault_scan(reader: &impl StoreRead, writing: bool) {
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(16 * 1024)
        .build();
    let allocation = allocation_counter::measure(|| {
        let std::ops::ControlFlow::Continue(faults) =
            scan_namespace_faults(reader, &[], &ScopedMemory::new(&bounds), &|| Ok(())).unwrap()
        else {
            panic!("namespace fault scan stopped");
        };
        assert!(faults.is_empty(), "{faults:?}");
    });
    eprintln!(
        "writer={writing} fault_scan_allocation_peak_bytes={}",
        allocation.bytes_max
    );
    assert!(
        allocation.bytes_max <= bounds.limit(ResourceBound::PassMemory),
        "{allocation:?}"
    );
}
