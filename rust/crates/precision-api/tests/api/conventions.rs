use crate::support::{address, mapping_claim, survives};
use precision_abi::{
    CallingConventionName, ParameterIndex, RegisterSlice, ReturnIndex, StackLocation,
    StorageLocation, StoragePiece, ValueStorage,
};
use precision_api::{AnnotationMapping, ElementMapping};
use precision_binary_model::{
    BitCount, ByteCount, ByteDisplacement, FileOffset, InputIdentity, StageAddress, X86Register,
    X86Register32, X86RegisterIndex,
};
use precision_claims::{
    ConflictRecord, ConventionAssertion, Element, FactComponent, FactValue, Policy, SourceClass,
    resolve,
};
use precision_contract::precision::abi::v1::{
    X86GeneralRegister32 as G, convention_assertion, storage_piece, x86register,
};
use precision_contract::precision::annotation::v1::{
    self as annotation, constraint_violation, fact_component,
};

fn convention_storage(
    register: precision_binary_model::X86Register32,
) -> precision_abi::ValueStorage {
    ValueStorage::builder()
        .size(BitCount::new(32))
        .pieces(vec![
            StoragePiece::builder()
                .value_offset(BitCount::new(0))
                .location(StorageLocation::Register {
                    slice: RegisterSlice::builder()
                        .register(X86Register::General { register })
                        .offset(BitCount::new(0))
                        .size(BitCount::new(32))
                        .build()
                        .unwrap(),
                })
                .build(),
        ])
        .build()
        .unwrap()
}

fn convention_assertions() -> [(
    precision_claims::ConventionAssertion,
    precision_claims::ConventionAssertion,
); 4] {
    [
        (
            ConventionAssertion::Label {
                name: CallingConventionName::new("human.custom").unwrap(),
            },
            ConventionAssertion::Label {
                name: CallingConventionName::new("byte.proof").unwrap(),
            },
        ),
        (
            ConventionAssertion::ParameterLocation {
                index: ParameterIndex::new(u32::MAX),
                storage: convention_storage(X86Register32::Ecx),
            },
            ConventionAssertion::ParameterLocation {
                index: ParameterIndex::new(u32::MAX),
                storage: convention_storage(X86Register32::Edx),
            },
        ),
        (
            ConventionAssertion::ReturnLocation {
                index: ReturnIndex::new(0),
                storage: convention_storage(X86Register32::Ebx),
            },
            ConventionAssertion::ReturnLocation {
                index: ReturnIndex::new(0),
                storage: convention_storage(X86Register32::Eax),
            },
        ),
        (
            ConventionAssertion::StackCleanup {
                bytes: ByteCount::new(0),
            },
            ConventionAssertion::StackCleanup {
                bytes: ByteCount::new(u64::MAX),
            },
        ),
    ]
}

fn assert_convention_conflicts(
    entry: Element,
    records: &[precision_claims::ConflictRecord],
    response: &precision_contract::precision::annotation::v1::ListConflictsResponse,
    claims: &[precision_claims::Claim],
    assertions: &[(
        precision_claims::ConventionAssertion,
        precision_claims::ConventionAssertion,
    )],
) {
    for (domain, wire) in records.iter().zip(&response.conflicts) {
        assert_eq!(
            ElementMapping::element(wire.element.as_option().unwrap()).unwrap(),
            entry
        );
        assert_eq!(
            wire.kind.as_known(),
            Some(annotation::FactKind::FACT_KIND_CALLING_CONVENTION)
        );
        match domain.conflict().fact().component() {
            None => assert!(wire.component.as_option().is_none()),
            Some(FactComponent::Parameter { index }) => assert_eq!(
                wire.component.as_option().unwrap().component,
                Some(fact_component::Component::Parameter(index.get()))
            ),
            Some(FactComponent::Return { index }) => assert_eq!(
                wire.component.as_option().unwrap().component,
                Some(fact_component::Component::Return(index.get()))
            ),
            Some(FactComponent::StackCleanup {}) => assert!(matches!(
                wire.component.as_option().unwrap().component,
                Some(fact_component::Component::StackCleanup(_))
            )),
            Some(
                FactComponent::TypeShape {}
                | FactComponent::TypeSize {}
                | FactComponent::Field { .. }
                | FactComponent::ParameterCount {}
                | FactComponent::ParameterList {},
            ) => panic!("convention fixture has an ABI component"),
        }
        if let Some(constraint) = wire.constraint.as_option() {
            let Some(constraint_violation::Evidence::CallingConventionProof(proof)) =
                constraint.evidence.as_ref()
            else {
                panic!("typed ABI proof")
            };
            assert_eq!(proof.effective.len(), 1);
            assert_eq!(proof.proofs.len(), 1);
            let selected = &proof.effective[0];
            let byte = &proof.proofs[0];
            let expected_index = assertions
                .iter()
                .position(|(human, _)| {
                    human.fact_component() == domain.conflict().fact().component()
                })
                .unwrap()
                * 2;
            assert_eq!(selected.claims, [claims[expected_index].id().to_string()]);
            assert_eq!(byte.claims, [claims[expected_index + 1].id().to_string()]);
            match selected
                .assertion
                .as_option()
                .unwrap()
                .assertion
                .as_ref()
                .unwrap()
            {
                convention_assertion::Assertion::Label(label) => {
                    assert_eq!(label, "human.custom");
                }
                convention_assertion::Assertion::Parameter(parameter) => {
                    assert_eq!(parameter.index, u32::MAX);
                }
                convention_assertion::Assertion::Return(output) => assert_eq!(output.index, 0),
                convention_assertion::Assertion::StackCleanup(bytes) => {
                    assert_eq!(*bytes, 0);
                    assert_eq!(
                        byte.assertion.as_option().unwrap().assertion,
                        Some(convention_assertion::Assertion::StackCleanup(u64::MAX))
                    );
                }
            }
            assert!(wire.interrupts);
        }
    }
}

fn register_and_stack_storage(
    register: precision_binary_model::X86Register,
) -> (precision_abi::ValueStorage, precision_abi::ValueStorage) {
    let width = register.width();
    let known = ValueStorage::builder()
        .size(width)
        .pieces(vec![
            StoragePiece::builder()
                .value_offset(BitCount::new(0))
                .location(StorageLocation::Register {
                    slice: RegisterSlice::builder()
                        .register(register)
                        .offset(BitCount::new(0))
                        .size(width)
                        .build()
                        .unwrap(),
                })
                .build(),
        ])
        .build()
        .unwrap();
    let on_stack = ValueStorage::builder()
        .size(width)
        .pieces(vec![
            StoragePiece::builder()
                .value_offset(BitCount::new(0))
                .location(StorageLocation::Stack {
                    location: StackLocation::builder()
                        .offset(ByteDisplacement::new(i64::MIN))
                        .size(width)
                        .build()
                        .unwrap(),
                })
                .build(),
        ])
        .build()
        .unwrap();
    (known, on_stack)
}

fn assert_abi_projection(
    response: &precision_contract::precision::annotation::v1::ListConflictsResponse,
    register: precision_binary_model::X86Register,
    expected: Option<precision_contract::precision::abi::v1::X86GeneralRegister32>,
) {
    let width = register.width();
    let constraint = response
        .conflicts
        .iter()
        .find_map(|conflict| conflict.constraint.as_option())
        .unwrap();
    let Some(constraint_violation::Evidence::CallingConventionProof(proof)) =
        constraint.evidence.as_ref()
    else {
        panic!("ABI proof")
    };
    let Some(convention_assertion::Assertion::Return(output)) = proof.effective[0]
        .assertion
        .as_option()
        .unwrap()
        .assertion
        .as_ref()
    else {
        panic!("return storage")
    };
    let storage = output.storage.as_option().unwrap();
    assert_eq!(storage.size, width.get());
    let Some(storage_piece::Location::Register(slice)) = storage.pieces[0].location.as_ref() else {
        panic!("register location")
    };
    let actual = slice
        .register
        .as_option()
        .unwrap()
        .register
        .as_ref()
        .unwrap();
    match register {
        X86Register::General { .. } => assert_eq!(
            actual,
            &x86register::Register::General(expected.unwrap().into())
        ),
        X86Register::FloatingPoint { .. } => {
            assert_eq!(actual, &x86register::Register::FloatingPoint(7));
        }
        X86Register::Mmx { .. } => assert_eq!(actual, &x86register::Register::Mmx(7)),
        X86Register::Xmm { .. } => assert_eq!(actual, &x86register::Register::Xmm(7)),
    }
    let Some(convention_assertion::Assertion::Return(output)) = proof.proofs[0]
        .assertion
        .as_option()
        .unwrap()
        .assertion
        .as_ref()
    else {
        panic!("stack return")
    };
    let Some(storage_piece::Location::Stack(stack)) = output.storage.as_option().unwrap().pieces[0]
        .location
        .as_ref()
    else {
        panic!("stack location")
    };
    assert_eq!(stack.offset, i64::MIN);
    assert_eq!(stack.size, width.get());
}

#[test]
fn convention_conflicts_preserve_component_identity_and_typed_proof_support() {
    let identity = InputIdentity::of_content(b"image");
    for stage in [
        StageAddress::FileImage(FileOffset::new(0x1000)),
        StageAddress::RuntimeImage(address(0x1000)),
    ] {
        let entry = Element::new(identity, stage);
        let assertions = convention_assertions();
        let claims: Vec<_> = assertions
            .iter()
            .flat_map(|(human, proof)| {
                [
                    (human, SourceClass::HumanDecision),
                    (proof, SourceClass::BinaryDerivedProof),
                ]
            })
            .map(|(assertion, source)| {
                mapping_claim(
                    entry,
                    FactValue::CallingConvention {
                        assertion: assertion.clone(),
                    },
                    source,
                )
            })
            .collect();
        let result = resolve(&claims, &Policy::default(), &[identity]);
        let records: Vec<_> = result
            .conflicts()
            .iter()
            .cloned()
            .map(ConflictRecord::open)
            .collect();
        let response = AnnotationMapping::conflicts(&records);
        assert_eq!(response.conflicts.len(), 8);
        assert_convention_conflicts(entry, &records, &response, &claims, &assertions);
        survives(&response);
        let json = serde_json::to_string(&response).unwrap();
        assert!(json.contains("18446744073709551615"));
    }
}

#[test]
fn abi_projection_preserves_every_register_bank_and_signed_stack_boundaries() {
    let registers = [
        X86Register32::Eax,
        X86Register32::Ecx,
        X86Register32::Edx,
        X86Register32::Ebx,
        X86Register32::Esp,
        X86Register32::Ebp,
        X86Register32::Esi,
        X86Register32::Edi,
    ];
    let expected = [
        G::X86_GENERAL_REGISTER32_EAX,
        G::X86_GENERAL_REGISTER32_ECX,
        G::X86_GENERAL_REGISTER32_EDX,
        G::X86_GENERAL_REGISTER32_EBX,
        G::X86_GENERAL_REGISTER32_ESP,
        G::X86_GENERAL_REGISTER32_EBP,
        G::X86_GENERAL_REGISTER32_ESI,
        G::X86_GENERAL_REGISTER32_EDI,
    ];
    let index = X86RegisterIndex::new(7).unwrap();
    let mut locations: Vec<_> = registers
        .into_iter()
        .map(|register| X86Register::General { register })
        .collect();
    locations.extend([
        X86Register::FloatingPoint { index },
        X86Register::Mmx { index },
        X86Register::Xmm { index },
    ]);
    let identity = InputIdentity::of_content(b"image");
    let entry = Element::new(identity, StageAddress::RuntimeImage(address(0x1000)));
    for (position, register) in locations.into_iter().enumerate() {
        let (known, on_stack) = register_and_stack_storage(register);
        let claims = [
            (known, SourceClass::HumanDecision),
            (on_stack, SourceClass::BinaryDerivedProof),
        ]
        .map(|(storage, source)| {
            mapping_claim(
                entry,
                FactValue::CallingConvention {
                    assertion: ConventionAssertion::ReturnLocation {
                        index: ReturnIndex::new(u32::try_from(position).unwrap()),
                        storage,
                    },
                },
                source,
            )
        });
        let result = resolve(&claims, &Policy::default(), &[identity]);
        let records: Vec<_> = result
            .conflicts()
            .iter()
            .cloned()
            .map(ConflictRecord::open)
            .collect();
        let response = AnnotationMapping::conflicts(&records);
        assert_abi_projection(&response, register, expected.get(position).copied());
        survives(&response);
        assert!(
            serde_json::to_string(&response)
                .unwrap()
                .contains("-9223372036854775808")
        );
    }
}
