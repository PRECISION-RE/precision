//! Forwarding producers of the neutral traversal stop at their single root delivery.

use std::ops::ControlFlow;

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

#[test]
fn string_forwards_its_text_root_and_stops_at_it() {
    assert_root_stops_at_delivery(&String::from("forwarded"));
}

#[test]
fn option_forwards_its_child_root_and_stops_at_it() {
    assert_root_stops_at_delivery(&Some(true));
}

#[test]
fn reference_forwards_its_referent_root_and_stops_at_it() {
    let referent = 7_u64;
    assert_root_stops_at_delivery(&&referent);
}
