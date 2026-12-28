//! Shared source collection stop and first-cause invariants.

#![cfg(test)]
#![forbid(unsafe_code)]

use std::io::{Error, ErrorKind};
use std::ops::ControlFlow;

use precision_wire_model::{
    CollectionSourceError, Projection, ProjectionError, SourceNode, SourceObjectProvider,
    SourcePosition, SourceProvider, SourceSequenceProvider, SourceValue, SourceVisitor, WireText,
    project_source, source_object_root, source_sequence_root, visit_source_members,
    visit_source_sequence,
};

#[derive(Debug)]
struct Number;
impl SourceValue for Number {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        visitor(SourceNode::Number("7"))
    }
}

#[derive(Debug)]
struct EmptyRoot;
impl SourceValue for EmptyRoot {
    fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}

#[derive(Debug, Clone, Copy)]
enum Producer {
    Healthy,
    IgnoresStop,
    UnexplainedStop,
    InvalidChild,
}

impl Producer {
    fn deliver(
        self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        if matches!(self, Self::UnexplainedStop) {
            return ControlFlow::Break(());
        }
        let first = visitor(SourcePosition::new(0));
        if matches!(self, Self::InvalidChild) {
            return first;
        }
        if matches!(self, Self::IgnoresStop) {
            let _ = visitor(SourcePosition::new(1));
            return ControlFlow::Continue(());
        }
        if first.is_break() {
            return first;
        }
        visitor(SourcePosition::new(1))
    }
}

impl SourceProvider for Producer {
    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        if matches!(self, Self::InvalidChild) {
            EmptyRoot.visit_source_root(visitor)
        } else {
            Number.visit_source_root(visitor)
        }
    }
}
impl SourceSequenceProvider for Producer {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.deliver(visitor)
    }
}
impl SourceObjectProvider for Producer {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.deliver(&mut |value| visitor(WireText::Utf8("duplicate"), value))
    }
}

#[derive(Debug, bon::Builder)]
struct CollectionRoot<'provider> {
    producer: &'provider Producer,
    members: bool,
}
impl SourceValue for CollectionRoot<'_> {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        if self.members {
            source_object_root(self.producer, visitor)
        } else {
            source_sequence_root(self.producer, visitor)
        }
    }
}

fn visit(
    producer: Producer,
    members: bool,
    visitor: &mut impl FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, Error>,
) -> Result<Projection, CollectionSourceError<Error>> {
    let root = CollectionRoot::builder()
        .producer(&producer)
        .members(members)
        .build();
    let mut outcome = None;
    let projected = project_source(&root, &mut |node| {
        let visited = match node {
            SourceNode::Object(object) => visit_source_members(object, &mut |name, node| {
                assert!(matches!(name, WireText::Utf8("duplicate")));
                visitor(node)
            }),
            SourceNode::Sequence(sequence) => visit_source_sequence(sequence, visitor),
            _ => panic!("collection root must deliver its selected collection kind"),
        };
        let flow = if matches!(visited, Ok(Projection::Completed)) {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        };
        outcome = Some(visited);
        flow
    });
    outcome.unwrap_or_else(|| {
        Err(CollectionSourceError::Producer(
            projected.err().unwrap_or(ProjectionError::ZeroRoot),
        ))
    })
}

#[test]
fn healthy_collection_delivers_each_original_occurrence() {
    for members in [false, true] {
        let mut effects = 0;
        assert_eq!(
            visit(Producer::Healthy, members, &mut |node| {
                assert!(matches!(node, SourceNode::Number("7")));
                effects += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
            Projection::Completed
        );
        assert_eq!(effects, 2);
    }
}

#[test]
fn ignored_stop_has_one_effect_and_its_distinct_protocol_cause() {
    for members in [false, true] {
        let mut effects = 0;
        let error = visit(Producer::IgnoresStop, members, &mut |_| {
            effects += 1;
            Ok(ControlFlow::Break(()))
        })
        .unwrap_err();
        assert!(matches!(
            error,
            CollectionSourceError::Producer(ProjectionError::ContinueAfterStop)
        ));
        assert_eq!(effects, 1);
    }
}

#[test]
fn first_typed_failure_precedes_later_collection_violation() {
    for members in [false, true] {
        let mut effects = 0;
        let error = visit(Producer::IgnoresStop, members, &mut |_| {
            effects += 1;
            Err(Error::new(
                ErrorKind::UnexpectedEof,
                String::from_utf8(vec![0xff]).unwrap_err(),
            ))
        })
        .unwrap_err();
        let CollectionSourceError::Element { index: 0, source } = error else {
            panic!("first element cause")
        };
        assert_eq!(source.kind(), ErrorKind::UnexpectedEof);
        assert_eq!(
            source
                .get_ref()
                .unwrap()
                .downcast_ref::<std::string::FromUtf8Error>()
                .unwrap()
                .as_bytes(),
            [0xff]
        );
        assert_eq!(effects, 1);
    }
}

#[test]
fn unexplained_stop_and_child_protocol_are_distinct() {
    for members in [false, true] {
        let mut effects = 0;
        let mut visitor = |_: SourceNode<'_>| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        };
        assert!(matches!(
            visit(Producer::UnexplainedStop, members, &mut visitor),
            Err(CollectionSourceError::Producer(
                ProjectionError::ProducerStopped
            ))
        ));
        assert!(matches!(
            visit(Producer::InvalidChild, members, &mut visitor),
            Err(CollectionSourceError::Projection {
                index: 0,
                source: ProjectionError::ZeroRoot
            })
        ));
        assert_eq!(effects, 0);
    }
}
