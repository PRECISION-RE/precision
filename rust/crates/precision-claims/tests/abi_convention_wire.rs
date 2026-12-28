//! Checked ABI storage and complete calling-convention traversal.

use precision_abi::{
    CallingConventionName, ParameterIndex, RegisterSlice, ReturnIndex, StackLocation, StorageError,
    ValueStorage,
};
use precision_binary_model::{
    BitCount, ByteCount, ByteDisplacement, X86Register, X86Register32, X86RegisterIndex,
};
use precision_claims::ConventionAssertion;

mod wire_support;
use wire_support::assert_root;

#[test]
fn all_register_identities_preserve_borrowed_bits_and_checked_source_limits() {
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
    for index in 0..8 {
        let index = X86RegisterIndex::new(index).unwrap();
        registers.extend([
            X86Register::FloatingPoint { index },
            X86Register::Mmx { index },
            X86Register::Xmm { index },
        ]);
    }
    assert_eq!(registers.len(), 32);
    for register in registers {
        let slice = RegisterSlice::builder()
            .register(register)
            .offset(BitCount::new(0))
            .size(register.width())
            .build()
            .unwrap();
        let expected = serde_json::json!({
            "register": serde_json::to_value(register).unwrap(),
            "offset": "0", "size": register.width().get().to_string(),
        });
        assert_eq!(serde_json::to_value(slice).unwrap(), expected);
        assert_root(&slice, &expected);
        assert_eq!(
            serde_json::from_value::<RegisterSlice>(expected).unwrap(),
            slice
        );
        assert_eq!(
            format!("{slice:?}"),
            format!(
                "RegisterSlice {{ register: {register:?}, offset: {:?}, size: {:?} }}",
                BitCount::new(0),
                register.width(),
            )
        );
        assert!(matches!(
            RegisterSlice::builder()
                .register(register)
                .offset(register.width())
                .size(BitCount::new(1))
                .build(),
            Err(StorageError::OutsideRegister { .. })
        ));
    }
    for index in [8, u8::MAX] {
        assert!(X86RegisterIndex::new(index).is_err());
        assert!(serde_json::from_value::<X86RegisterIndex>(index.into()).is_err());
    }
}

#[test]
fn signed_stack_offsets_keep_decimal_spelling_and_nonempty_validation() {
    for offset in [i64::MIN, -1, 0, 1, i64::MAX] {
        for size in [1, u64::MAX] {
            let location = StackLocation::builder()
                .offset(ByteDisplacement::new(offset))
                .size(BitCount::new(size))
                .build()
                .unwrap();
            let expected = serde_json::json!({
                "offset": offset.to_string(), "size": size.to_string(),
            });
            for _ in 0..2 {
                assert_root(&location, &expected);
            }
            assert_eq!(serde_json::to_value(location).unwrap(), expected);
            assert_eq!(
                serde_json::from_value::<StackLocation>(expected).unwrap(),
                location
            );
            assert_eq!(
                format!("{location:?}"),
                format!(
                    "StackLocation {{ offset: {:?}, size: {:?} }}",
                    ByteDisplacement::new(offset),
                    BitCount::new(size),
                )
            );
        }
    }
    assert!(matches!(
        StackLocation::builder()
            .offset(ByteDisplacement::new(0))
            .size(BitCount::new(0))
            .build(),
        Err(StorageError::ZeroStackSize)
    ));
    assert!(serde_json::from_str::<StackLocation>(r#"{"offset":"0","size":"0"}"#).is_err());
}

#[test]
fn storage_normalizes_adjacent_duplicates_and_retains_explicit_gaps() {
    let first = serde_json::json!({"value_offset":"0","location":{
        "kind":"register","slice":{"register":{"bank":"general","register":"Eax"},
        "offset":"0","size":"8"}}});
    let adjacent = serde_json::json!({"value_offset":"8","location":{
        "kind":"register","slice":{"register":{"bank":"general","register":"Eax"},
        "offset":"8","size":"8"}}});
    let stack = serde_json::json!({"value_offset":"32","location":{
        "kind":"stack","location":{"offset":"-4","size":"16"}}});
    let source = serde_json::json!({"size":"64","pieces":[stack,adjacent,first,first]});
    let storage: ValueStorage = serde_json::from_value(source).unwrap();
    let expected = serde_json::json!({"size":"64","pieces":[
        {"value_offset":"0","location":{"kind":"register","slice":{
            "register":{"bank":"general","register":"Eax"},"offset":"0","size":"16"}}},
        stack,
    ]});
    assert_eq!(storage.pieces().count(), 2);
    assert!(!storage.is_complete());
    assert_eq!(serde_json::to_value(&storage).unwrap(), expected);
    for _ in 0..2 {
        assert_root(&storage, &expected);
    }
    assert_eq!(
        serde_json::from_value::<ValueStorage>(expected).unwrap(),
        storage
    );
    let pieces = nonempty::NonEmpty::from_vec(storage.pieces().copied().collect()).unwrap();
    assert_eq!(
        format!("{storage:?}"),
        format!(
            "ValueStorage {{ size: {:?}, pieces: {pieces:?} }}",
            BitCount::new(64),
        )
    );
    assert!(matches!(
        ValueStorage::builder()
            .size(BitCount::new(64))
            .pieces(Vec::new())
            .build(),
        Err(StorageError::NoPieces)
    ));
}

#[test]
fn all_convention_components_keep_full_storage_and_bounded_labels() {
    let storage: ValueStorage = serde_json::from_value(serde_json::json!({
        "size":"64","pieces":[{"value_offset":"0","location":{
            "kind":"stack","location":{"offset":i64::MIN.to_string(),"size":"64"}}}],
    }))
    .unwrap();
    let mut assertions = vec![ConventionAssertion::Label {
        name: CallingConventionName::new("custom_é_𐀀").unwrap(),
    }];
    for index in [0, u32::MAX] {
        assertions.extend([
            ConventionAssertion::ParameterLocation {
                index: ParameterIndex::new(index),
                storage: storage.clone(),
            },
            ConventionAssertion::ReturnLocation {
                index: ReturnIndex::new(index),
                storage: storage.clone(),
            },
        ]);
    }
    for bytes in [0, u64::MAX] {
        assertions.push(ConventionAssertion::StackCleanup {
            bytes: ByteCount::new(bytes),
        });
    }
    for assertion in assertions {
        let expected = serde_json::to_value(&assertion).unwrap();
        for _ in 0..2 {
            assert_root(&assertion.wire_view(), &expected);
        }
        assert_eq!(
            serde_json::from_value::<ConventionAssertion>(expected).unwrap(),
            assertion
        );
    }
}
