//! Key and element identities are checked before projecting their child values.
#![forbid(unsafe_code)]
#![cfg(test)]
use precision_wire_model::{
    Projection, ProjectionVisitError, SourceNode, SourceObjectProvider, SourcePosition,
    SourceProvider, SourceSequenceProvider, SourceVisitor, WireText, project_source,
    source_object_root, source_sequence_root, try_visit_source_elements, try_visit_source_members,
};
use std::{cell::Cell, convert::Infallible, ops::ControlFlow};
#[derive(Debug, Default)]
struct Positions(Cell<usize>);
impl SourceProvider for Positions {
    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        self.0.set(self.0.get() + 1);
        visitor(SourceNode::Null)
    }
}
impl SourceObjectProvider for Positions {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(WireText::Utf8("kind"), SourcePosition::new(0))?;
        visitor(WireText::Utf8("kind"), SourcePosition::new(1))
    }
}
impl SourceSequenceProvider for Positions {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(SourcePosition::new(0))?;
        visitor(SourcePosition::new(1))
    }
}
#[test]
fn duplicate_member_key_refuses_before_the_repeated_value_is_projected() {
    let provider = Positions::default();
    let mut calls = 0;
    let mut refused = false;
    let outcome = source_object_root(&provider, &mut |node| {
        let SourceNode::Object(object) = node else {
            panic!("object scope")
        };
        let error = try_visit_source_members(object, &mut |name, occurrence| {
            assert_eq!(
                name.try_equals("kind").unwrap(),
                std::ops::ControlFlow::Continue(true)
            );
            calls += 1;
            if calls == 2 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "duplicate fixture field",
                ));
            }
            assert_eq!(
                project_source(&occurrence, &mut |node| {
                    assert!(matches!(node, SourceNode::Null));
                    ControlFlow::Continue(())
                })
                .unwrap(),
                Projection::Completed
            );
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
        let ProjectionVisitError::Visitor { source } = error else {
            panic!("key refusal: {error:?}")
        };
        assert_eq!(source.kind(), std::io::ErrorKind::AlreadyExists);
        refused = true;
        ControlFlow::Continue(())
    });
    assert_eq!(outcome, ControlFlow::Continue(()));
    assert!(refused);
    assert_eq!(calls, 2);
    assert_eq!(provider.0.get(), 1);
}
#[test]
fn excess_element_identity_refuses_before_its_value_and_replays_the_valid_prefix() {
    let provider = Positions::default();
    let mut calls = 0;
    let mut refused = false;
    let outcome = source_sequence_root(&provider, &mut |node| {
        let SourceNode::Sequence(sequence) = node else {
            panic!("sequence scope")
        };
        let error = try_visit_source_elements(sequence, &mut |occurrence| {
            calls += 1;
            if calls == 2 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "extra fixture element",
                ));
            }
            for _ in 0..2 {
                project_source(&occurrence, &mut |node| {
                    assert!(matches!(node, SourceNode::Null));
                    ControlFlow::Continue(())
                })
                .unwrap();
            }
            Ok(ControlFlow::Continue(()))
        })
        .unwrap_err();
        let ProjectionVisitError::Visitor { source } = error else {
            panic!("element refusal: {error:?}")
        };
        assert_eq!(source.kind(), std::io::ErrorKind::InvalidData);
        refused = true;
        ControlFlow::Continue(())
    });
    assert_eq!(outcome, ControlFlow::Continue(()));
    assert!(refused);
    assert_eq!(calls, 2);
    assert_eq!(provider.0.get(), 2);
}
#[test]
fn healthy_member_and_element_identities_project_only_when_the_consumer_requests_it() {
    let provider = Positions::default();
    let outcome = source_object_root(&provider, &mut |node| {
        let SourceNode::Object(object) = node else {
            panic!("object scope")
        };
        assert_eq!(
            try_visit_source_members(object, &mut |_, _| Ok::<_, Infallible>(
                ControlFlow::Continue(())
            ))
            .unwrap(),
            Projection::Completed
        );
        ControlFlow::Continue(())
    });
    assert_eq!(outcome, ControlFlow::Continue(()));
    assert_eq!(provider.0.get(), 0);
    let outcome = source_sequence_root(&provider, &mut |node| {
        let SourceNode::Sequence(sequence) = node else {
            panic!("sequence scope")
        };
        assert_eq!(
            try_visit_source_elements(sequence, &mut |occurrence| {
                project_source(&occurrence, &mut |_| ControlFlow::Continue(())).unwrap();
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            })
            .unwrap(),
            Projection::Completed
        );
        ControlFlow::Continue(())
    });
    assert_eq!(outcome, ControlFlow::Continue(()));
    assert_eq!(provider.0.get(), 2);
}
