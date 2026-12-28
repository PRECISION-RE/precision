use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_wire_model::{
    SourceChildResume, SourcePosition, SourceSequenceAdvance, SourceSequenceProvider,
    checked_workspace_size, projection_checkpoint,
};

use super::source_cursor::SourceCursor;

impl<A: ResourceAdmission + ?Sized> SourceSequenceProvider for SourceCursor<'_, '_, '_, '_, A> {
    fn has_stable_elements(&self) -> bool {
        self.traversal.verified_document
    }

    fn can_step_elements(&self) -> bool {
        self.traversal.verified_document
    }

    fn next_element(
        &self,
        request: SourceSequenceAdvance<'_>,
    ) -> ControlFlow<(), Option<SourceChildResume>> {
        let request_bytes = size_of::<SourceSequenceAdvance<'_>>();
        let position = size_of::<Option<SourceChildResume>>();
        let checkpoint =
            position + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
        let transfer = size_of::<ControlFlow<(), Option<SourceChildResume>>>();
        // The request moves its preceding coordinates into the reader.
        // The selected coordinates then survive their original checkpoint.
        let bytes = checked_workspace_size(
            0,
            &[
                size_of::<&Self>(),
                request_bytes.max(position).max(checkpoint).max(transfer),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        );
        let frame = match bytes.and_then(|bytes| self.traversal.reserve(bytes, self.offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()).map_continue(|()| None),
        };
        let previous = request.previous();
        let selected = self.next_verified_element(previous)?;
        match projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => return self.traversal.refuse(source.into()).map_continue(|()| None),
        }
        if let Some(selected) = selected {
            self.traversal.checkpoint_at(selected.start)?;
        }
        drop(frame);
        match projection_checkpoint() {
            Ok(ControlFlow::Continue(())) if !self.traversal.failed() => {
                ControlFlow::Continue(selected)
            }
            Ok(_) => ControlFlow::Break(()),
            Err(source) => self.traversal.refuse(source.into()).map_continue(|()| None),
        }
    }

    fn can_reuse_delivered_element_root(&self) -> bool {
        true
    }

    fn checkpoint_delivered_element_root(&self, position: SourcePosition) -> ControlFlow<()> {
        self.traversal.checkpoint_at(position.value())
    }

    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        if self.traversal.verified_document {
            return self.visit_verified_elements(visitor);
        }
        self.traversal.replay(self.offset, &mut |event| {
            if event.depth != 1 {
                return ControlFlow::Continue(());
            }
            match event.token.kind() {
                super::SourceKind::Null
                | super::SourceKind::Boolean
                | super::SourceKind::Number
                | super::SourceKind::String
                | super::SourceKind::Array
                | super::SourceKind::Object => {
                    let child = SourcePosition::new(event.span.start);
                    visitor(child)
                }
                super::SourceKind::ArrayEnd
                | super::SourceKind::ObjectEnd
                | super::SourceKind::Colon
                | super::SourceKind::Comma
                | super::SourceKind::End => ControlFlow::Continue(()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::SourceDocument;
    use precision_resource_bounds::{ResourceBounds, ScopedMemory};

    #[test]
    fn verified_element_steps_release_selection_and_preserve_order() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let bytes = br#"[ true, [17, false], {"leaf": null}, null ]"#;
        let _document = SourceDocument::parse(bytes, &memory).unwrap();
        let ControlFlow::Continue(mut traversal) =
            super::super::source_traversal::SourceTraversal::new(bytes, &memory, 0, None).unwrap()
        else {
            panic!("unexpected traversal stop");
        };
        traversal.verified_document = true;
        let ControlFlow::Continue(cursor) = SourceCursor::new(&traversal, 0).unwrap() else {
            panic!("unexpected cursor stop");
        };
        assert!(cursor.can_step_elements());
        let retained = memory.retained_bytes();
        let mut walked = Vec::new();
        assert!(
            cursor
                .visit_element_positions(&mut |position| {
                    walked.push(position.value());
                    ControlFlow::Continue(())
                })
                .is_continue()
        );
        assert!(
            precision_wire_model::source_sequence_root(&cursor, &mut |node| {
                let precision_wire_model::SourceNode::Sequence(sequence) = node else {
                    panic!("expected verified sequence");
                };
                let mut previous = None;
                for expected in &walked {
                    let ControlFlow::Continue(Some(selected)) = sequence.next_element(previous)
                    else {
                        panic!("expected one verified element");
                    };
                    assert_eq!(selected.position().value(), *expected);
                    assert_eq!(memory.retained_bytes(), retained);
                    previous = Some(selected);
                }
                assert!(matches!(
                    sequence.next_element(previous),
                    ControlFlow::Continue(None)
                ));
                assert_eq!(memory.retained_bytes(), retained);
                ControlFlow::Continue(())
            })
            .is_continue()
        );
    }

    #[test]
    fn a_verified_element_resume_cannot_cross_sequence_scopes() {
        use precision_wire_model::{SourceNode, source_sequence_root};

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let bytes = b"[[1,2],[3,4]]";
        let _document = SourceDocument::parse(bytes, &memory).unwrap();
        let ControlFlow::Continue(mut traversal) =
            super::super::source_traversal::SourceTraversal::new(bytes, &memory, 0, None).unwrap()
        else {
            panic!("unexpected traversal stop");
        };
        traversal.verified_document = true;
        let ControlFlow::Continue(first) = SourceCursor::new(&traversal, 1).unwrap() else {
            panic!("unexpected first cursor stop");
        };
        let ControlFlow::Continue(second) = SourceCursor::new(&traversal, 7).unwrap() else {
            panic!("unexpected second cursor stop");
        };
        let retained = memory.retained_bytes();
        assert!(
            source_sequence_root(&first, &mut |node| {
                let SourceNode::Sequence(first) = node else {
                    panic!("expected first sequence");
                };
                let ControlFlow::Continue(Some(resume)) = first.next_element(None) else {
                    panic!("expected original position");
                };
                assert_eq!(resume.position().value(), 2);
                let mut resume = Some(resume);
                source_sequence_root(&second, &mut |node| {
                    let SourceNode::Sequence(second) = node else {
                        panic!("expected second sequence");
                    };
                    assert!(second.next_element(resume.take()).is_break());
                    assert_eq!(memory.retained_bytes(), retained);
                    ControlFlow::Continue(())
                })
            })
            .is_continue()
        );
    }
}
