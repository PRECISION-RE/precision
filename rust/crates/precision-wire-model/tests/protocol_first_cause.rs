//! First-cause and unwind isolation of the shared scoped-root protocol.

#![forbid(unsafe_code)]

use std::ops::ControlFlow;

use precision_wire_model::{
    NodeVisitor, Projection, ProjectionError, SourceNode, SourceValue, SourceVisitor, WireNode,
    WireValue, project, project_source, visit_child, visit_source_child,
};

#[derive(Debug)]
enum Producer {
    Zero,
    Twice,
    IgnoreFirst,
    FaultThenUnwind,
    CatchNestedUnwind,
    Healthy,
}

macro_rules! producer {
    ($capability:ident, $method:ident, $visitor:ident, $node:ident, $child:ident) => {
        impl $capability for Producer {
            fn $method(&self, visitor: &mut $visitor<'_>) -> ControlFlow<()> {
                match self {
                    Self::Zero => ControlFlow::Continue(()),
                    Self::Twice => {
                        let _ = visitor($node::Null);
                        visitor($node::Null)
                    }
                    Self::IgnoreFirst => {
                        let _ = $child(&Self::Zero, visitor);
                        let _ = $child(&Self::Twice, visitor);
                        ControlFlow::Continue(())
                    }
                    Self::FaultThenUnwind => {
                        let _ = $child(&Self::Zero, visitor);
                        panic!("nested producer after a protocol refusal")
                    }
                    Self::CatchNestedUnwind => {
                        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            $child(&Self::FaultThenUnwind, visitor)
                        }));
                        assert!(caught.is_err());
                        let _ = $child(&Self::Twice, visitor);
                        ControlFlow::Continue(())
                    }
                    Self::Healthy => visitor($node::Null),
                }
            }
        }
    };
}
producer!(WireValue, visit_root, NodeVisitor, WireNode, visit_child);
producer!(
    SourceValue,
    visit_source_root,
    SourceVisitor,
    SourceNode,
    visit_source_child
);

#[test]
fn first_nested_fault_blocks_every_later_sink_effect_on_both_capabilities() {
    let mut effects = 0;
    assert_eq!(
        project(&Producer::IgnoreFirst, &mut |_| {
            effects += 1;
            ControlFlow::Continue(())
        }),
        Err(ProjectionError::ZeroRoot)
    );
    assert_eq!(effects, 0);
    assert_eq!(
        project_source(&Producer::IgnoreFirst, &mut |_| {
            effects += 1;
            ControlFlow::Continue(())
        }),
        Err(ProjectionError::ZeroRoot)
    );
    assert_eq!(effects, 0);
    assert_eq!(
        project(&Producer::Healthy, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
    assert_eq!(
        project_source(&Producer::Healthy, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}

#[test]
fn caught_nested_unwind_preserves_first_fault_without_leaking_after_the_scope() {
    let mut effects = 0;
    assert_eq!(
        project(&Producer::CatchNestedUnwind, &mut |_| {
            effects += 1;
            ControlFlow::Continue(())
        }),
        Err(ProjectionError::ZeroRoot)
    );
    assert_eq!(effects, 0);
    assert_eq!(
        project_source(&Producer::CatchNestedUnwind, &mut |_| {
            effects += 1;
            ControlFlow::Continue(())
        }),
        Err(ProjectionError::ZeroRoot)
    );
    assert_eq!(effects, 0);
    assert_eq!(
        project(&Producer::Healthy, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
    assert_eq!(
        project_source(&Producer::Healthy, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
    let caught = std::panic::catch_unwind(|| {
        let _ = project(&Producer::FaultThenUnwind, &mut |_| {
            ControlFlow::Continue(())
        });
    });
    assert!(caught.is_err());
    assert_eq!(
        project(&Producer::Healthy, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}

#[test]
fn standalone_public_child_helpers_do_not_poison_the_next_root() {
    assert!(visit_child(&Producer::Zero, &mut |_| ControlFlow::Continue(())).is_break());
    assert_eq!(
        project(&Producer::Healthy, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
    assert!(visit_source_child(&Producer::Zero, &mut |_| ControlFlow::Continue(())).is_break());
    assert_eq!(
        project_source(&Producer::Healthy, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}
