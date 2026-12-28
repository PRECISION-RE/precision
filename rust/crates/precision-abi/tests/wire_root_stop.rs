//! Every storage root delivers once and ends its projection as stopped when the consumer stops at that delivery.

use std::ops::ControlFlow;

use precision_abi::{
    RegisterSlice, StackLocation, StorageError, StorageLocation, StoragePiece, ValueStorage,
};
use precision_binary_model::{BitCount, ByteDisplacement, X86Register, X86Register32};
use precision_wire_model::{Projection, WireValue, project};

/// Asserts that a stop at the single root delivery ends the projection as stopped after one sink effect.
fn assert_root_stops_at_delivery<V: WireValue + ?Sized>(value: &V) {
    let mut deliveries = 0;
    let projected = project(value, &mut |_| {
        deliveries += 1;
        ControlFlow::Break(())
    });
    assert!(
        matches!(projected, Ok(Projection::Stopped)),
        "a root stopped at its delivery projects as stopped, got {projected:?}"
    );
    assert_eq!(deliveries, 1, "a stopped root delivers exactly once");
}

fn eax_slice(offset: u64, size: u64) -> Result<RegisterSlice, StorageError> {
    RegisterSlice::builder()
        .register(X86Register::General {
            register: X86Register32::Eax,
        })
        .offset(BitCount::new(offset))
        .size(BitCount::new(size))
        .build()
}

#[test]
fn register_slice_root_stops_at_its_single_delivery() {
    assert_root_stops_at_delivery(&eax_slice(8, 8).unwrap());
}

#[test]
fn stack_location_root_stops_at_its_single_delivery() {
    let location = StackLocation::builder()
        .offset(ByteDisplacement::new(-4))
        .size(BitCount::new(32))
        .build()
        .unwrap();
    assert_root_stops_at_delivery(&location);
}

#[test]
fn value_storage_root_stops_at_its_single_delivery() {
    let piece = StoragePiece::builder()
        .value_offset(BitCount::new(0))
        .location(StorageLocation::Register {
            slice: eax_slice(0, 32).unwrap(),
        })
        .build();
    let storage = ValueStorage::builder()
        .size(BitCount::new(32))
        .pieces(vec![piece])
        .build()
        .unwrap();
    assert_root_stops_at_delivery(&storage);
}
