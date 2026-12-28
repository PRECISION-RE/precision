//! Fixed stored-claim facts under the original source account.
#![cfg(test)]
#![forbid(unsafe_code)]

use std::{convert::Infallible, ops::ControlFlow};

use precision_claims::{Claim, ClaimError, ClaimSourceFacts, ClaimSourceFactsError};
use precision_fixtures::model_projection::try_project_model_source;
use precision_project_format::{
    CompareSink, CountSink, EmissionError, EmissionMode, SourceDocument, StoredRootError,
    emit_scoped, encode_record, open_stored_claim_checked,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_wire_model::{
    ModelProjectionError, ModelVisitError, Projection, ScratchGrant, SourceModel,
};

#[path = "../../precision-claims/tests/claim_fixtures/mod.rs"]
mod claim_fixtures;
#[path = "../../precision-claims/tests/claim_fixtures/large_claim.rs"]
mod large_claim;

#[test]
fn stored_claim_preserves_distinct_anchors_and_refuses_redundant_anchors() {
    use precision_claims::ImageAnchor;

    let claim = claim_fixtures::identity::golden_claim();
    let address = claim.content().element().as_address().unwrap();
    let redundant = ImageAnchor::builder()
        .input(address.input())
        .stage(address.address().stage())
        .build();
    let anchored = claim_fixtures::identity::identity_claims().remove(1).0;
    let canonical = encode_record(&anchored).unwrap();
    assert_stored_claim_comparison(&canonical, true);

    let distinct = anchored.content().anchor().unwrap();
    let canonical_anchor = String::from_utf8(encode_record(&distinct).unwrap()).unwrap();
    assert_eq!(
        precision_project_format::encode_identity(&distinct).unwrap(),
        canonical_anchor.as_bytes()
    );
    let stage = serde_json::to_string(&distinct.stage()).unwrap();
    let reordered = format!(r#"{{"stage":{stage},"input":"{}"}}"#, distinct.input());
    let canonical_text = std::str::from_utf8(&canonical).unwrap();
    assert!(canonical_text.contains(&canonical_anchor));
    assert_stored_claim_comparison(
        canonical_text
            .replace(&canonical_anchor, &reordered)
            .as_bytes(),
        false,
    );

    let plain = String::from_utf8(encode_record(&claim).unwrap()).unwrap();
    let anchor = String::from_utf8(encode_record(&redundant).unwrap()).unwrap();
    let injected = plain.replacen(
        r#"{"content":{"#,
        &format!(r#"{{"content":{{"anchor":{anchor},"#),
        1,
    );
    assert_ne!(injected, plain);
    assert_stored_claim_comparison(injected.as_bytes(), false);
}

#[test]
fn stored_claim_compares_the_checked_address_in_canonical_member_order() {
    use precision_claims::Element;

    let claim = claim_fixtures::identity::golden_claim();
    let element = claim.content().element();
    let canonical = String::from_utf8(encode_record(&claim).unwrap()).unwrap();
    assert_stored_claim_comparison(canonical.as_bytes(), true);

    let address = element.as_address().unwrap();
    let input = String::from_utf8(encode_record(&address.input()).unwrap()).unwrap();
    let address = String::from_utf8(encode_record(&address.address()).unwrap()).unwrap();
    let reordered = format!(r#"{{"input":{input},"address":{address}}}"#);
    assert_eq!(
        serde_json::from_str::<Element>(&reordered).unwrap(),
        element
    );

    let original = String::from_utf8(encode_record(&element).unwrap()).unwrap();
    assert_eq!(
        precision_project_format::encode_identity(&element).unwrap(),
        original.as_bytes()
    );
    let stored = canonical.replacen(
        &format!(r#""element":{original}"#),
        &format!(r#""element":{reordered}"#),
        1,
    );
    assert_ne!(stored, canonical);
    assert_stored_claim_comparison(stored.as_bytes(), false);

    let address = element.address().unwrap().get();
    let digits = address.to_string();
    let first_digit = digits.as_bytes()[0];
    let escaped_address = format!(r#""address":"\u{:04x}{}""#, first_digit, &digits[1..]);
    let escaped = canonical.replacen(&format!(r#""address":"{digits}""#), &escaped_address, 1);
    assert_ne!(escaped, canonical);
    assert_stored_claim_comparison(escaped.as_bytes(), false);

    let invalid = canonical.replacen(
        &format!(r#""address":"{address}""#),
        r#""address":"18446744073709551616""#,
        1,
    );
    assert_ne!(invalid, canonical);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    assert!(matches!(
        open_stored_claim_checked(invalid.as_bytes(), EmissionMode::Record, &memory, &|| Ok::<
            (),
            Infallible,
        >(
            ()
        )),
        Err(StoredRootError::Model { .. })
    ));
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn stored_claim_identity_keeps_the_validated_type_component() {
    use std::error::Error;

    use precision_binary_model::{BitCount, FileOffset, StageAddress};
    use precision_claims::{DataTypeAssertion, Element, FactValue};
    use precision_types::{FieldIndex, TypeId};

    let original = claim_fixtures::identity::golden_claim();
    let template = original.content();
    let file = Element::new(
        template.element().input().unwrap(),
        StageAddress::FileImage(FileOffset::new(u64::MAX)),
    );
    for element in [
        template.element(),
        file,
        Element::Type {
            type_id: TypeId::from_digest([4; 32]),
        },
    ] {
        assert_eq!(
            precision_project_format::encode_identity(&element).unwrap(),
            encode_record(&element).unwrap(),
        );
        let claim_at = |index| {
            stored_comparison_claim(
                template,
                element,
                FactValue::DataType {
                    assertion: DataTypeAssertion::FieldSize {
                        index: FieldIndex::new(index),
                        bits: BitCount::new(32),
                    },
                },
            )
        };
        let first = claim_at(1);
        let other = claim_at(2);
        let first_bytes = encode_record(&first).unwrap();
        assert_stored_claim_comparison(&first_bytes, true);
        assert_stored_claim_comparison(&encode_record(&other).unwrap(), true);

        let mut stored: serde_json::Value = serde_json::from_slice(&first_bytes).unwrap();
        stored["id"] = serde_json::to_value(other.id()).unwrap();
        let tampered = serde_json::to_vec(&stored).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let error = open_stored_claim_checked(&tampered, EmissionMode::Identity, &memory, &|| {
            Ok::<(), Infallible>(())
        })
        .unwrap_err();
        let mismatch = std::iter::successors(Some(&error as &(dyn Error + 'static)), |&source| {
            source.source()
        })
        .find_map(|source| source.downcast_ref::<ClaimError>());
        assert_eq!(
            mismatch,
            Some(&ClaimError::IdMismatch {
                declared: other.id(),
                derived: first.id()
            })
        );
        drop(error);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn stored_claim_identity_uses_both_checked_classifications() {
    use std::error::Error;

    use precision_claims::ClaimContent;

    let original = claim_fixtures::identity::golden_claim();
    let original_bytes = encode_record(&original).unwrap();
    for (field, classification, escaped) in [
        ("source", "imported_source", r"\u0069mported_source"),
        ("evidence", "reanchored", r"r\u0065anchored"),
    ] {
        let mut stored: serde_json::Value = serde_json::from_slice(&original_bytes).unwrap();
        stored["content"][field] = serde_json::json!(classification);
        let expected =
            Claim::new(serde_json::from_value::<ClaimContent>(stored["content"].clone()).unwrap());
        let mismatched = serde_json::to_vec(&stored).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let error =
            open_stored_claim_checked(&mismatched, EmissionMode::Identity, &memory, &|| {
                Ok::<(), Infallible>(())
            })
            .unwrap_err();
        let cause = std::iter::successors(Some(&error as &(dyn Error + 'static)), |&source| {
            source.source()
        })
        .find_map(|source| source.downcast_ref::<ClaimError>());
        assert_eq!(
            cause,
            Some(&ClaimError::IdMismatch {
                declared: original.id(),
                derived: expected.id()
            })
        );
        drop(error);
        assert_eq!(memory.retained_bytes(), 0);

        let canonical = encode_record(&expected).unwrap();
        assert_stored_claim_comparison(&canonical, true);
        let escaped = std::str::from_utf8(&canonical).unwrap().replace(
            &format!(r#""{field}":"{classification}""#),
            &format!(r#""{field}":"{escaped}""#),
        );
        assert_stored_claim_comparison(escaped.as_bytes(), false);
    }
}

#[test]
fn stored_claim_identity_reuses_the_original_producer_and_attribution_texts() {
    use precision_claims::ClaimContent;
    use std::error::Error;

    for (claim, expected) in claim_fixtures::identity::unicode_claims() {
        assert_eq!(claim.id().to_string(), expected);
        assert_stored_claim_comparison(&encode_record(&claim).unwrap(), true);
    }

    let original = claim_fixtures::identity::golden_claim();
    let bytes = encode_record(&original).unwrap();
    for (object, field, text) in [
        ("producer", "name", "other-producer"),
        ("attribution", "client", "other-client"),
    ] {
        let mut stored: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        stored["content"][object][field] = serde_json::json!(text);
        let expected =
            Claim::new(serde_json::from_value::<ClaimContent>(stored["content"].clone()).unwrap());
        let changed = serde_json::to_vec(&stored).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            let error =
                open_stored_claim_checked(&changed, mode, &memory, &|| Ok::<(), Infallible>(()))
                    .unwrap_err();
            let cause = std::iter::successors(Some(&error as &(dyn Error + 'static)), |&source| {
                source.source()
            })
            .find_map(|source| source.downcast_ref::<ClaimError>());
            assert_eq!(
                cause,
                Some(&ClaimError::IdMismatch {
                    declared: original.id(),
                    derived: expected.id()
                })
            );
            drop(error);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}

#[test]
fn stored_native_fact_proof_still_checks_the_claim_identity() {
    const NATIVE_CLAIM_MEMORY_BYTES: u64 = 4096;

    use precision_binary_model::{StageAddress, StageRange, VirtualAddress};
    use precision_claims::{
        CrossReference, CrossReferenceKind, FactValue, FunctionBody, Membership,
        ReferenceAssertion, ReturnBehavior, SetAssertion, SetExtent,
    };

    let template = claim_fixtures::identity::golden_claim();
    let element = template.content().element();
    let entry = element.address().unwrap();
    let target = |delta| StageAddress::RuntimeImage(VirtualAddress::new(entry.get() + delta));
    let targets = |extent, last| {
        SetAssertion::builder()
            .extent(extent)
            .members([target(4), target(last)].into_iter().collect())
            .build()
    };
    let reference = |kind, membership| FactValue::CrossReferences {
        assertion: ReferenceAssertion::builder()
            .reference(
                CrossReference::builder()
                    .kind(kind)
                    .target(target(4))
                    .build(),
            )
            .membership(membership)
            .build(),
    };
    let body = |length| FactValue::FunctionBoundaries {
        body: FunctionBody::new(vec![
            StageRange::new(entry, 2).unwrap(),
            StageRange::new(target(4), length).unwrap(),
        ])
        .unwrap(),
    };
    let cases = [
        (
            FactValue::NoReturn {
                behavior: ReturnBehavior::Returns,
            },
            FactValue::NoReturn {
                behavior: ReturnBehavior::DoesNotReturn,
            },
        ),
        (
            reference(CrossReferenceKind::Jump, Membership::Included),
            reference(CrossReferenceKind::Data, Membership::Excluded),
        ),
        (
            FactValue::CallTargets {
                targets: targets(SetExtent::Open, 8),
            },
            FactValue::CallTargets {
                targets: targets(SetExtent::Closed, 8),
            },
        ),
        (
            FactValue::SwitchTargets {
                targets: targets(SetExtent::Open, 8),
            },
            FactValue::SwitchTargets {
                targets: targets(SetExtent::Open, 9),
            },
        ),
        (body(3), body(5)),
    ];
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let strict = ResourceBounds::builder()
        .pass_memory_bytes(NATIVE_CLAIM_MEMORY_BYTES)
        .build();
    let strict_memory = ScopedMemory::new(&strict);
    for (original, changed) in cases {
        let original = stored_comparison_claim(template.content(), element, original);
        let changed = stored_comparison_claim(template.content(), element, changed);
        assert_native_claim_pair(&original, &changed, &memory, &strict_memory);
    }
}

fn assert_native_claim_pair(
    original: &Claim,
    changed: &Claim,
    memory: &ScopedMemory<'_, ResourceBounds>,
    strict_memory: &ScopedMemory<'_, ResourceBounds>,
) {
    use std::error::Error;
    assert_ne!(original.id(), changed.id());
    let canonical = encode_record(changed).unwrap();
    assert_stored_claim_comparison(&encode_record(original).unwrap(), true);
    assert_stored_claim_comparison(&canonical, true);
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let verified =
            open_stored_claim_checked(
                &canonical,
                mode,
                strict_memory,
                &|| Ok::<(), Infallible>(()),
            )
            .unwrap();
        assert!(verified.is_continue());
    }
    assert_eq!(strict_memory.retained_bytes(), 0);
    let source = std::str::from_utf8(&canonical).unwrap();
    let spaced_content = source.replacen(r#""content":"#, r#""content": "#, 1);
    assert_ne!(spaced_content.as_bytes(), canonical.as_slice());
    assert_stored_claim_comparison(spaced_content.as_bytes(), false);
    let spaced_suffix = source.replacen(r#""status":"active"}"#, r#""status":"active" }"#, 1);
    assert_ne!(spaced_suffix.as_bytes(), canonical.as_slice());
    assert_stored_claim_comparison(spaced_suffix.as_bytes(), false);
    let escaped = source.replacen(r#""client":"cli""#, r#""client":"cl\u0069""#, 1);
    assert_ne!(escaped.as_bytes(), canonical.as_slice());
    assert_stored_claim_comparison(escaped.as_bytes(), false);

    let mut stored: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
    stored["id"] = serde_json::to_value(original.id()).unwrap();
    let bytes = serde_json::to_vec(&stored).unwrap();
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let error = open_stored_claim_checked(&bytes, mode, memory, &|| Ok::<(), Infallible>(()))
            .unwrap_err();
        let cause = std::iter::successors(Some(&error as &(dyn Error + 'static)), |&source| {
            source.source()
        })
        .find_map(|source| source.downcast_ref::<ClaimError>());
        assert_eq!(
            cause,
            Some(&ClaimError::IdMismatch {
                declared: original.id(),
                derived: changed.id(),
            })
        );
        drop(error);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn invalid_native_targets_keep_the_typed_error_before_the_claim_identity() {
    use std::error::Error;

    use precision_binary_model::{FileOffset, StageAddress, VirtualAddress};
    use precision_claims::{FactValue, SetAssertion, SetExtent};

    type TargetsError = <SetAssertion<StageAddress> as SourceModel>::Error;
    let template = claim_fixtures::identity::golden_claim();
    let valid = stored_comparison_claim(
        template.content(),
        template.content().element(),
        FactValue::CallTargets {
            targets: SetAssertion::builder()
                .members(
                    [StageAddress::RuntimeImage(VirtualAddress::new(0x1007))]
                        .into_iter()
                        .collect(),
                )
                .extent(SetExtent::Closed)
                .build(),
        },
    );
    let mut stale: serde_json::Value =
        serde_json::from_slice(&encode_record(&valid).unwrap()).unwrap();
    stale["id"] = serde_json::to_value(template.id()).unwrap();
    stale["status"] = serde_json::json!(false);
    let mut duplicates = stale.clone();
    let members = duplicates["content"]["value"]["targets"]["members"]
        .as_array_mut()
        .unwrap();
    members.push(members[0].clone());
    let duplicate_bytes = serde_json::to_vec(&duplicates).unwrap();
    let target = StageAddress::FileImage(FileOffset::new(0x1007));
    stale["content"]["value"]["targets"]["members"][0] = serde_json::to_value(target).unwrap();
    let wrong_stage = serde_json::to_vec(&stale).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let checkpoint = || Ok::<(), Infallible>(());
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let failure =
            open_stored_claim_checked(&duplicate_bytes, mode, &memory, &checkpoint).unwrap_err();
        let cause = std::iter::successors(Some(&failure as &(dyn Error + 'static)), |&source| {
            source.source()
        })
        .find_map(|source| source.downcast_ref::<TargetsError>());
        assert!(
            matches!(cause, Some(TargetsError::NotCanonical(_))),
            "{failure:?}"
        );
        drop(failure);
        assert_eq!(memory.retained_bytes(), 0);

        let failure =
            open_stored_claim_checked(&wrong_stage, mode, &memory, &checkpoint).unwrap_err();
        let cause = std::iter::successors(Some(&failure as &(dyn Error + 'static)), |&source| {
            source.source()
        })
        .find_map(|source| source.downcast_ref::<ClaimError>());
        assert_eq!(
            cause,
            Some(&ClaimError::TargetStageMismatch {
                element: template.content().element().address().unwrap(),
                target,
            })
        );
        drop(failure);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn stored_claim_explicit_empty_fields_retain_the_omitted_identity() {
    let original = claim_fixtures::identity::golden_claim();
    let canonical = encode_record(&original).unwrap();
    let mut stored: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
    stored["content"]["decision"] = serde_json::Value::Null;
    stored["content"]["dependencies"] = serde_json::json!([]);
    stored["content"]["detail"] = serde_json::Value::Null;
    assert_stored_claim_comparison(&serde_json::to_vec(&stored).unwrap(), false);
}

#[test]
fn stored_claim_refuses_the_prototype_wrapper_of_an_assigned_type() {
    use precision_claims::{DataTypeAssertion, FactValue, PrototypeAssertion};
    use precision_types::TypeId;

    let original = claim_fixtures::identity::golden_claim();
    let template = original.content();
    let type_id = TypeId::from_digest([7; 32]);
    let value = FactValue::DataType {
        assertion: DataTypeAssertion::Type { type_id },
    };
    let wrapped = FactValue::DataType {
        assertion: DataTypeAssertion::Prototype {
            assertion: PrototypeAssertion::Type { type_id },
        },
    };
    let claim = stored_comparison_claim(template, template.element(), value.clone());
    let canonical = String::from_utf8(encode_record(&claim).unwrap()).unwrap();
    assert_stored_claim_comparison(canonical.as_bytes(), true);
    let value = String::from_utf8(encode_record(&value).unwrap()).unwrap();
    let wrapped = String::from_utf8(encode_record(&wrapped).unwrap()).unwrap();
    let replaced = canonical.replacen(&value, &wrapped, 1);
    assert_ne!(replaced, canonical);
    assert_stored_claim_comparison(replaced.as_bytes(), false);
}

#[test]
fn stored_name_identity_preserves_escaped_alias_text_and_its_role() {
    use std::error::Error;

    use precision_bounded_text::TextValueError;
    use precision_claims::{FactValue, NameRole, SymbolName};

    let original = claim_fixtures::identity::golden_claim();
    let claim = stored_comparison_claim(
        original.content(),
        original.content().element(),
        FactValue::Name {
            name: SymbolName::new("Alias-é-𐐀-\"\\").unwrap(),
            role: NameRole::Alias,
        },
    );
    let canonical = encode_record(&claim).unwrap();
    assert_stored_claim_comparison(&canonical, true);
    let escaped = std::str::from_utf8(&canonical)
        .unwrap()
        .replacen("Alias-", r"\u0041lias-", 1);
    assert_ne!(escaped.as_bytes(), canonical);
    assert_stored_claim_comparison(escaped.as_bytes(), false);
    let mut explicit: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
    explicit["content"]["value"]["role"] = serde_json::json!({"alias": null});
    assert_stored_claim_comparison(&serde_json::to_vec(&explicit).unwrap(), false);

    let mut invalid: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
    invalid["content"]["value"]["name"] = serde_json::json!(" bad name ");
    let bytes = serde_json::to_vec(&invalid).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let error = open_stored_claim_checked(&bytes, EmissionMode::Record, &memory, &|| {
        Ok::<(), Infallible>(())
    })
    .unwrap_err();
    let rejection = std::iter::successors(Some(&error as &(dyn Error + 'static)), |&source| {
        source.source()
    })
    .find_map(|source| source.downcast_ref::<TextValueError>());
    assert_eq!(
        rejection,
        Some(&TextValueError::SurroundingWhitespace {
            label: "symbol name".into()
        })
    );
    drop(error);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn stored_producer_identity_preserves_escaped_text_and_field_order() {
    use precision_claims::{ClaimContent, Producer, ProducerName, ProducerVersion};

    let original = claim_fixtures::identity::golden_claim();
    let template = original.content();
    let producer = Producer::builder()
        .name(ProducerName::new("producteur-é-𐐀-\"\\").unwrap())
        .version(ProducerVersion::new("1.0-é-𐐀-\"\\").unwrap())
        .build();
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(template.element())
            .value(template.value().clone())
            .source(template.source())
            .producer(producer)
            .attribution(template.attribution().clone())
            .evidence(template.evidence())
            .build()
            .unwrap(),
    );
    let canonical = encode_record(&claim).unwrap();
    assert_stored_claim_comparison(&canonical, true);

    let mut positional: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
    let producer = &mut positional["content"]["producer"];
    let name = producer["name"].to_string();
    let version = producer["version"].to_string();
    let ordered = format!(r#"{{"name":{name},"version":{version}}}"#);
    let reordered = format!(r#"{{"version":{version},"name":{name}}}"#);
    let canonical_text = std::str::from_utf8(&canonical).unwrap();
    assert!(canonical_text.contains(&ordered));
    assert_stored_claim_comparison(
        canonical_text.replace(&ordered, &reordered).as_bytes(),
        false,
    );

    let noncanonical = canonical_text.replacen("producteur", r"\u0070roducteur", 1);
    assert_ne!(noncanonical.as_bytes(), canonical);
    assert_eq!(serde_json::from_str::<Claim>(&noncanonical).unwrap(), claim);
    assert_stored_claim_comparison(noncanonical.as_bytes(), false);

    *producer = serde_json::json!([producer["name"], producer["version"]]);
    assert_stored_claim_comparison(&serde_json::to_vec(&positional).unwrap(), false);
}

#[test]
fn invalid_stored_producer_keeps_the_typed_text_failure() {
    use precision_bounded_text::TextValueError;
    use std::error::Error;

    let canonical = encode_record(&claim_fixtures::identity::golden_claim()).unwrap();
    let original: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
    for (field, label) in [("name", "producer name"), ("version", "producer version")] {
        let mut stored = original.clone();
        stored["content"]["producer"][field] = serde_json::json!("invalid ");
        let bytes = serde_json::to_vec(&stored).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let error = open_stored_claim_checked(&bytes, EmissionMode::Record, &memory, &|| {
            Ok::<(), Infallible>(())
        })
        .unwrap_err();
        assert!(matches!(error, StoredRootError::Model { .. }), "{error:?}");
        let failure = std::iter::successors(Some(&error as &(dyn Error + 'static)), |&source| {
            source.source()
        })
        .find_map(|source| source.downcast_ref::<TextValueError>());
        assert_eq!(
            failure,
            Some(&TextValueError::SurroundingWhitespace {
                label: label.into()
            })
        );
        drop(error);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn stored_attribution_preserves_identity_before_comparing_noncanonical_forms() {
    for (claim, expected) in claim_fixtures::identity::unicode_claims() {
        assert_eq!(claim.id().to_string(), expected);
        let canonical = encode_record(&claim).unwrap();
        assert_stored_claim_comparison(&canonical, true);
        let stored: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
        let attribution = &stored["content"]["attribution"];
        let level = attribution["level"].as_str().unwrap();
        let escaped_level = format!(r#""level":"\u{:04x}{}""#, level.as_bytes()[0], &level[1..]);
        let escaped = std::str::from_utf8(&canonical)
            .unwrap()
            .replace(&format!(r#""level":"{level}""#), &escaped_level);
        assert_ne!(escaped.as_bytes(), canonical);
        assert_stored_claim_comparison(escaped.as_bytes(), false);
        if let Some(origin) = attribution["decision_origin"].as_str() {
            let mut explicit = stored.clone();
            explicit["content"]["attribution"]["decision_origin"] =
                serde_json::json!({(origin): null});
            assert_stored_claim_comparison(&serde_json::to_vec(&explicit).unwrap(), false);
        }
        if let Some(origin) = attribution["llm"]["decision_origin"].as_str() {
            let mut explicit = stored.clone();
            explicit["content"]["attribution"]["llm"]["decision_origin"] =
                serde_json::json!({(origin): null});
            assert_stored_claim_comparison(&serde_json::to_vec(&explicit).unwrap(), false);

            let mut positional = stored.clone();
            positional["content"]["attribution"]["llm"] =
                serde_json::json!([attribution["llm"]["model"], origin]);
            assert_stored_claim_comparison(&serde_json::to_vec(&positional).unwrap(), false);
        }
    }
}

#[test]
fn invalid_stored_attribution_keeps_its_first_typed_text_failure() {
    use precision_bounded_text::TextValueError;
    use std::error::Error;

    let (claim, _) = claim_fixtures::identity::unicode_claims().pop().unwrap();
    let mut stored: serde_json::Value =
        serde_json::from_slice(&encode_record(&claim).unwrap()).unwrap();
    stored["content"]["attribution"]["author"] = serde_json::json!(" ");
    stored["content"]["attribution"]["llm"]["model"] = serde_json::json!("");
    let bytes = serde_json::to_vec(&stored).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let error = open_stored_claim_checked(&bytes, EmissionMode::Record, &memory, &|| {
        Ok::<(), Infallible>(())
    })
    .unwrap_err();
    assert!(matches!(error, StoredRootError::Model { .. }), "{error:?}");
    let typed = std::iter::successors(Some(&error as &(dyn Error + 'static)), |&source| {
        source.source()
    })
    .find_map(|source| source.downcast_ref::<TextValueError>());
    assert_eq!(
        typed,
        Some(&TextValueError::SurroundingWhitespace {
            label: "author".into()
        })
    );
    drop(error);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

fn stored_comparison_claim(
    template: &precision_claims::ClaimContent,
    element: precision_claims::Element,
    value: precision_claims::FactValue,
) -> Claim {
    use precision_claims::ClaimContent;

    let bounds = ResourceBounds::default();
    Claim::new(
        ClaimContent::builder()
            .bounds(&bounds)
            .element(element)
            .value(value)
            .source(template.source())
            .producer(template.producer().clone())
            .attribution(template.attribution().clone())
            .evidence(template.evidence())
            .build()
            .unwrap(),
    )
}

fn assert_stored_claim_comparison(bytes: &[u8], canonical: bool) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let checkpoint = || Ok::<(), Infallible>(());
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let result = open_stored_claim_checked(bytes, mode, &memory, &checkpoint);
        if canonical {
            let ControlFlow::Continue(row) = result.unwrap() else {
                panic!("comparison stopped")
            };
            assert_eq!(row.identity_bytes(), bytes);
        } else {
            assert!(
                matches!(result, Err(StoredRootError::NotCanonical)),
                "{result:?}"
            );
        }
        assert_eq!(memory.retained_bytes(), 32);
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn fixed_claim_facts_and_wire_share_the_original_live_source_account() {
    let claims = claim_fixtures::identity::identity_claims();
    for (claim, expected) in claims {
        assert_fixed_facts(claim, expected);
    }
}

#[test]
fn fixed_facts_validate_large_claim_metadata_without_retaining_it() {
    let claim =
        large_claim::large_comment_claim(claim_fixtures::identity::golden_claim().content());
    assert!(encode_record(&claim).unwrap().len() > 4096);
    let expected = claim.id().to_string();
    assert_fixed_facts(claim, &expected);
}

#[test]
fn the_original_large_facts_allowance_keeps_its_typed_refusal() {
    use precision_project_format::SourceError;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    let claim =
        large_claim::large_comment_claim(claim_fixtures::identity::golden_claim().content());
    let bytes = encode_record(&claim).unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let caller_bytes = (std::mem::size_of::<Option<ClaimSourceFacts>>()
        + std::mem::size_of::<Option<Result<Projection, ClaimSourceFactsError<EmissionError>>>>()
        + std::mem::size_of::<MemoryReservation<'_, '_, ResourceBounds>>())
        as u64;
    let caller = memory.reserve(caller_bytes).unwrap();
    let document = SourceDocument::parse(&bytes, &memory).unwrap();
    let outcome = document.project(&mut |context, source| {
        let _ = Claim::project_source_facts::<EmissionError>(context, source, &mut |_, wire| {
            emit_scoped(wire, EmissionMode::Record, &mut CountSink::default())?;
            Ok(ControlFlow::Continue(()))
        });
        ControlFlow::Continue(())
    });
    assert!(
        matches!(outcome, Err(SourceError::Admission {
        source: ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 4096,
            attempted,
        },
        ..
    }) if attempted > 4096),
        "{outcome:?}"
    );
    assert_eq!(memory.retained_bytes(), 32 + caller_bytes);
    drop(caller);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_refused_claim_delivers_no_facts_and_preserves_both_identifiers() {
    type ClaimSourceFailure = <Claim as SourceModel>::Error;
    let genuine = claim_fixtures::identity::golden_claim();
    let other = claim_fixtures::identity::unicode_claims().remove(0).0;
    let mut stored = serde_json::to_value(&genuine).unwrap();
    stored["id"] = serde_json::to_value(other.id()).unwrap();
    let bytes = serde_json::to_vec(&stored).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let receiver_bytes =
        (std::mem::size_of::<Option<Result<Projection, ClaimSourceFactsError<Infallible>>>>()
            + std::mem::size_of::<ClaimError>()
            + std::mem::size_of::<MemoryReservation<'_, '_, ResourceBounds>>()) as u64;
    let receiver = memory.reserve(receiver_bytes).unwrap();
    let document = SourceDocument::parse(&bytes, &memory).unwrap();
    let mut judged = None;
    let mut calls = 0;
    document
        .project(&mut |context, source| {
            judged = Some(Claim::project_source_facts::<Infallible>(
                context,
                source,
                &mut |_, _| {
                    calls += 1;
                    Ok(ControlFlow::Continue(()))
                },
            ));
            ControlFlow::Break(())
        })
        .unwrap();
    let error = judged.unwrap().unwrap_err();
    let ClaimSourceFactsError::Model(ModelProjectionError::Domain {
        source: ClaimSourceFailure::Claim(cause),
    }) = error
    else {
        panic!("the original model identity refusal must survive: {error:?}");
    };
    assert_eq!(
        cause,
        ClaimError::IdMismatch {
            declared: other.id(),
            derived: genuine.id()
        }
    );
    assert_eq!(calls, 0);
    assert_eq!(memory.retained_bytes(), 32 + receiver_bytes);
    drop(receiver);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn fixed_facts_preserve_single_stop_original_caller_error_and_unwind() {
    let bytes = encode_record(&claim_fixtures::identity::golden_claim()).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let receiver_bytes =
        (std::mem::size_of::<Option<Result<Projection, ClaimSourceFactsError<std::io::Error>>>>()
            + std::mem::size_of::<MemoryReservation<'_, '_, ResourceBounds>>()) as u64;
    let receiver = memory.reserve(receiver_bytes).unwrap();
    let document = SourceDocument::parse(&bytes, &memory).unwrap();
    for refuse in [false, true] {
        let mut judged = None;
        let mut calls = 0;
        assert_eq!(
            document
                .project(&mut |context, source| {
                    judged = Some(Claim::project_source_facts::<std::io::Error>(
                        context,
                        source,
                        &mut |_, _| {
                            calls += 1;
                            if refuse {
                                Err(std::io::Error::from(std::io::ErrorKind::WouldBlock))
                            } else {
                                Ok(ControlFlow::Break(()))
                            }
                        },
                    ));
                    ControlFlow::Break(())
                })
                .unwrap(),
            Projection::Stopped
        );
        assert_eq!(calls, 1);
        if refuse {
            let error = judged.unwrap().unwrap_err();
            assert!(
                matches!(error, ClaimSourceFactsError::Visitor(source) if source.kind() == std::io::ErrorKind::WouldBlock)
            );
        } else {
            assert_eq!(judged.unwrap().unwrap(), Projection::Stopped);
        }
        assert_eq!(memory.retained_bytes(), 32 + receiver_bytes);
    }
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document.project(&mut |context, source| {
            let _ = Claim::project_source_facts::<Infallible>(context, source, &mut |_, _| {
                panic!("facts visitor unwind")
            });
            ControlFlow::Continue(())
        });
    }));
    assert_eq!(
        unwind.unwrap_err().downcast_ref::<&str>(),
        Some(&"facts visitor unwind")
    );
    assert_eq!(memory.retained_bytes(), 32 + receiver_bytes);
    drop(receiver);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

fn assert_fixed_facts(claim: Claim, expected: &str) {
    const BASELINE_STOPPED: usize = usize::MAX;
    const DOCUMENT_STOPPED: usize = usize::MAX - 1;
    assert_eq!(claim.id().to_string(), expected);
    let expected_id = claim.id();
    let expected_element = claim.content().element();
    let bytes = encode_record(&claim).unwrap();
    let expected_len = bytes.len() as u64;
    drop(claim);
    let bounds = ResourceBounds::builder().pass_memory_bytes(32768).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let caller_bytes = (std::mem::size_of::<Option<ClaimSourceFacts>>()
        + std::mem::size_of::<Option<Result<Projection, ClaimSourceFactsError<EmissionError>>>>()
        + std::mem::size_of::<MemoryReservation<'_, '_, ResourceBounds>>())
        as u64;
    let caller_memory = memory.reserve(caller_bytes).unwrap();
    let mut copied = None;
    let mut judged = None;
    let mut calls = 0;
    let measured = allocation_counter::measure(|| {
        let document = SourceDocument::parse(&bytes, &memory).unwrap();
        let projected = document
            .project(&mut |context, source| {
                let mut baseline_live = 0;
                let baseline = try_project_model_source::<
                    Claim,
                    ClaimSourceFactsError<EmissionError>,
                >(context, source, &mut |_| {
                    baseline_live = memory.retained_bytes();
                    Ok(ControlFlow::Continue(()))
                })
                .unwrap();
                if baseline != Projection::Completed {
                    calls = BASELINE_STOPPED;
                    return ControlFlow::Break(());
                }
                judged = Some(Claim::project_source_facts::<EmissionError>(
                    context,
                    source,
                    &mut |facts, wire| {
                        calls += 1;
                        assert_eq!(facts.id(), expected_id);
                        assert_eq!(facts.element(), expected_element);
                        let frame_bytes = (std::mem::size_of::<
                            Result<
                                Projection,
                                ModelVisitError<
                                    <Claim as SourceModel>::Error,
                                    ClaimSourceFactsError<EmissionError>,
                                >,
                            >,
                        >() + std::mem::size_of::<
                            Result<Projection, ClaimSourceFactsError<EmissionError>>,
                        >() + std::mem::size_of::<ScratchGrant<'_>>())
                            as u64;
                        let facts_bytes = (std::mem::size_of::<ClaimSourceFacts>()
                            + std::mem::size_of::<ScratchGrant<'_>>())
                            as u64;
                        assert_eq!(
                            memory.retained_bytes(),
                            baseline_live + frame_bytes + facts_bytes
                        );
                        for mode in [EmissionMode::Record, EmissionMode::Identity] {
                            let mut count = CountSink::default();
                            emit_scoped(wire, mode, &mut count)?;
                            assert_eq!(count.count(), expected_len);
                            let mut compared = CompareSink::new(&bytes);
                            emit_scoped(wire, mode, &mut compared)?;
                            compared.finish()?;
                        }
                        copied = Some(*facts);
                        Ok(ControlFlow::Continue(()))
                    },
                ));
                ControlFlow::Continue(())
            })
            .unwrap();
        if projected != Projection::Completed && calls != BASELINE_STOPPED {
            calls = DOCUMENT_STOPPED;
        }
    });
    assert_ne!(calls, BASELINE_STOPPED, "baseline model projection stopped");
    assert_ne!(calls, DOCUMENT_STOPPED, "document projection stopped");
    assert!(measured.bytes_max <= 4096 - 32, "{measured:?}");
    eprintln!(
        "claim_facts_source_bytes={} heap_peak_bytes={}",
        bytes.len(),
        measured.bytes_max
    );
    assert_eq!(judged.unwrap().unwrap(), Projection::Completed);
    assert_eq!(calls, 1);
    assert_eq!(memory.retained_bytes(), 32 + caller_bytes);
    drop(bytes);
    let copied = copied.take().unwrap();
    assert_eq!(copied.id(), expected_id);
    assert_eq!(copied.element(), expected_element);
    drop(caller_memory);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
