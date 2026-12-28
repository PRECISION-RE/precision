//! Forwarding and member producers stop at their first delivery and end the projection as stopped.

use std::ops::ControlFlow;

use precision_binary_model::{ByteCount, InstructionByteSpan, X86RegisterIndex};
use precision_wire_model::{Projection, WireNode, WireValue, project};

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

#[test]
fn register_index_root_stops_at_its_single_delivery() {
    assert_root_stops_at_delivery(&X86RegisterIndex::new(3).unwrap());
}

#[test]
fn instruction_span_root_stops_at_its_single_delivery() {
    let span = InstructionByteSpan::builder()
        .offset(ByteCount::new(4))
        .length(ByteCount::new(2))
        .build()
        .unwrap();
    assert_root_stops_at_delivery(&span);
}

#[test]
fn instruction_span_member_stop_ends_the_object_before_the_second_member() {
    let span = InstructionByteSpan::builder()
        .offset(ByteCount::new(4))
        .length(ByteCount::new(2))
        .build()
        .unwrap();
    let mut members = 0;
    let projected = project(&span, &mut |node| {
        let WireNode::Object(object) = node else {
            panic!("an instruction span delivers an object root")
        };
        object.visit_members(&mut |_, _| {
            members += 1;
            ControlFlow::Break(())
        })
    });
    assert!(
        matches!(projected, Ok(Projection::Stopped)),
        "a member stop stops the projection, got {projected:?}"
    );
    assert_eq!(members, 1, "the member stop prevents the second member");
}
