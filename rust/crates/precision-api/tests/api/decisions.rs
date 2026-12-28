//! Typed attributed decisions reject malformed values before durable mutation.

use crate::support::{Harness, assertions, human, llm, mapping_claim, survives};
use buffa::Message;
use connectrpc::ErrorCode;
use precision_api::{ClaimInputMapping, ClaimMapping, ElementMapping, RawCall};
use precision_binary_model::{FileOffset, StageAddress, VirtualAddress};
use precision_claims::{ClaimStatus, DataTypeAssertion, Element, FactValue, SourceClass};
use precision_contract::precision::annotation::v1 as wire;
use precision_operations::OperationsConfig;
use precision_resource_bounds::ResourceBounds;
use precision_types::TypeId;
use serde_json::{Value, json};

fn subject() -> Element {
    Element::Type {
        type_id: TypeId::from_digest([9; 32]),
    }
}
fn request(subject: Element, value: Value) -> wire::DecideFactRequest {
    wire::DecideFactRequest {
        subject: ElementMapping::subject_reference(subject).into(),
        value: serde_json::from_value::<wire::ClaimValue>(value)
            .unwrap()
            .into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn every_assertion_family_uses_the_same_typed_binary_and_json_decision() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await.parse().unwrap();
    for start in [
        StageAddress::FileImage(FileOffset::new(0x200)),
        StageAddress::RuntimeImage(VirtualAddress::new(0x0040_1000)),
    ] {
        let subject = Element::new(input, start);
        for (expected, json_value) in assertions(start) {
            let decision = request(subject, json_value);
            survives(&decision);
            assert_eq!(
                ClaimInputMapping::value(&decision.value, &ResourceBounds::default()).unwrap(),
                expected
            );
            let client = harness.annotation(&who);
            let first = client
                .decide_fact(decision.clone())
                .await
                .unwrap()
                .into_owned();
            let repeated = client
                .decide_fact(decision.clone())
                .await
                .unwrap()
                .into_owned();
            assert_eq!(first, repeated);
            let json_result = RawCall::send(
                &harness.transport,
                &who,
                "/precision.annotation.v1.AnnotationService/DecideFact",
                &serde_json::to_string(&decision).unwrap(),
            )
            .await
            .unwrap();
            assert_eq!(
                serde_json::from_str::<wire::DecideFactResponse>(&json_result).unwrap(),
                first
            );
            survives(&first);
            let claims = harness
                .api
                .operations()
                .claims(subject)
                .unwrap()
                .continue_value()
                .expect("test operation completed");
            let recorded = claims
                .iter()
                .find(|claim| claim.id().to_string() == first.receipt.claim_id)
                .unwrap();
            assert_eq!(recorded.content().value(), &expected);
            assert_eq!(recorded.content().source(), SourceClass::HumanDecision);
        }
    }
}

#[tokio::test]
async fn independent_type_decisions_replace_only_the_same_owner_and_support_undo() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let client = harness.annotation(&who);
    let first = client
        .decide_fact(request(subject(), json!({"dataType":{"size":"8"}})))
        .await
        .unwrap()
        .into_owned();
    let second = client
        .decide_fact(request(subject(), json!({"dataType":{"size":"16"}})))
        .await
        .unwrap()
        .into_owned();
    client
        .undo(wire::UndoRequest {
            sequence: Some(second.receipt.sequence),
            ..Default::default()
        })
        .await
        .unwrap();
    let claims = harness
        .api
        .operations()
        .claims(subject())
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    assert_eq!(
        claims
            .iter()
            .find(|claim| claim.id().to_string() == first.receipt.claim_id)
            .unwrap()
            .status(),
        ClaimStatus::Active
    );
    client
        .redo(wire::RedoRequest {
            sequence: Some(second.receipt.sequence),
            ..Default::default()
        })
        .await
        .unwrap();
    let machine = llm("cli", "alice", "exact-model");
    let llm_result = harness
        .annotation(&machine)
        .decide_fact(request(subject(), json!({"dataType":{"size":"32"}})))
        .await
        .unwrap()
        .into_owned();
    let claims = harness
        .api
        .operations()
        .claims(subject())
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    assert_eq!(claims.len(), 3);
    let old = claims
        .iter()
        .find(|claim| claim.id().to_string() == first.receipt.claim_id)
        .unwrap();
    assert_eq!(old.status(), ClaimStatus::Retracted);
    let automatic = claims
        .iter()
        .find(|claim| claim.id().to_string() == llm_result.receipt.claim_id)
        .unwrap();
    assert_eq!(automatic.content().source(), SourceClass::LlmDecision);
    assert_eq!(automatic.status(), ClaimStatus::Active);
    let facts = harness
        .api
        .operations()
        .element_facts(subject())
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    assert_eq!(facts.len(), 1);
    let precision_claims::EffectiveValue::DataType {
        assertion: precision_claims::ScalarValue::Resolved { support },
    } = facts[0].value()
    else {
        panic!("the human width remains resolved");
    };
    assert_eq!(
        support.value(),
        &DataTypeAssertion::Size {
            bits: precision_binary_model::BitCount::new(16),
        }
    );
}

#[tokio::test]
async fn malformed_nested_values_and_domain_invariants_leave_the_journal_unchanged() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let before = harness
        .api
        .operations()
        .project()
        .journal()
        .last_sequence()
        .unwrap();
    let malformed = [
        json!({}),
        json!({"name":{}}),
        json!({"name":{"name":"valid","role":99}}),
        json!({"name":{"name":"two\nlines","role":"NAME_ROLE_PRIMARY"}}),
        json!({"comment":""}),
        json!({"noReturn":99}),
        json!({"functionBoundaries":{}}),
        json!({"functionBoundaries":{"ranges":[{"length":"1"}]}}),
        json!({"functionBoundaries":{"ranges":[{"start":{"stage":"IMAGE_STAGE_FILE_IMAGE","address":u64::MAX.to_string()},"length":"1"}]}}),
        json!({"callTargets":{"members":[{}],"extent":"SET_EXTENT_OPEN"}}),
        json!({"switchTargets":{"extent":99}}),
        json!({"switchLayout":{}}),
        json!({"switchLayout":{"storage":{"start":{"stage":"IMAGE_STAGE_FILE_IMAGE"},"length":"3"},"entrySize":"2","absolute":true}}),
        json!({"switchLayout":{"storage":{"start":{"stage":"IMAGE_STAGE_FILE_IMAGE"},"length":"4"},"entrySize":"2","absolute":false}}),
        json!({"crossReference":{"kind":"CROSS_REFERENCE_KIND_CALL","membership":"REFERENCE_MEMBERSHIP_INCLUDED"}}),
        json!({"callingConvention":{"parameter":{"storage":{"size":"8","pieces":[{}]}}}}),
        json!({"callingConvention":{"return":{"storage":{"size":"8","pieces":[{"register":{"register":{"xmm":256},"size":"8"}}]}}}}),
        json!({"callingConvention":{"parameter":{"storage":{"size":"8","pieces":[{"register":{"register":{"general":"X86_GENERAL_REGISTER32_EAX"},"offset":"32","size":"8"}}]}}}}),
        json!({"prototype":{}}),
        json!({"prototype":{"parameterType":{}}}),
        json!({"dataType":{"shape":{}}}),
        json!({"dataType":{"shape":{"array":{"element":{"typeId":"a".repeat(64)}}}}}),
        json!({"dataType":{"fieldType":{}}}),
        json!({"dataType":{"fieldObservedInteger":{}}}),
        json!({"dataType":{"observedInteger":{"signedBytesBe":""}}}),
        json!({"dataType":{"observedInteger":{"signedBytesBe":"AAA="}}}),
    ];
    for value in malformed {
        let response = harness
            .annotation(&who)
            .decide_fact(request(subject(), value.clone()))
            .await;
        assert_eq!(
            response.unwrap_err().code,
            ErrorCode::InvalidArgument,
            "{value}"
        );
    }
    for invalid in [
        wire::DecideFactRequest::default(),
        wire::DecideFactRequest {
            subject: ElementMapping::subject_reference(subject()).into(),
            ..Default::default()
        },
    ] {
        assert_eq!(
            harness
                .annotation(&who)
                .decide_fact(invalid)
                .await
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
    }
    assert_eq!(
        harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap(),
        before
    );
}

#[tokio::test]
async fn exact_utf8_string_bounds_and_collection_budgets_apply_before_decisions() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    for (key, limit) in [
        ("name", 4096),
        ("comment", 65536),
        ("callingConvention", 256),
    ] {
        for (size, accepted) in [(limit, true), (limit + 1, false)] {
            let text = "a".repeat(size);
            let value = match key {
                "name" => json!({"name":{"name":text,"role":"NAME_ROLE_PRIMARY"}}),
                "comment" => json!({"comment":text}),
                _ => json!({"callingConvention":{"label":text}}),
            };
            let response = harness
                .annotation(&who)
                .decide_fact(request(subject(), value))
                .await;
            if accepted {
                response.unwrap();
            } else {
                assert_eq!(response.unwrap_err().code, ErrorCode::InvalidArgument);
            }
        }
    }
    let unicode = json!({"name":{"name":"名".repeat(1366),"role":"NAME_ROLE_ALIAS"}});
    assert_eq!(
        harness
            .annotation(&who)
            .decide_fact(request(subject(), unicode))
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
    for (limit, accepted) in [(1, false), (2, true)] {
        let prepared = Harness::new();
        let input = prepared.load_small_image(&who).await;
        let bounded = prepared.reopened_with_config(
            OperationsConfig::builder()
                .bounds(ResourceBounds::builder().entry_count(limit).build())
                .build(),
        );
        let element = ElementMapping::element(&crate::support::code_reference(&input)).unwrap();
        let value = json!({"callTargets":{"extent":"SET_EXTENT_OPEN","members":[{"stage":"IMAGE_STAGE_RUNTIME_IMAGE","address":"4198400"},{"stage":"IMAGE_STAGE_RUNTIME_IMAGE","address":"4198400"}]}});
        let response = bounded
            .annotation(&who)
            .decide_fact(request(element, value))
            .await;
        if accepted {
            response.unwrap();
            assert_eq!(
                bounded
                    .api
                    .operations()
                    .claims(element)
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed")
                    .len(),
                1
            );
        } else {
            assert_eq!(response.unwrap_err().code, ErrorCode::ResourceExhausted);
            assert_eq!(
                bounded
                    .api
                    .operations()
                    .claims(element)
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed"),
                Vec::new()
            );
        }
    }
}

#[test]
fn canonical_integer_inputs_keep_values_beyond_machine_width_and_typed_refusals() {
    use precision_types::{IntegerValue, IntegerValueParseError};
    use std::error::Error;
    let expected = FactValue::DataType {
        assertion: DataTypeAssertion::ObservedInteger {
            value: IntegerValue::from_signed_bytes_be(&[vec![1], vec![0; 512]].concat()),
        },
    };
    let output = ClaimMapping::claim(&mapping_claim(
        subject(),
        expected.clone(),
        SourceClass::HumanDecision,
    ));
    let bytes = output.value.encode_to_vec();
    let value = wire::ClaimValue::decode_from_slice(&bytes).unwrap();
    assert_eq!(
        ClaimInputMapping::value(&value, &ResourceBounds::default()).unwrap(),
        expected
    );
    let invalid =
        serde_json::from_value(json!({"dataType":{"observedInteger":{"signedBytesBe":"AAA="}}}))
            .unwrap();
    let error = ClaimInputMapping::value(&invalid, &ResourceBounds::default()).unwrap_err();
    assert_eq!(
        error
            .source()
            .unwrap()
            .downcast_ref::<IntegerValueParseError>(),
        Some(&IntegerValueParseError::RedundantSignExtension)
    );
}

fn assert_input_round_trip(value: FactValue) {
    let claim = mapping_claim(subject(), value, SourceClass::HumanDecision);
    let record = ClaimMapping::claim(&claim);
    let from_binary = wire::ClaimValue::decode_from_slice(&record.value.encode_to_vec()).unwrap();
    let from_json =
        serde_json::from_str::<wire::ClaimValue>(&serde_json::to_string(&*record.value).unwrap())
            .unwrap();
    for value in [from_binary, from_json] {
        assert_eq!(
            &ClaimInputMapping::value(&value, &ResourceBounds::default()).unwrap(),
            claim.content().value()
        );
    }
}

#[test]
fn every_semantic_shape_preserves_referenced_identity_and_explicit_unknowns() {
    use precision_binary_model::ElementCount;
    use precision_types::{
        ArrayExtent, PrimitiveEncoding, Qualifier, RecordKind, ReferenceKind, TypeShape,
    };
    let target = TypeId::from_digest([7; 32]);
    let mut shapes = vec![
        TypeShape::Pointer { target },
        TypeShape::Alias { target },
        TypeShape::Function {},
    ];
    for encoding in [
        PrimitiveEncoding::Void,
        PrimitiveEncoding::Boolean,
        PrimitiveEncoding::SignedInteger,
        PrimitiveEncoding::UnsignedInteger,
        PrimitiveEncoding::Float,
        PrimitiveEncoding::ComplexFloat,
        PrimitiveEncoding::Character,
        PrimitiveEncoding::SignedCharacter,
        PrimitiveEncoding::UnsignedCharacter,
    ] {
        shapes.push(TypeShape::Primitive { encoding });
    }
    for category in [RecordKind::Structure, RecordKind::Class, RecordKind::Union] {
        shapes.push(TypeShape::Record { category });
    }
    for category in [ReferenceKind::Lvalue, ReferenceKind::Rvalue] {
        shapes.push(TypeShape::Reference { target, category });
    }
    for qualifier in [Qualifier::Const, Qualifier::Volatile, Qualifier::Restrict] {
        shapes.push(TypeShape::Qualified { target, qualifier });
    }
    for underlying in [None, Some(target)] {
        shapes.push(TypeShape::Enumeration { underlying });
    }
    for extent in [
        ArrayExtent::Unknown {},
        ArrayExtent::Known {
            count: ElementCount::new(0),
        },
        ArrayExtent::Known {
            count: ElementCount::new(u64::MAX),
        },
    ] {
        shapes.push(TypeShape::Array {
            element: target,
            extent,
        });
    }
    for shape in shapes {
        assert_input_round_trip(FactValue::DataType {
            assertion: DataTypeAssertion::Shape { shape },
        });
    }
}

#[test]
fn every_data_and_prototype_property_keeps_extreme_quantities_and_field_identity() {
    use precision_abi::{ParameterIndex, ReturnIndex};
    use precision_binary_model::{BitCount, ElementCount};
    use precision_claims::PrototypeAssertion;
    use precision_types::{FieldIndex, FieldName, FieldPresence, IntegerValue, ParameterListKind};
    let type_id = TypeId::from_digest([7; 32]);
    let index = FieldIndex::new(u32::MAX);
    let bits = BitCount::new(u64::MAX);
    let properties = vec![
        DataTypeAssertion::Type { type_id },
        DataTypeAssertion::Size { bits },
        DataTypeAssertion::MinimumSize { bits },
        DataTypeAssertion::FieldPresence {
            index,
            presence: FieldPresence::Present,
        },
        DataTypeAssertion::FieldPresence {
            index,
            presence: FieldPresence::Absent,
        },
        DataTypeAssertion::FieldName {
            index,
            name: FieldName::new("namespace::名").unwrap(),
        },
        DataTypeAssertion::FieldType { index, type_id },
        DataTypeAssertion::FieldOffset { index, bits },
        DataTypeAssertion::FieldSize { index, bits },
        DataTypeAssertion::FieldMinimumSize { index, bits },
        DataTypeAssertion::ObservedInteger {
            value: IntegerValue::from_signed_bytes_be(&[128]),
        },
        DataTypeAssertion::FieldObservedInteger {
            index,
            value: IntegerValue::from_signed_bytes_be(&[0, 128]),
        },
    ];
    for assertion in properties {
        assert_input_round_trip(FactValue::DataType { assertion });
    }
    let prototypes = [
        PrototypeAssertion::Type { type_id },
        PrototypeAssertion::ParameterType {
            index: ParameterIndex::new(u32::MAX),
            type_id,
        },
        PrototypeAssertion::ReturnType {
            index: ReturnIndex::new(u32::MAX),
            type_id,
        },
        PrototypeAssertion::ParameterCount {
            count: ElementCount::new(0),
        },
        PrototypeAssertion::ParameterCount {
            count: ElementCount::new(u64::MAX),
        },
        PrototypeAssertion::ParameterList {
            kind: ParameterListKind::Fixed,
        },
        PrototypeAssertion::ParameterList {
            kind: ParameterListKind::Variadic,
        },
    ];
    let address = Element::new(
        precision_binary_model::InputIdentity::of_content(b"prototype input"),
        StageAddress::FileImage(FileOffset::new(0)),
    );
    for assertion in prototypes {
        assert_input_round_trip(FactValue::DataType {
            assertion: DataTypeAssertion::Prototype { assertion },
        });
        let claim = mapping_claim(
            address,
            FactValue::Prototype { assertion },
            SourceClass::HumanDecision,
        );
        let record = ClaimMapping::claim(&claim);
        assert_eq!(
            ClaimInputMapping::value(&record.value, &ResourceBounds::default()).unwrap(),
            FactValue::Prototype { assertion }
        );
    }
}

#[test]
fn abi_inputs_preserve_every_register_bank_partial_storage_and_stack_displacement() {
    use precision_abi::{
        ParameterIndex, RegisterSlice, ReturnIndex, StackLocation, StorageLocation, StoragePiece,
        ValueStorage,
    };
    use precision_binary_model::{
        BitCount, ByteCount, ByteDisplacement, X86Register, X86Register32, X86RegisterIndex,
    };
    use precision_claims::ConventionAssertion;
    let mut registers = [
        X86Register32::Eax,
        X86Register32::Ecx,
        X86Register32::Edx,
        X86Register32::Ebx,
        X86Register32::Esp,
        X86Register32::Ebp,
        X86Register32::Esi,
        X86Register32::Edi,
    ]
    .map(|register| X86Register::General { register })
    .to_vec();
    let index = X86RegisterIndex::new(7).unwrap();
    registers.extend([
        X86Register::FloatingPoint { index },
        X86Register::Mmx { index },
        X86Register::Xmm { index },
    ]);
    for register in registers {
        let slice = RegisterSlice::builder()
            .register(register)
            .offset(BitCount::new(1))
            .size(BitCount::new(7))
            .build()
            .unwrap();
        let piece = StoragePiece::builder()
            .value_offset(BitCount::new(1))
            .location(StorageLocation::Register { slice })
            .build();
        let storage = ValueStorage::builder()
            .size(BitCount::new(8))
            .pieces(vec![piece])
            .build()
            .unwrap();
        for assertion in [
            ConventionAssertion::ParameterLocation {
                index: ParameterIndex::new(u32::MAX),
                storage: storage.clone(),
            },
            ConventionAssertion::ReturnLocation {
                index: ReturnIndex::new(u32::MAX),
                storage,
            },
        ] {
            assert_input_round_trip(FactValue::CallingConvention { assertion });
        }
    }
    for offset in [i64::MIN, i64::MAX] {
        let location = StackLocation::builder()
            .offset(ByteDisplacement::new(offset))
            .size(BitCount::new(8))
            .build()
            .unwrap();
        let storage = ValueStorage::builder()
            .size(BitCount::new(16))
            .pieces(vec![
                StoragePiece::builder()
                    .value_offset(BitCount::new(8))
                    .location(StorageLocation::Stack { location })
                    .build(),
            ])
            .build()
            .unwrap();
        assert_input_round_trip(FactValue::CallingConvention {
            assertion: ConventionAssertion::ReturnLocation {
                index: ReturnIndex::new(1),
                storage,
            },
        });
    }
    for bytes in [0, u64::MAX] {
        assert_input_round_trip(FactValue::CallingConvention {
            assertion: ConventionAssertion::StackCleanup {
                bytes: ByteCount::new(bytes),
            },
        });
    }
}

#[test]
fn split_return_inputs_preserve_independent_register_pieces() {
    use precision_abi::{RegisterSlice, ReturnIndex, StorageLocation, StoragePiece, ValueStorage};
    use precision_binary_model::{BitCount, X86Register, X86Register32};
    use precision_claims::ConventionAssertion;
    let pieces = [(0, X86Register32::Ebx), (32, X86Register32::Ecx)]
        .into_iter()
        .map(|(offset, register)| {
            StoragePiece::builder()
                .value_offset(BitCount::new(offset))
                .location(StorageLocation::Register {
                    slice: RegisterSlice::builder()
                        .register(X86Register::General { register })
                        .offset(BitCount::new(0))
                        .size(BitCount::new(32))
                        .build()
                        .unwrap(),
                })
                .build()
        })
        .collect();
    let storage = ValueStorage::builder()
        .size(BitCount::new(64))
        .pieces(pieces)
        .build()
        .unwrap();
    assert_input_round_trip(FactValue::CallingConvention {
        assertion: ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(1),
            storage,
        },
    });
}

#[test]
fn raw_range_and_abi_piece_counts_consume_budget_before_deduplication() {
    let range = json!({"start":{"stage":"IMAGE_STAGE_FILE_IMAGE","address":"512"},"length":"1"});
    let piece =
        json!({"register":{"register":{"general":"X86_GENERAL_REGISTER32_EAX"},"size":"32"}});
    let storage = json!({"size":"32","pieces":[piece.clone(),piece]});
    for value in [
        json!({"functionBoundaries":{"ranges":[range.clone(),range]}}),
        json!({"callingConvention":{"parameter":{"storage":storage.clone()}}}),
        json!({"callingConvention":{"return":{"storage":storage}}}),
    ] {
        let input: wire::ClaimValue = serde_json::from_value(value).unwrap();
        let refused = ResourceBounds::builder().entry_count(1).build();
        assert_eq!(
            ClaimInputMapping::value(&input, &refused).unwrap_err().code,
            ErrorCode::ResourceExhausted
        );
        let allowed = ResourceBounds::builder().entry_count(2).build();
        ClaimInputMapping::value(&input, &allowed).unwrap();
    }
}

#[tokio::test]
async fn retained_record_budget_refuses_new_decisions_without_changing_the_pin() {
    let harness = Harness::with_config(
        OperationsConfig::builder()
            .bounds(ResourceBounds::builder().project_record_count(1).build())
            .build(),
    );
    let who = human("cli", "alice");
    let client = harness.annotation(&who);
    let first = request(subject(), json!({"dataType":{"size":"8"}}));
    let receipt = client
        .decide_fact(first.clone())
        .await
        .unwrap()
        .into_owned();
    let before = harness.api.operations().claims(subject()).unwrap();
    let refused = client
        .decide_fact(request(subject(), json!({"dataType":{"size":"16"}})))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ResourceExhausted);
    assert_eq!(harness.api.operations().claims(subject()).unwrap(), before);
    assert_eq!(
        client.decide_fact(first).await.unwrap().into_owned(),
        receipt
    );
}
