use std::ops::ControlFlow;

use super::sequence_visitation::visit_sequence;
use super::{NodeVisitor, WireNode, WireSequence, WireValue};

impl<T: WireValue> WireValue for Vec<T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl<T: WireValue> WireSequence for Vec<T> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visit_sequence(self, visitor)
    }
}

impl<T: WireValue, const N: usize> WireValue for [T; N] {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl<T: WireValue, const N: usize> WireSequence for [T; N] {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visit_sequence(self, visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlFlow, WireNode};
    use crate::project;

    fn replay_fixture(node: WireNode<'_>) -> ControlFlow<()> {
        let WireNode::Sequence(sequence) = node else {
            panic!("collection is a sequence")
        };
        for _ in 0..2 {
            let mut values = Vec::new();
            assert_eq!(
                sequence.visit_elements(&mut |element| {
                    let WireNode::Unsigned(value) = element else {
                        panic!("fixture elements are unsigned")
                    };
                    values.push(value);
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(values, [1, 2, 3]);
        }
        let mut visits = 0;
        assert_eq!(
            sequence.visit_elements(&mut |_| {
                visits += 1;
                ControlFlow::Break(())
            }),
            ControlFlow::Break(())
        );
        assert_eq!(visits, 1);
        ControlFlow::Continue(())
    }

    #[test]
    fn collection_views_are_object_safe_replayable_and_stop_immediately() {
        let vector = vec![1u8, 2, 3];
        let array = [1u8, 2, 3];
        assert!(matches!(
            project(&vector, &mut replay_fixture),
            Ok(crate::Projection::Completed)
        ));
        assert!(matches!(
            project(&array, &mut replay_fixture),
            Ok(crate::Projection::Completed)
        ));
        let empty: Vec<u8> = Vec::new();
        let empty_result = project(&empty, &mut |node| {
            let WireNode::Sequence(sequence) = node else {
                panic!("collection is a sequence")
            };
            assert_eq!(
                sequence.visit_elements(&mut |_| panic!("empty sequence has no child")),
                ControlFlow::Continue(())
            );
            ControlFlow::Continue(())
        });
        assert!(empty_result.is_ok());
    }
}
