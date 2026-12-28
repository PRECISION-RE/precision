use std::cell::Cell;
use std::ops::ControlFlow;

use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{ClaimId, Element, NamespaceId};
use precision_project_format::encode_identity;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;

use super::*;
use crate::derived::FamilyTables;
use crate::derived::storage::editions::identity::EditionIdentity;
use crate::derived::storage::editions::index_key::EditionIndexKey;
use crate::derived::storage::editions::tests::index_fixture::{claim_item_key, expected_keys};
use crate::derived::tests::support::RecordingAdmission;
use crate::schema::FamilyGeneration;

fn fixture() -> (EditionLocation, ClaimId, Element) {
    (
        EditionLocation {
            namespace: NamespaceId::new(InputIdentity::of_content(b"index source namespace")),
            edition: EditionIdentity::new(InputIdentity::of_content(b"complete producing binding")),
        },
        ClaimId::from_digest([7; 32]),
        Element::new(
            InputIdentity::of_content(b"input"),
            StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
        ),
    )
}

#[test]
fn lookup_keys_retain_exact_storage_without_an_intermediate_element_buffer() {
    let (source, claim, element) = fixture();
    let (expected_owner, expected_element) = expected_keys(source, claim, &element);
    let admission = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let owner_heap = allocation_counter::measure(|| {
        let owner = ReservedIndexKey::owner(source, claim, &memory).unwrap();
        assert_eq!(owner.as_slice(), expected_owner);
        assert_eq!(owner.encoded_element(), None);
    });
    assert_eq!(owner_heap.count_total, 0, "{owner_heap:?}");
    let owner = ReservedIndexKey::owner(source, claim, &memory).unwrap();
    let retained_owner = memory.retained_bytes();
    let mut prepared = None;
    let element_heap = allocation_counter::measure(|| {
        prepared = Some(ReservedIndexKey::element(source, claim, &element, &memory).unwrap());
    });
    let prepared = prepared.unwrap();
    assert_eq!(prepared.as_slice(), expected_element);
    assert_eq!(element_heap.count_total, 1, "{element_heap:?}");
    assert_eq!(
        element_heap.bytes_max,
        expected_element.len() as u64,
        "{element_heap:?}"
    );
    let IndexKeyBytes::Element { bytes, .. } = &prepared.bytes else {
        panic!("not an element key")
    };
    assert_eq!(bytes.capacity(), bytes.len());
    EditionIndexKey::element(
        prepared.as_slice(),
        EditionSourceKey::Location(&source),
        prepared.encoded_element().unwrap(),
    )
    .unwrap()
    .require_claim(claim)
    .unwrap();
    assert_eq!(
        memory.retained_bytes(),
        retained_owner + size_of_val(&prepared) as u64 + expected_element.len() as u64
    );
    eprintln!(
        "index_key_workspace_peak_bytes={} element_key_bytes={} element_key_heap_peak_bytes={}",
        admission.peak.get(),
        expected_element.len(),
        element_heap.bytes_max
    );
    drop(prepared);
    assert_eq!(memory.retained_bytes(), retained_owner);
    drop(owner);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_nonfitting_element_key_refuses_before_allocating_and_preserves_sibling_grants() {
    let (source, claim, element) = fixture();
    let roomy = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&roomy);
    let sibling = memory.reserve(32).unwrap();
    let owner = ReservedIndexKey::owner(source, claim, &memory).unwrap();
    drop(ReservedIndexKey::element(source, claim, &element, &memory).unwrap());
    let peak = roomy.peak.get();
    drop(owner);
    drop(sibling);
    for limit in [peak - 1, peak] {
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder().pass_memory_bytes(limit).build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let owner = ReservedIndexKey::owner(source, claim, &memory).unwrap();
        let retained = memory.retained_bytes();
        if limit < peak {
            let heap = allocation_counter::measure(|| {
                assert!(
                    matches!(ReservedIndexKey::element(source, claim, &element, &memory),
                    Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory, limit: actual_limit, attempted,
                    })) if actual_limit == limit && attempted == peak)
                );
            });
            assert_eq!(heap.count_total, 0, "{heap:?}");
        } else {
            drop(ReservedIndexKey::element(source, claim, &element, &memory).unwrap());
        }
        assert_eq!(memory.retained_bytes(), retained);
        drop(owner);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

fn read_both_indexes(
    reader: &impl StoreRead,
    tables: &FamilyTables,
    source: EditionLocation,
    claim: ClaimId,
    element: &Element,
    memory: &ScopedMemory<'_, ResourceBounds>,
) {
    let owner = ReservedIndexKey::owner(source, claim, memory).unwrap();
    let index = ReservedIndexKey::element(source, claim, element, memory).unwrap();
    let retained = memory.retained_bytes();
    for (table, key, encoded) in [
        (tables.owners().unwrap(), owner.as_slice(), None),
        (
            tables.elements().unwrap(),
            index.as_slice(),
            index.encoded_element(),
        ),
    ] {
        let mut found = false;
        reader
            .visit(table, key, &mut |actual, value| {
                assert_eq!(actual, key);
                let parsed = match encoded {
                    Some(element) => EditionIndexKey::element(
                        actual,
                        EditionSourceKey::Location(&source),
                        element,
                    ),
                    None => EditionIndexKey::owner(actual, EditionSourceKey::Location(&source)),
                }
                .unwrap();
                parsed.require_claim(claim).unwrap();
                EditionIndexKey::require_empty_value(value).unwrap();
                assert_eq!(memory.retained_bytes(), retained);
                found = true;
                ControlFlow::Continue(())
            })
            .unwrap();
        assert!(found);
    }
}

/// Expects the validation and the row visitor to refuse an element index row that carries one byte.
fn assert_nonempty_element_is_refused(
    writer: &impl StoreRead,
    tables: &FamilyTables,
    (source, claim): (EditionLocation, ClaimId),
    element: &Element,
    memory: &ScopedMemory<'_, ResourceBounds>,
) {
    let failure = super::super::index_validation::validate_indexes(
        writer,
        tables,
        EditionSourceKey::Location(&source),
        claim.digest(),
        element,
        memory,
    )
    .unwrap_err();
    let crate::JournalError::Derived(DerivedError::StoredRow(cause)) = failure else {
        panic!("unexpected index refusal: {failure:?}");
    };
    assert!(matches!(
        cause.downcast_ref::<EditionIndexKeyError>(),
        Some(EditionIndexKeyError::NonemptyValue { actual: 1 })
    ));
    let prepared = ReservedIndexKey::element(source, claim, element, memory).unwrap();
    let mut refused = false;
    writer
        .visit(
            tables.elements().unwrap(),
            prepared.as_slice(),
            &mut |key, value| {
                EditionIndexKey::element(
                    key,
                    EditionSourceKey::Location(&source),
                    prepared.encoded_element().unwrap(),
                )
                .unwrap()
                .require_claim(claim)
                .unwrap();
                assert!(matches!(
                    EditionIndexKey::require_empty_value(value),
                    Err(EditionIndexKeyError::NonemptyValue { actual: 1 })
                ));
                refused = true;
                ControlFlow::Continue(())
            },
        )
        .unwrap();
    assert!(refused);
}

#[test]
fn actual_readers_and_writers_lookup_both_indexes_with_live_key_admission() {
    let (source, claim, element) = fixture();
    let (owner, index) = expected_keys(source, claim, &element);
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("index-source.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let mut writer = store.write().unwrap();
    writer.put(tables.owners().unwrap(), &owner, &[]).unwrap();
    writer.put(tables.elements().unwrap(), &index, &[]).unwrap();
    let mut item = claim_item_key(source, claim);
    let opaque = b"deliberately opaque claim value";
    writer.put(tables.items().unwrap(), &item, opaque).unwrap();
    writer.commit().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let reader = store.read().unwrap();
    read_both_indexes(&reader, &tables, source, claim, &element, &memory);
    let (actual_source, actual_owner) = EditionIndexKey::read_owner(&owner).unwrap();
    assert_eq!(
        super::super::index_validation::require_indexed_item(
            &reader,
            &tables,
            actual_source,
            actual_owner.claim(),
            &memory,
        )
        .unwrap(),
        opaque.len() as u64
    );
    assert_eq!(
        super::super::index_validation::validate_indexes(
            &reader,
            &tables,
            EditionSourceKey::Location(&source),
            claim.digest(),
            &element,
            &memory,
        )
        .unwrap(),
        (owner.len() + index.len()) as u64
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(reader);
    let mut writer = store.write().unwrap();
    read_both_indexes(&writer, &tables, source, claim, &element, &memory);
    let (actual_source, actual_element, encoded) = EditionIndexKey::read_element(&index).unwrap();
    assert_eq!(encoded, encode_identity(&element).unwrap());
    assert_eq!(
        super::super::index_validation::require_indexed_item(
            &writer,
            &tables,
            actual_source,
            actual_element.claim(),
            &memory,
        )
        .unwrap(),
        opaque.len() as u64
    );
    assert_eq!(
        super::super::index_validation::validate_indexes(
            &writer,
            &tables,
            EditionSourceKey::Location(&source),
            claim.digest(),
            &element,
            &memory,
        )
        .unwrap(),
        (owner.len() + index.len()) as u64
    );
    writer
        .put(tables.elements().unwrap(), &index, b"x")
        .unwrap();
    assert_nonempty_element_is_refused(&writer, &tables, (source, claim), &element, &memory);
    writer.delete(tables.owners().unwrap(), &owner).unwrap();
    assert!(matches!(
        super::super::index_validation::validate_indexes(
            &writer, &tables, EditionSourceKey::Location(&source), claim.digest(), &element, &memory,
        ),
        Err(crate::JournalError::Derived(DerivedError::MissingIndexRow { namespace }))
            if namespace == source.namespace
    ));
    writer.delete(tables.items().unwrap(), &item).unwrap();
    item[64] = 2;
    writer.put(tables.items().unwrap(), &item, opaque).unwrap();
    assert!(matches!(
        super::super::index_validation::require_indexed_item(
            &writer,
            &tables,
            actual_source,
            actual_element.claim(),
            &memory,
        ),
        Err(crate::JournalError::Derived(DerivedError::UnaccountedIndexRow { namespace }))
            if namespace == source.namespace
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
