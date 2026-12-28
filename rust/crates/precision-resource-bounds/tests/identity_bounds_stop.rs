//! Identity bounds deliver one object root and stop before the next member after a consumer stop.

use std::ops::ControlFlow;

use precision_resource_bounds::{
    BoundRole, ResourceBound, ResourceBounds, ResourceRun, ResourceRunOwner,
};
use precision_wire_model::{Projection, WireNode, project};

/// Keeps the owner alive for the run's lifetime.
fn run(
    bounds: &ResourceBounds,
    declarations: &[(ResourceBound, BoundRole)],
) -> (ResourceRunOwner, ResourceRun) {
    let owner = ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(&declarations.iter().copied().collect())
        .build();
    let resources = owner.resources();
    (owner, resources)
}

#[test]
fn identity_bounds_root_stops_at_its_single_delivery() {
    let (_owner, resources) = run(
        &ResourceBounds::default(),
        &[(ResourceBound::DeclaredStructureSize, BoundRole::Identity)],
    );
    let bounds = resources.identity_bounds();
    let mut deliveries = 0;
    let projected = project(&bounds, &mut |_| {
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
fn identity_bounds_member_stop_prevents_the_second_limit() {
    let (_owner, resources) = run(
        &ResourceBounds::default(),
        &[
            (ResourceBound::DeclaredStructureSize, BoundRole::Identity),
            (ResourceBound::PassMemory, BoundRole::Identity),
        ],
    );
    let bounds = resources.identity_bounds();
    assert!(
        bounds.iter().count() >= 2,
        "two identity limits are declared"
    );
    let mut members = 0;
    let projected = project(&bounds, &mut |node| {
        let WireNode::Object(object) = node else {
            panic!("identity bounds deliver an object root")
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
    assert_eq!(members, 1, "the member stop prevents the second limit");
}
