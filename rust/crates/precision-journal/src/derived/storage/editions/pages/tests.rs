use std::{cell::Cell, ops::ControlFlow};

use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreWriter};

use super::super::item_key::EditionItemKeyBytes;
use super::super::resolve::read_production_facts;
use super::super::tests::{item_fixture::item_fixture, raw_tables::snapshot};
use super::{
    PagePosition, PageSource, payload_binding, read_page_source, require_items, visit_claim_page,
    visit_page,
};
use crate::derived::storage::RowKind;
use crate::{DerivedError, JournalError, NamespaceSource, PayloadPageRequest};

fn refusal() -> JournalError {
    JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassTimeBudget,
        limit: 7,
        attempted: 8,
    })
}

fn assert_refusal<T>(result: &Result<T, JournalError>) {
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
}

#[test]
fn page_source_retires_proof_grants_and_keeps_its_original_reservation() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let reader = fixture.store.read().unwrap();
    let original = snapshot(&reader);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let request: PayloadPageRequest<precision_claims::ClaimId> = PayloadPageRequest::builder()
        .namespace(fixture.source.namespace)
        .source(NamespaceSource::Observed)
        .limit(1)
        .build();

    let ControlFlow::Continue(Some(source)) = read_page_source(
        (&reader, &super::PartitionWitness::default()),
        &request,
        &memory,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("the observed source should be verifiable");
    };
    assert_eq!(source.position.location, fixture.source);
    assert_eq!(
        memory.retained_bytes(),
        32 + size_of::<PageSource<'_, '_, ResourceBounds>>() as u64
    );
    drop(source);
    assert_eq!(memory.retained_bytes(), 32);
    assert_eq!(snapshot(&reader), original);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_claim_consumer_refusal_retires_its_live_row_and_suppresses_the_binding() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let request = PayloadPageRequest::builder()
        .namespace(fixture.source.namespace)
        .source(NamespaceSource::Observed)
        .limit(usize::MAX)
        .build();
    let mut delivered = 0;
    let result = visit_claim_page(
        (&reader, &super::PartitionWitness::default()),
        &request,
        &memory,
        &|| Ok(()),
        |_| {
            assert!(
                memory.retained_bytes()
                    > 32 + size_of::<PageSource<'_, '_, ResourceBounds>>() as u64
            );
            delivered += 1;
            Err(std::io::Error::other("refused by the test consumer"))
        },
    )
    .unwrap();
    assert!(
        matches!(result, ControlFlow::Continue(Err(source)) if source.to_string() == "refused by the test consumer")
    );
    assert_eq!(delivered, 1);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_bound_continuation_reuses_only_the_partition_check_and_keeps_its_admission() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let witness = super::PartitionWitness::default();
    let namespace = fixture.source.namespace;
    let first = PayloadPageRequest::builder()
        .namespace(namespace)
        .source(NamespaceSource::Observed)
        .limit(1)
        .build();
    let page = super::claim_page_from(
        (&fixture.store.read().unwrap(), &witness),
        &first,
        &memory,
        &mut || Ok(()),
    )
    .unwrap()
    .continue_value()
    .unwrap()
    .unwrap();
    let after = page.items[0].id();
    let next = PayloadPageRequest::builder()
        .namespace(namespace)
        .source(NamespaceSource::Observed)
        .binding(page.binding)
        .after(after)
        .limit(1)
        .build();
    let reader = fixture.store.read().unwrap();
    let read = |slot: &super::PartitionWitness| {
        let checkpoints = Cell::new(0);
        let mut rows = Vec::new();
        let actual = visit_claim_page(
            (&reader, slot),
            &next,
            &memory,
            &|| {
                checkpoints.set(checkpoints.get() + 1);
                Ok(())
            },
            |claim| {
                rows.push(claim.id());
                Ok::<_, std::io::Error>(())
            },
        )
        .unwrap()
        .continue_value()
        .unwrap()
        .unwrap();
        assert_eq!(actual, Some(page.binding));
        assert_eq!(rows.len(), 1);
        assert!(rows[0] > after);
        assert_eq!(memory.retained_bytes(), 32);
        (rows, checkpoints.get())
    };
    let (observed, warm) = read(&witness);
    let (expected, cold) = read(&super::PartitionWitness::default());
    assert_eq!(observed, expected);
    assert!(warm > 0 && warm < cold);

    let checkpoints = Cell::new(0);
    let mut delivered = 0;
    assert_refusal(&visit_claim_page(
        (&reader, &witness),
        &next,
        &memory,
        &|| {
            checkpoints.set(checkpoints.get() + 1);
            if checkpoints.get() == 4 {
                Err(refusal())
            } else {
                Ok(())
            }
        },
        |_| {
            delivered += 1;
            Ok::<_, std::io::Error>(())
        },
    ));
    assert_eq!(delivered, 0);
    assert_eq!(checkpoints.get(), 4);
    let stale = PayloadPageRequest::builder()
        .namespace(namespace)
        .source(NamespaceSource::Observed)
        .binding(fixture.digest)
        .after(after)
        .limit(1)
        .build();
    assert!(matches!(
        super::claim_page_from((&reader, &witness), &stale, &memory, &mut || Ok(())),
        Err(JournalError::Derived(DerivedError::StaleCursor))
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_resumed_visitor_must_admit_its_first_row_on_its_own_account() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let namespace = fixture.source.namespace;
    let witness = super::PartitionWitness::default();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let first = PayloadPageRequest::builder()
        .namespace(namespace)
        .source(NamespaceSource::Observed)
        .limit(1)
        .build();
    let page = super::claim_page_from(
        (&fixture.store.read().unwrap(), &witness),
        &first,
        &memory,
        &mut || Ok(()),
    )
    .unwrap()
    .continue_value()
    .unwrap()
    .unwrap();
    assert_eq!(memory.retained_bytes(), 0);
    let reader = fixture.store.read().unwrap();
    let step = PayloadPageRequest::builder()
        .namespace(namespace)
        .source(NamespaceSource::Observed)
        .binding(page.binding)
        .after(page.items[0].id())
        .limit(1)
        .build();

    let limited = ResourceBounds::builder().entry_count(0).build();
    let restricted = ScopedMemory::new(&limited);
    let sibling = restricted.reserve(32).unwrap();
    let mut delivered = 0;
    let result = visit_claim_page((&reader, &witness), &step, &restricted, &|| Ok(()), |_| {
        delivered += 1;
        Ok::<_, std::io::Error>(())
    });
    assert!(
        matches!(
            result,
            Err(JournalError::Derived(DerivedError::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    limit: 0,
                    attempted: 1
                }
            )))
        ),
        "{result:?}"
    );
    assert_eq!(delivered, 0);
    assert_eq!(restricted.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(restricted.retained_bytes(), 0);

    let result = visit_claim_page((&reader, &witness), &step, &memory, &|| Ok(()), |_| {
        delivered += 1;
        Ok::<_, std::io::Error>(())
    })
    .unwrap()
    .continue_value()
    .unwrap()
    .unwrap();
    assert_eq!(result, Some(page.binding));
    assert_eq!(delivered, 1);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_missing_owner_invalidates_even_an_empty_evidence_continuation_after_a_commit() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let witness = super::PartitionWitness::default();
    let namespace = fixture.source.namespace;
    let first = PayloadPageRequest::builder()
        .namespace(namespace)
        .source(NamespaceSource::Observed)
        .limit(1)
        .build();
    let retained = fixture.store.read().unwrap();
    let read = |reader: &<precision_store_redb::RedbStore as Store>::Reader,
                request: &PayloadPageRequest<usize>| {
        super::ordinal_page_from(
            (reader, &witness),
            request,
            RowKind::Read,
            crate::NamespaceEvidence::Read,
            &memory,
            &mut || Ok(()),
        )
    };
    let page = read(&retained, &first)
        .unwrap()
        .continue_value()
        .unwrap()
        .unwrap();
    assert_eq!(page.items.len(), 1);
    let next = PayloadPageRequest::builder()
        .namespace(namespace)
        .source(NamespaceSource::Observed)
        .binding(page.binding)
        .after(page.items[0].0)
        .limit(1)
        .build();
    let mut writer = fixture.store.write().unwrap();
    writer
        .delete(fixture.tables.owners().unwrap(), &fixture.claim_owner)
        .unwrap();
    writer.commit().unwrap();
    let latest = fixture.store.read().unwrap();
    assert!(matches!(
        read(&latest, &next),
        Err(JournalError::Derived(DerivedError::MissingIndexRow { namespace: observed }))
            if observed == namespace
    ));
    let old = read(&retained, &next)
        .unwrap()
        .continue_value()
        .unwrap()
        .unwrap();
    assert_eq!(old.binding, page.binding);
    assert_eq!(old.items.len(), 0);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn source_validation_and_binding_preserve_the_original_checkpoint_and_live_sibling() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let original = snapshot(&reader);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let ControlFlow::Continue(resolved) = read_production_facts(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        NamespaceSource::Observed,
        &memory,
    )
    .unwrap() else {
        panic!("source resolution stopped")
    };
    let resolved = resolved.unwrap();
    let position = PagePosition {
        location: resolved.location,
        generation: resolved.generation,
    };
    let measures = resolved.measures.measures();
    let digest = resolved.measures.content_digest();
    let retained = memory.retained_bytes();
    let mut checks = 0;
    assert_refusal(
        &require_items(&reader, position, measures, &memory, &mut || {
            checks += 1;
            if checks == 4 { Err(refusal()) } else { Ok(()) }
        })
        .map(|_| ()),
    );
    assert_eq!(checks, 4);
    assert_eq!(memory.retained_bytes(), retained);
    assert!(matches!(
        require_items(&reader, position, measures, &memory, &mut || Ok(())).unwrap(),
        ControlFlow::Continue(())
    ));
    let mut checks = 0;
    assert_refusal(
        &payload_binding(
            position,
            digest,
            NamespaceSource::Observed,
            fixture.digest,
            &memory,
            &mut || {
                checks += 1;
                if checks == 5 { Err(refusal()) } else { Ok(()) }
            },
        )
        .map(|_| ()),
    );
    assert_eq!(
        checks, 5,
        "canonical binding fragments must use the original checkpoint"
    );
    assert_eq!(memory.retained_bytes(), retained);
    let ControlFlow::Continue(binding) = payload_binding(
        position,
        digest,
        NamespaceSource::Observed,
        fixture.digest,
        &memory,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("payload binding stopped")
    };
    let ControlFlow::Continue(repeated) = payload_binding(
        position,
        digest,
        NamespaceSource::Observed,
        fixture.digest,
        &memory,
        &mut || Ok(()),
    )
    .unwrap() else {
        panic!("payload binding stopped")
    };
    assert_eq!(binding, repeated);
    assert_eq!(snapshot(&reader), original);
    drop(resolved);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn payload_cursors_keep_existing_numbers_and_distinguish_large_family_generations() {
    use std::num::NonZeroU64;

    use precision_binary_model::InputIdentity;
    use precision_project_format::encode_identity;
    use serde_json::json;

    use super::super::binding_integer::BindingInteger;
    use crate::schema::FamilyGeneration;

    let fixture = item_fixture();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let incarnation = InputIdentity::of_content(b"catalogue");
    let source = NamespaceSource::Observed;
    let largest_safe = u64::try_from(precision_decimal_integer::MAX_SAFE_JSON_INTEGER).unwrap();
    for (generation, token) in [
        (1, json!(1)),
        (largest_safe, json!(largest_safe)),
        (largest_safe + 1, json!("9007199254740992")),
        (largest_safe + 2, json!("9007199254740993")),
        (u64::MAX, json!("18446744073709551615")),
    ] {
        let position = PagePosition {
            location: fixture.source,
            generation: FamilyGeneration::new(NonZeroU64::new(generation).unwrap()),
        };
        assert_eq!(
            serde_json::to_value(BindingInteger::new(generation)).unwrap(),
            token
        );
        let expected = json!({
            "namespace": fixture.source.namespace,
            "source": source,
            "content": fixture.digest,
            "generation": token,
            "incarnation": incarnation,
        });
        let binding = payload_binding(
            position,
            fixture.digest,
            source,
            incarnation,
            &memory,
            &mut || Ok(()),
        )
        .unwrap()
        .continue_value()
        .expect("payload binding completes");
        assert_eq!(
            binding,
            InputIdentity::of_content(&encode_identity(&expected).unwrap())
        );
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn a_stop_after_actual_payload_delivery_prevents_further_delivery_and_preserves_original_rows() {
    let fixture = item_fixture();
    let reader = fixture.store.read().unwrap();
    let original = snapshot(&reader);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let ControlFlow::Continue(resolved) = read_production_facts(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        NamespaceSource::Observed,
        &memory,
    )
    .unwrap() else {
        panic!("source resolution stopped")
    };
    let resolved = resolved.unwrap();
    let position = PagePosition {
        location: resolved.location,
        generation: resolved.generation,
    };
    let retained = memory.retained_bytes();
    let start = EditionItemKeyBytes::new(fixture.source, RowKind::Claim, &[0; 32]).unwrap();
    let request: PayloadPageRequest<precision_claims::ClaimId> = PayloadPageRequest::builder()
        .namespace(fixture.source.namespace)
        .source(NamespaceSource::Observed)
        .limit(usize::MAX)
        .build();
    let delivered = Cell::new(0);
    assert_refusal(&visit_page(
        &reader,
        &position,
        &start,
        &request,
        &memory,
        &mut || {
            if delivered.get() == 0 {
                Ok(())
            } else {
                Err(refusal())
            }
        },
        |key, bytes| {
            assert_eq!(key.kind(), RowKind::Claim);
            assert_ne!(bytes.len(), 0);
            delivered.set(delivered.get() + 1);
            Ok(ControlFlow::Continue(()))
        },
    ));
    assert_eq!(delivered.get(), 1);
    assert_eq!(memory.retained_bytes(), retained);
    let mut delivered = 0;
    let std::ops::ControlFlow::Continue(()) = visit_page(
        &reader,
        &position,
        &start,
        &request,
        &memory,
        &mut || Ok(()),
        |_, _| {
            delivered += 1;
            Ok(ControlFlow::Continue(()))
        },
    )
    .unwrap() else {
        panic!("page visitation stopped");
    };
    assert_eq!(delivered, fixture.counts.claims);
    assert_eq!(snapshot(&reader), original);
    drop(resolved);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
