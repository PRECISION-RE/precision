//! A producer whose drop body projects another value inside the live root keeps the outer protocol exact.

use std::ops::ControlFlow;

use precision_wire_model::{NodeVisitor, Projection, WireNode, WireValue, project};

#[derive(Debug)]
struct Inner(u64);

impl WireValue for Inner {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Unsigned(self.0))
    }
}

/// Projects an inner value from its drop body, while the outer root callback is still live.
#[derive(Debug)]
struct ReprojectOnDrop<'inner>(&'inner Inner);

impl Drop for ReprojectOnDrop<'_> {
    fn drop(&mut self) {
        let mut deliveries = 0;
        let projected = project(self.0, &mut |_| {
            deliveries += 1;
            ControlFlow::Continue(())
        });
        assert_eq!(projected, Ok(Projection::Completed));
        assert_eq!(deliveries, 1);
    }
}

#[derive(Debug)]
struct Outer<'inner>(&'inner Inner);

impl WireValue for Outer<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        let _guard = ReprojectOnDrop(self.0);
        visitor(WireNode::Unsigned(7))
    }
}

#[test]
fn a_drop_body_that_projects_inside_the_live_root_completes_both_projections() {
    let inner = Inner(3);
    let mut outer_deliveries = 0;
    let projected = project(&Outer(&inner), &mut |node| {
        outer_deliveries += 1;
        assert!(matches!(node, WireNode::Unsigned(7)));
        ControlFlow::Continue(())
    });
    assert_eq!(projected, Ok(Projection::Completed));
    assert_eq!(outer_deliveries, 1);
}

#[test]
fn a_stop_in_the_outer_root_still_lets_the_drop_projection_complete() {
    let inner = Inner(5);
    let projected = project(&Outer(&inner), &mut |_| ControlFlow::Break(()));
    assert_eq!(projected, Ok(Projection::Stopped));
}
