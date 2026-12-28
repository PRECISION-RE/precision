//! Storage fixtures from Win32 conventions and independent bit-mapping requirements.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use precision_abi::{
    ParameterIndex, RegisterSlice, ReturnIndex, StackLocation, StorageLocation, StoragePiece,
    ValueStorage,
};
use precision_binary_model::{BitCount, ByteDisplacement, X86Register, X86Register32};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

fn register_piece(value_offset: u64, register: X86Register32) -> StoragePiece {
    StoragePiece::builder()
        .value_offset(BitCount::new(value_offset))
        .location(StorageLocation::Register {
            slice: RegisterSlice::builder()
                .register(X86Register::General { register })
                .offset(BitCount::new(0))
                .size(BitCount::new(32))
                .build()
                .unwrap(),
        })
        .build()
}
fn storage(size: u64, pieces: Vec<StoragePiece>) -> ValueStorage {
    ValueStorage::builder()
        .size(BitCount::new(size))
        .pieces(pieces)
        .build()
        .unwrap()
}
fn register(register: X86Register32) -> ValueStorage {
    storage(32, vec![register_piece(0, register)])
}

#[test]
fn fastcall_and_thiscall_fixtures_keep_ecx_edx_and_entry_stack_coordinates() {
    let first = register(X86Register32::Ecx);
    let second = register(X86Register32::Edx);
    let on_stack = storage(
        32,
        vec![
            StoragePiece::builder()
                .value_offset(BitCount::new(0))
                .location(StorageLocation::Stack {
                    location: StackLocation::builder()
                        .offset(ByteDisplacement::new(4))
                        .size(BitCount::new(32))
                        .build()
                        .unwrap(),
                })
                .build(),
        ],
    );
    let fastcall = BTreeMap::from([
        (ParameterIndex::new(0), first.clone()),
        (ParameterIndex::new(1), second.clone()),
        (ParameterIndex::new(2), on_stack.clone()),
    ]);
    assert_eq!(fastcall.get(&ParameterIndex::new(0)), Some(&first));
    assert_eq!(fastcall.get(&ParameterIndex::new(1)), Some(&second));
    assert_eq!(fastcall.get(&ParameterIndex::new(2)), Some(&on_stack));
    let thiscall = BTreeMap::from([
        (ParameterIndex::new(0), first),
        (ParameterIndex::new(1), on_stack),
    ]);
    assert_eq!(thiscall.len(), 2);
    assert_ne!(thiscall.get(&ParameterIndex::new(1)), Some(&second));
}

#[test]
fn custom_division_outputs_preserve_register_order_and_secondary_return_identity() {
    let quotient = storage(
        64,
        vec![
            register_piece(0, X86Register32::Eax),
            register_piece(32, X86Register32::Edx),
        ],
    );
    let remainder = storage(
        64,
        vec![
            register_piece(0, X86Register32::Ecx),
            register_piece(32, X86Register32::Ebx),
        ],
    );
    let outputs = BTreeMap::from([
        (ReturnIndex::new(0), quotient),
        (ReturnIndex::new(1), remainder.clone()),
    ]);
    let actual: Vec<_> = outputs
        .get(&ReturnIndex::new(1))
        .unwrap()
        .pieces()
        .map(|piece| {
            let StorageLocation::Register { slice } = piece.location() else {
                panic!("remainder pieces occupy registers")
            };
            (piece.value_offset().get(), slice.register())
        })
        .collect();
    assert_eq!(
        actual,
        [
            (
                0,
                X86Register::General {
                    register: X86Register32::Ecx
                }
            ),
            (
                32,
                X86Register::General {
                    register: X86Register32::Ebx
                }
            )
        ]
    );
    assert!(remainder.is_complete());
    let reversed = storage(
        64,
        vec![
            register_piece(0, X86Register32::Ebx),
            register_piece(32, X86Register32::Ecx),
        ],
    );
    assert_ne!(remainder, reversed);
}

proptest! {
    #[test]
    fn accepted_stack_mappings_match_independent_value_and_physical_bit_sets(raw in prop::collection::vec((0u64..64, -4i64..12, 1u64..17), 0..12)) {
        let unique: BTreeSet<_> = raw.iter().copied().collect();
        let mut value_bits = BTreeSet::new();
        let mut physical_bits = BTreeSet::new();
        let mut expected_mapping = BTreeSet::new();
        let mut valid = !unique.is_empty();
        for &(offset, stack, width) in &unique {
            valid &= offset + width <= 64;
            for bit in 0..width {
                valid &= value_bits.insert(offset + bit);
                let physical = i128::from(stack) * 8 + i128::from(bit);
                valid &= physical_bits.insert(physical);
                expected_mapping.insert((offset + bit, physical));
            }
        }
        let pieces: Vec<_> = raw.iter().map(|&(offset, stack, width)| StoragePiece::builder().value_offset(BitCount::new(offset)).location(StorageLocation::Stack {
            location: StackLocation::builder().offset(ByteDisplacement::new(stack)).size(BitCount::new(width)).build().unwrap()
        }).build()).collect();
        let result = ValueStorage::builder().size(BitCount::new(64)).pieces(pieces.clone()).build();
        prop_assert_eq!(result.is_ok(), valid);
        if let Ok(actual) = result {
            let mut actual_mapping = BTreeSet::new();
            for piece in actual.pieces() {
                let StorageLocation::Stack { location } = piece.location() else { return Err(TestCaseError::fail("stack inputs must retain stack locations")); };
                for bit in 0..location.size().get() {
                    actual_mapping.insert((piece.value_offset().get() + bit, i128::from(location.offset().get()) * 8 + i128::from(bit)));
                }
            }
            prop_assert_eq!(actual_mapping, expected_mapping);
            prop_assert_eq!(actual.is_complete(), value_bits.len() == 64);
            let repeated: Vec<_> = pieces.iter().rev().chain(&pieces).copied().collect();
            prop_assert_eq!(ValueStorage::builder().size(BitCount::new(64)).pieces(repeated).build().unwrap(), actual.clone());
            let json = serde_json::to_string(&actual).unwrap();
            prop_assert_eq!(serde_json::from_str::<ValueStorage>(&json).unwrap(), actual);
        }
    }
}

proptest! {
    #[test]
    fn common_storage_matches_independent_byte_mapping_intersection(
        left in prop::collection::btree_set(0u64..8, 1..9),
        right in prop::collection::btree_set(0u64..8, 1..9),
        left_base in -4i64..5, right_base in -4i64..5,
    ) {
        let build = |bytes: &BTreeSet<u64>, base: i64| {
            storage(64, bytes.iter().map(|&byte| StoragePiece::builder().value_offset(BitCount::new(byte * 8)).location(StorageLocation::Stack {
                location: StackLocation::builder().offset(ByteDisplacement::new(base + i64::try_from(byte).unwrap())).size(BitCount::new(8)).build().unwrap()
            }).build()).collect())
        };
        let left_storage = build(&left, left_base);
        let right_storage = build(&right, right_base);
        let common = left_storage.common_known(&right_storage);
        prop_assert_eq!(left_storage.conflicts_with(&right_storage), left_base != right_base && !left.is_disjoint(&right));
        let expected: BTreeSet<_> = if left_base == right_base { left.intersection(&right).copied().collect() } else { BTreeSet::new() };
        let actual: BTreeSet<_> = common.as_ref().into_iter().flat_map(ValueStorage::pieces).flat_map(|piece| {
            (piece.value_offset().get()..piece.value_offset().get()+piece.location().size().get()).step_by(8).map(|bit| bit / 8)
        }).collect();
        prop_assert_eq!(&actual, &expected);
        prop_assert_eq!(common.is_none(), expected.is_empty());
        prop_assert_eq!(right_storage.common_known(&left_storage), common.clone());
        if let Some(common) = common {
            prop_assert_eq!(left_storage.common_known(&common), Some(common.clone()));
            prop_assert_eq!(right_storage.common_known(&common), Some(common));
        }
    }
}
