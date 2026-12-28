//! Opaque scope identity remains distinct for zero-sized raw providers.
#![forbid(unsafe_code)]
use precision_wire_model::{
    Projection, SourceNode, SourcePosition, SourceProvider, SourceSequenceProvider, SourceValue,
    SourceVisitor, project_source, source_sequence_root,
};
use std::ops::ControlFlow;
#[derive(Debug)]
struct Original;
#[derive(Debug)]
struct Foreign;
impl SourceProvider for Original {
    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        visitor(SourceNode::Number("7"))
    }
}
impl SourceProvider for Foreign {
    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        visitor(SourceNode::Number("99"))
    }
}
impl SourceSequenceProvider for Original {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(SourcePosition::new(0))
    }
}
impl SourceSequenceProvider for Foreign {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(SourcePosition::new(0))
    }
}
#[derive(Debug)]
struct Root<'provider>(&'provider dyn SourceSequenceProvider);
impl SourceValue for Root<'_> {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        source_sequence_root(self.0, visitor)
    }
}
#[test]
fn zero_sized_dynamic_providers_replay_with_distinct_opaque_scope_authority() {
    let original: &'static Original = Box::leak(Box::new(Original));
    let foreign: &'static Foreign = Box::leak(Box::new(Foreign));
    assert!(std::ptr::addr_eq(original, foreign));
    for (provider, expected) in [
        (original as &dyn SourceSequenceProvider, "7"),
        (foreign as &dyn SourceSequenceProvider, "99"),
    ] {
        let mut effects = 0;
        assert_eq!(
            project_source(&Root(provider), &mut |node| {
                let SourceNode::Sequence(sequence) = node else {
                    panic!("sequence scope")
                };
                let mut retained = None;
                assert!(
                    sequence
                        .visit_element_occurrences(&mut |occurrence| {
                            retained = Some(occurrence);
                            ControlFlow::Continue(())
                        })
                        .is_continue()
                );
                assert_eq!(
                    project_source(&retained.unwrap(), &mut |node| {
                        assert!(matches!(node, SourceNode::Number(value) if value == expected));
                        effects += 1;
                        ControlFlow::Continue(())
                    })
                    .unwrap(),
                    Projection::Completed
                );
                ControlFlow::Continue(())
            })
            .unwrap(),
            Projection::Completed
        );
        assert_eq!(effects, 1);
    }
}
