use std::{
    cell::{Cell, RefCell},
    error::Error,
};

use precision_project_format::encode_record;
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;
use precision_wire_model::SourceFailureClass;

use super::*;
use crate::derived::FamilyTables;
use crate::derived::storage::stored_row::ClaimReadResult;
use crate::derived::tests::support::RecordingAdmission;
use crate::schema::FamilyGeneration;

use crate::derived::storage::editions::claim_fixtures;

const WORKSPACE_BYTES: u64 = 16 * 1024;
const LOWERED_WORKSPACE_BYTES: u64 = 4 * 1024;

#[test]
fn opening_claim_evidence_checks_deadline_before_workspace() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    let claim = claim_fixtures::identity::golden_claim();
    let bytes = encode_record(&claim).unwrap();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::builder().pass_memory_bytes(0).build(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let id = claim.id();
    for candidate in [None, Some((id.digest(), std::slice::from_ref(&claim)))] {
        let calls = Cell::new(0);
        let checkpoint = || {
            calls.set(calls.get() + 1);
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 0,
                    attempted: 1,
                },
            ))
        };
        let result = open_validated_claim(&bytes, candidate, &memory, &checkpoint);
        assert!(matches!(
            result,
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 0,
                    attempted: 1,
                }
            ))
        ));
        assert_eq!(calls.get(), 1);
        assert_eq!(admission.peak.get(), 0);
        calls.set(0);
        let candidates = candidate.map_or(&[][..], |(_, candidates)| candidates);
        let result = RefCell::new(ClaimReadResult::default());
        let read = read_validated_claim_id(
            &bytes,
            id.digest(),
            candidates,
            &memory,
            &checkpoint,
            &result,
        )
        .map_err(|_| result.into_inner().into_error());
        assert!(matches!(
            read,
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 0,
                    attempted: 1,
                }
            ))
        ));
        assert_eq!(calls.get(), 1);
        assert_eq!(admission.peak.get(), 0);
    }
}

#[test]
fn checked_claim_comparisons_reuse_identity_and_element_bytes_after_validation() {
    let claim = claim_fixtures::identity::golden_claim();
    let bytes = encode_record(&claim).unwrap();
    let expected = precision_project_format::encode_identity(&claim.content().element()).unwrap();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::default(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let checkpoint = || Ok(());
    let ControlFlow::Continue(row) = open_checked_claim(&bytes, &memory, &checkpoint).unwrap()
    else {
        panic!("canonical Claim stopped before typed replay");
    };
    let open_peak = admission.peak.replace(memory.retained_bytes());
    assert_eq!(
        read_verified_keys(&row).unwrap(),
        ControlFlow::Continue((claim.id(), claim.content().element()))
    );
    let typed_peak = admission.peak.replace(memory.retained_bytes());
    let ControlFlow::Continue(facts) = read_claim_checked(&bytes, &memory, &checkpoint).unwrap()
    else {
        panic!("canonical Claim stopped before handing off its keys");
    };
    assert_eq!(
        (facts.id(), facts.element()),
        (claim.id(), claim.content().element())
    );
    drop(facts);
    let handed_off_peak = admission.peak.replace(memory.retained_bytes());
    assert!(
        handed_off_peak < typed_peak,
        "handoff {handed_off_peak}, replay {typed_peak}"
    );
    let ControlFlow::Continue(verified) =
        open_validated_claim(&bytes, None, &memory, &checkpoint).unwrap()
    else {
        panic!("canonical Claim stopped before its fields were borrowed");
    };
    admission.peak.set(memory.retained_bytes());
    assert_eq!(verified.id().unwrap(), ControlFlow::Continue(claim.id()));
    assert_eq!(
        verified.matches_element(&expected).unwrap(),
        ControlFlow::Continue(true)
    );
    assert_eq!(
        verified.matches_element(b"{}").unwrap(),
        ControlFlow::Continue(false)
    );
    let verified_peak = admission.peak.get();
    assert!(verified_peak <= WORKSPACE_BYTES && verified_peak < typed_peak);
    eprintln!(
        "claim_open_peak={open_peak} typed_keys_peak={typed_peak} handed_off_keys_peak={handed_off_peak} verified_fields_peak={verified_peak}"
    );
    drop(verified);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn submitted_claim_facts_require_an_exact_canonical_record_match() {
    let claim = claim_fixtures::identity::golden_claim();
    let bytes = encode_record(&claim).unwrap();
    let candidates = std::slice::from_ref(&claim);
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(WORKSPACE_BYTES)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let result =
        read_item_claim_checked(&bytes, claim.id().digest(), candidates, &memory, &|| Ok(()));
    let ControlFlow::Continue(facts) = result.unwrap() else {
        panic!("canonical claim stopped")
    };
    assert_eq!(facts.id(), claim.id());
    assert_eq!(facts.element(), claim.content().element());
    drop(facts);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let alternate = [b" ".as_slice(), bytes.as_slice()].concat();
    assert!(matches!(
        read_item_claim_checked(
            &alternate,
            claim.id().digest(),
            candidates,
            &memory,
            &|| Ok(())
        ),
        Err(JournalError::Derived(DerivedError::NonCanonical))
    ));
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn index_coordinates_cover_the_exact_stored_element_and_original_identifier() {
    let claim = claim_fixtures::identity::golden_claim();
    let bytes = encode_record(&claim).unwrap();
    let expected = precision_project_format::encode_identity(&claim.content().element()).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let checkpoint = || Ok(());
    let id = claim.id();
    let different = [0_u8; 32];
    for (digest, matches) in [(id.digest(), true), (&different, false)] {
        let result =
            read_claim_index_checked(&bytes, digest, &[], &memory, &checkpoint, 0).unwrap();
        let ControlFlow::Continue((agrees, Some(ClaimIndexElement::Stored(span)))) = result else {
            panic!("the proven element must retain its original source span");
        };
        assert_eq!(agrees, matches);
        assert_eq!(&bytes[span], expected);
        assert_eq!(memory.retained_bytes(), 32);
    }
    let exact = |digest, element| {
        crate::derived::storage::stored_row::read_checked_claim_index(
            &bytes,
            digest,
            &memory,
            &checkpoint,
            0,
            ClaimIndexRead::Reverse { element },
        )
        .unwrap()
    };
    assert!(
        matches!(exact(id.digest(), true), ControlFlow::Continue((true, Some(span)))
        if bytes.get(span.clone()) == Some(expected.as_slice()))
    );
    assert!(matches!(
        exact(&different, true),
        ControlFlow::Continue((false, None))
    ));
    assert!(matches!(
        exact(id.digest(), false),
        ControlFlow::Continue((true, None))
    ));
    assert_eq!(memory.retained_bytes(), 32);
    assert_terminal_refusal(&bytes, id.digest(), &memory);
    let candidates = std::slice::from_ref(&claim);
    let result =
        read_claim_index_checked(&bytes, id.digest(), candidates, &memory, &checkpoint, 0).unwrap();
    assert!(
        matches!(result, ControlFlow::Continue((true, Some(ClaimIndexElement::Typed(element))))
        if element == claim.content().element())
    );
    let alternate = [b" ".as_slice(), bytes.as_slice()].concat();
    assert!(matches!(
        read_claim_index_checked(&alternate, id.digest(), candidates, &memory, &checkpoint, 0),
        Err(JournalError::Derived(DerivedError::NonCanonical))
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

fn assert_terminal_refusal(
    bytes: &[u8],
    digest: &[u8; 32],
    memory: &ScopedMemory<'_, ResourceBounds>,
) {
    let calls = Cell::new(0);
    let count = || {
        calls.set(calls.get() + 1);
        Ok(())
    };
    assert!(
        read_claim_index_checked(bytes, digest, &[], memory, &count, 0)
            .unwrap()
            .is_continue()
    );
    let terminal = calls.replace(0);
    assert!(terminal > 1);
    let Err(failure) = read_claim_index_checked(
        bytes,
        digest,
        &[],
        memory,
        &|| {
            count()?;
            if calls.get() == terminal {
                Err(JournalError::ResourceAdmission(
                    precision_resource_bounds::ResourceBoundError::LimitReached {
                        bound: precision_resource_bounds::ResourceBound::PassTimeBudget,
                        limit: 0,
                        attempted: 1,
                    },
                ))
            } else {
                Ok(())
            }
        },
        0,
    ) else {
        panic!("the original terminal checkpoint must reject the index projection");
    };
    assert!(matches!(
        failure,
        JournalError::ResourceAdmission(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::PassTimeBudget,
                limit: 0,
                attempted: 1,
            }
        )
    ));
    assert_eq!(calls.get(), terminal);
    assert_eq!(memory.retained_bytes(), 32);
}

#[test]
fn checked_claim_preserves_the_original_checkpoint_refusal() {
    let claim = crate::derived::storage::editions::tests::item_fixture::large_comment_claim();
    let bytes = encode_record(&claim).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let calls = Cell::new(0);
    let failure = read_claim_checked(&bytes, &memory, &|| {
        calls.set(calls.get() + 1);
        Err(JournalError::ResourceAdmission(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::PassTimeBudget,
                limit: 0,
                attempted: 1,
            },
        ))
    })
    .unwrap_err();
    assert!(matches!(
        failure,
        JournalError::ResourceAdmission(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::PassTimeBudget,
                limit: 0,
                attempted: 1,
            }
        )
    ));
    assert_eq!(calls.get(), 1);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn checked_claim_keeps_a_late_checkpoint_cause_in_the_original_account() {
    let bounds = ResourceBounds::default();
    let fixture = claim_fixtures::identity::golden_claim();
    let content = fixture.content();
    let element = Element::Type {
        type_id: precision_types::TypeId::from_digest([3; 32]),
    };
    let claim = Claim::new(
        precision_claims::ClaimContent::builder()
            .bounds(&bounds)
            .element(element)
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build()
            .unwrap(),
    );
    let bytes = encode_record(&claim).unwrap();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let calls = Cell::new(0_usize);
    let fail_at = Cell::new(None);
    let checkpoint = || {
        let current = calls.get() + 1;
        calls.set(current);
        if fail_at.get() == Some(current) {
            Err(JournalError::ResourceAdmission(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::PassTimeBudget,
                    limit: 0,
                    attempted: 1,
                },
            ))
        } else {
            Ok(())
        }
    };
    let ControlFlow::Continue(row) =
        open_stored_checked::<Claim, _>(&bytes, &memory, &checkpoint).unwrap()
    else {
        panic!("canonical claim stopped")
    };
    assert_eq!(
        read_verified_keys(&row).unwrap(),
        ControlFlow::Continue((claim.id(), element))
    );
    let ControlFlow::Continue(detached) = read_claim_checked(&bytes, &memory, &checkpoint).unwrap()
    else {
        panic!("checked type Claim stopped");
    };
    assert_eq!(detached.element(), element);
    drop(detached);
    let target = calls.get() + 2;
    fail_at.set(Some(target));
    let failure = read_verified_keys(&row).unwrap_err();
    assert!(matches!(
        failure,
        JournalError::ResourceAdmission(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::PassTimeBudget,
                limit: 0,
                attempted: 1,
            }
        )
    ));
    assert_eq!(calls.get(), target);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn large_claim_source_validation_avoids_the_owned_claim_allocation() {
    let claim = crate::derived::storage::editions::tests::item_fixture::large_comment_claim();
    let bytes = encode_record(&claim).unwrap();
    assert!(bytes.len() as u64 > WORKSPACE_BYTES);
    let fixture = crate::derived::storage::editions::tests::item_fixture::item_fixture();
    let key = crate::derived::storage::editions::tests::index_fixture::claim_item_key(
        fixture.source,
        claim.id(),
    );
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(fixture.tables.items().unwrap(), &key, &bytes)
        .unwrap();
    writer.commit().unwrap();
    let reader = fixture.store.read().unwrap();
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(WORKSPACE_BYTES)
        .build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut facts = None;
    let mut borrowed = None;
    reader
        .visit(fixture.tables.items().unwrap(), &key, &mut |_, value| {
            borrowed = Some(allocation_counter::measure(|| {
                let ControlFlow::Continue(claim) =
                    read_claim_checked(value, &memory, &|| Ok(())).unwrap()
                else {
                    panic!("unexpected stop")
                };
                facts = Some(claim);
            }));
            ControlFlow::Continue(())
        })
        .unwrap();
    let borrowed = borrowed.unwrap();
    assert_eq!(facts.as_ref().unwrap().id(), claim.id());
    assert!(borrowed.bytes_max <= WORKSPACE_BYTES, "{borrowed:?}");
    let mut owned = None;
    let mut materialized = None;
    reader
        .visit(fixture.tables.items().unwrap(), &key, &mut |_, value| {
            materialized = Some(allocation_counter::measure(|| {
                owned = Some(
                    precision_project_format::decode_record::<precision_claims::Claim>(value)
                        .unwrap(),
                );
            }));
            ControlFlow::Continue(())
        })
        .unwrap();
    let materialized = materialized.unwrap();
    assert!(materialized.bytes_max > WORKSPACE_BYTES, "{materialized:?}");
    assert_eq!(owned.as_ref().unwrap().id(), claim.id());
    drop(facts);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn stored_claim_model_refusal_keeps_the_original_lowered_account_and_releases_its_fixed_result() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    let cases = claim_fixtures::identity::identity_claims();
    let bytes = encode_record(&cases[0].0).unwrap();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::builder()
            .pass_memory_bytes(LOWERED_WORKSPACE_BYTES)
            .build(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let caller_bytes = (size_of::<
        Option<
            Result<ControlFlow<(), ReservedClaimFacts<'_, '_, RecordingAdmission>>, JournalError>,
        >,
    >() + size_of::<MemoryReservation<'_, '_, RecordingAdmission>>()) as u64;
    let caller = memory.reserve(caller_bytes).unwrap();
    let failure = read_claim_checked(&bytes, &memory, &|| Ok(())).unwrap_err();
    assert!(
        matches!(failure, JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory, limit: LOWERED_WORKSPACE_BYTES, attempted
    })) if attempted > LOWERED_WORKSPACE_BYTES)
    );
    assert_eq!(memory.retained_bytes(), 32 + caller_bytes);
    drop(caller);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn stored_claim_facts_survive_reader_and_writer_guards_with_only_the_fixed_result_grant() {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("claim-source.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let cases = claim_fixtures::identity::identity_claims();
    let mut writer = store.write().unwrap();
    for (index, (claim, expected)) in cases.iter().enumerate() {
        assert_eq!(claim.id().to_string(), *expected);
        writer
            .put(
                tables.items().unwrap(),
                &(index as u64).to_be_bytes(),
                &encode_record(claim).unwrap(),
            )
            .unwrap();
    }
    writer.commit().unwrap();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(store.write().unwrap())
        } else {
            Box::new(store.read().unwrap())
        };
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder()
                .pass_memory_bytes(WORKSPACE_BYTES)
                .build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let caller_bytes = (size_of::<
            Option<
                Result<
                    ControlFlow<(), ReservedClaimFacts<'_, '_, RecordingAdmission>>,
                    JournalError,
                >,
            >,
        >() + size_of::<MemoryReservation<'_, '_, RecordingAdmission>>())
            as u64;
        let caller = memory.reserve(caller_bytes).unwrap();
        for (index, (claim, _)) in cases.iter().enumerate() {
            let mut prepared = None;
            let mut model_peak = 0;
            reader
                .visit(
                    tables.items().unwrap(),
                    &(index as u64).to_be_bytes(),
                    &mut |_, value| {
                        let measured = allocation_counter::measure(|| {
                            prepared = Some(read_claim_checked(value, &memory, &|| Ok(())));
                        });
                        model_peak = measured.bytes_max;
                        ControlFlow::Continue(())
                    },
                )
                .unwrap();
            let ControlFlow::Continue(prepared) = prepared.unwrap().unwrap() else {
                panic!("unexpected stop")
            };
            assert_eq!(prepared.id(), claim.id());
            assert_eq!(prepared.element(), claim.content().element());
            assert_eq!(
                memory.retained_bytes(),
                32 + caller_bytes
                    + size_of::<ReservedClaimFacts<'_, '_, RecordingAdmission>>() as u64
            );
            assert!(model_peak <= 4096 - 32, "model heap {model_peak}");
            let mut found = 0;
            reader
                .visit(
                    tables.items().unwrap(),
                    &(index as u64).to_be_bytes(),
                    &mut |_, _| {
                        found += 1;
                        ControlFlow::Continue(())
                    },
                )
                .unwrap();
            assert_eq!(found, 1);
            drop(prepared);
            assert_eq!(memory.retained_bytes(), 32 + caller_bytes);
        }
        eprintln!(
            "claim_fixed_result_bytes={} workspace_peak_bytes={} writer={writing}",
            size_of::<ReservedClaimFacts<'_, '_, RecordingAdmission>>(),
            admission.peak.get()
        );
        drop(caller);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

/// Messages of `error` and of every cause below it.
fn causes(mut error: &(dyn Error + 'static)) -> Vec<String> {
    let mut messages = vec![error.to_string()];
    while let Some(cause) = error.source() {
        messages.push(cause.to_string());
        error = cause;
    }
    messages
}

#[test]
fn original_stored_claim_identity_and_canonicality_refusals_survive_the_fixed_consumer() {
    let cases = claim_fixtures::identity::identity_claims();
    let original = &cases[0].0;
    let other = &cases[1].0;
    let bytes = encode_record(original).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let alternate = [b" ".as_slice(), bytes.as_slice()].concat();
    assert!(matches!(
        read_claim_checked(&alternate, &memory, &|| Ok(())),
        Err(JournalError::Derived(DerivedError::NonCanonical))
    ));

    let mut wrong = serde_json::to_value(original).unwrap();
    let reordered = format!(
        r#"{{"id":{},"status":{},"content":{}}}"#,
        wrong["id"], wrong["status"], wrong["content"]
    );
    assert!(matches!(
        read_claim_checked(reordered.as_bytes(), &memory, &|| Ok(())),
        Err(JournalError::Derived(DerivedError::NonCanonical))
    ));
    wrong["id"] = serde_json::to_value(other.id()).unwrap();
    let mut invalid_status = serde_json::to_value(original).unwrap();
    invalid_status["status"] = serde_json::Value::Bool(false);
    let status_only = encode_record(&invalid_status).unwrap();
    invalid_status["id"] = wrong["id"].clone();
    let status_and_identity = encode_record(&invalid_status).unwrap();
    let status_only = read_claim_checked(&status_only, &memory, &|| Ok(())).unwrap_err();
    let status_and_identity =
        read_claim_checked(&status_and_identity, &memory, &|| Ok(())).unwrap_err();
    assert!(matches!(
        &status_and_identity,
        JournalError::Derived(DerivedError::InitialStoredModelInspection {
            classification: SourceFailureClass::SemanticRejection,
            ..
        })
    ));
    assert_eq!(causes(&status_and_identity), causes(&status_only));
    drop((status_only, status_and_identity));

    let wrong = precision_project_format::encode_record(&wrong).unwrap();
    let refused = read_claim_checked(&wrong, &memory, &|| Ok(())).unwrap_err();
    let mut cause: &(dyn std::error::Error + 'static) = &refused;
    loop {
        if let Some(error) = cause.downcast_ref::<precision_claims::ClaimError>() {
            assert_eq!(
                *error,
                precision_claims::ClaimError::IdMismatch {
                    declared: other.id(),
                    derived: original.id()
                }
            );
            break;
        }
        cause = cause
            .source()
            .expect("the original typed identity refusal remains walkable");
    }
    assert!(
        memory.retained_bytes() > 32,
        "the live error retains its original cause"
    );
    drop(refused);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn detached_content_emission_preserves_nested_canonicality_and_normalization() {
    use precision_claims::{
        ClaimContent, DataTypeAssertion, FactValue, ImageAnchor, PrototypeAssertion,
    };
    use precision_types::TypeId;
    use serde_json::{Value, json};

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let claim = claim_fixtures::identity::golden_claim();
    let original = serde_json::to_value(&claim).unwrap();
    let anchor = ImageAnchor::builder()
        .input(claim_fixtures::inputs::current_input())
        .stage(precision_binary_model::ImageStage::RuntimeImage)
        .build();
    assert!(anchor.matches(claim.content().element()));
    let content = claim.content();
    let type_id = TypeId::from_digest([1; 32]);
    let assigned = Claim::new(
        ClaimContent::builder()
            .bounds(&bounds)
            .element(content.element())
            .value(FactValue::DataType {
                assertion: DataTypeAssertion::Type { type_id },
            })
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build()
            .unwrap(),
    );
    let mut wrapped = serde_json::to_value(&assigned).unwrap();
    wrapped["content"]["value"] = serde_json::to_value(FactValue::DataType {
        assertion: DataTypeAssertion::Prototype {
            assertion: PrototypeAssertion::Type { type_id },
        },
    })
    .unwrap();

    let mut alternatives = vec![encode_record(&wrapped).unwrap()];
    let escaped = String::from_utf8(encode_record(&claim).unwrap()).unwrap();
    assert!(escaped.contains("WinMain"));
    alternatives.push(escaped.replace("WinMain", "W\\u0069nMain").into_bytes());
    for (name, value) in [
        ("detail", Value::Null),
        ("decision", Value::Null),
        ("dependencies", json!([])),
        ("anchor", serde_json::to_value(anchor).unwrap()),
    ] {
        let mut alternate = original.clone();
        alternate["content"][name] = value;
        alternatives.push(encode_record(&alternate).unwrap());
    }

    for bytes in alternatives {
        let Err(checked) = open_checked_claim(&bytes, &memory, &|| Ok(())) else {
            panic!("detached comparison accepted an alternate spelling");
        };
        let Err(complete) = open_stored_checked::<Claim, _>(&bytes, &memory, &|| Ok(())) else {
            panic!("complete comparison accepted an alternate spelling");
        };
        assert!(
            matches!(checked, JournalError::Derived(DerivedError::NonCanonical)),
            "{checked:?}"
        );
        assert!(
            matches!(complete, JournalError::Derived(DerivedError::NonCanonical)),
            "{complete:?}"
        );
        drop((checked, complete));
        assert_eq!(memory.retained_bytes(), 0);
    }
    for (claim, _) in claim_fixtures::identity::identity_claims()
        .into_iter()
        .chain(std::iter::once((assigned, "")))
    {
        let bytes = encode_record(&claim).unwrap();
        let ControlFlow::Continue(facts) = read_claim_checked(&bytes, &memory, &|| Ok(())).unwrap()
        else {
            panic!("canonical Claim stopped");
        };
        assert_eq!(facts.id(), claim.id());
        assert_eq!(facts.element(), claim.content().element());
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn detached_declaration_preserves_the_first_model_cause_in_source_order() {
    fn causes(mut error: &(dyn Error + 'static)) -> Vec<String> {
        let mut chain = Vec::new();
        loop {
            chain.push(error.to_string());
            let Some(source) = error.source() else {
                return chain;
            };
            error = source;
        }
    }

    let claim = claim_fixtures::identity::golden_claim();
    let original = serde_json::to_value(&claim).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut invalid_content = original.clone();
    invalid_content["content"]["evidence"] = false.into();
    let mut invalid_id = original.clone();
    invalid_id["id"] = false.into();
    let mut invalid_status = original;
    invalid_status["status"] = false.into();

    let mut first_causes = Vec::new();
    for value in [&invalid_content, &invalid_id, &invalid_status] {
        let bytes = encode_record(value).unwrap();
        let expected = open_stored_checked::<Claim, _>(&bytes, &memory, &|| Ok(())).unwrap_err();
        let actual = read_claim_checked(&bytes, &memory, &|| Ok(())).unwrap_err();
        assert_eq!(causes(&actual), causes(&expected));
        first_causes.push(causes(&actual));
        drop((expected, actual));
        assert_eq!(memory.retained_bytes(), 0);
    }

    let mut invalid_members = invalid_content.clone();
    let content = invalid_members["content"].as_object_mut().unwrap();
    content.remove("anchor");
    content.insert("attribution".into(), false.into());
    let bytes = encode_record(&invalid_members).unwrap();
    let expected = open_stored_checked::<Claim, _>(&bytes, &memory, &|| Ok(())).unwrap_err();
    let actual = read_claim_checked(&bytes, &memory, &|| Ok(())).unwrap_err();
    let chain = causes(&actual);
    assert_eq!(chain, causes(&expected));
    assert_eq!(
        chain
            .iter()
            .filter(|cause| *cause == "source element 0 is invalid")
            .count(),
        2
    );
    drop((expected, actual));
    assert_eq!(memory.retained_bytes(), 0);

    let ordered = format!(
        r#"{{"content":{},"id":{},"status":{}}}"#,
        invalid_content["content"], invalid_id["id"], invalid_status["status"],
    );
    let reordered = format!(
        r#"{{"status":{},"content":{},"id":{}}}"#,
        invalid_status["status"], invalid_content["content"], invalid_id["id"],
    );
    let content = read_claim_checked(ordered.as_bytes(), &memory, &|| Ok(())).unwrap_err();
    let status = read_claim_checked(reordered.as_bytes(), &memory, &|| Ok(())).unwrap_err();
    let reordered_complete =
        open_stored_checked::<Claim, _>(reordered.as_bytes(), &memory, &|| Ok(())).unwrap_err();
    assert_eq!(causes(&content), first_causes[0]);
    assert_eq!(causes(&status), causes(&reordered_complete));
    assert_eq!(causes(&status).last(), first_causes[2].last());
    drop((content, status, reordered_complete));
    assert_eq!(memory.retained_bytes(), 0);
}
