use std::collections::BTreeSet;
use std::ops::ControlFlow;

use super::sequence_visitation::visit_sequence;
use super::{NodeVisitor, WireNode, WireSequence, WireValue};

impl<T: WireValue> WireValue for BTreeSet<T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl<T: WireValue> WireSequence for BTreeSet<T> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visit_sequence(self, visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::{BTreeSet, ControlFlow, WireNode};
    use crate::{WireText, project};

    #[test]
    fn set_sequence_replays_semantic_order_and_borrows_original_values() {
        let values = BTreeSet::from([String::from("𐐀"), String::from("é"), String::from("a")]);
        let projected = project(&values, &mut |node| {
            let WireNode::Sequence(sequence) = node else {
                panic!("set is a sequence")
            };
            for _ in 0..2 {
                let mut actual = Vec::new();
                assert_eq!(
                    sequence.visit_elements(&mut |node| {
                        let WireNode::Text(WireText::Utf8(text)) = node else {
                            panic!("fixture values are strings")
                        };
                        assert_eq!(text.as_ptr(), values.get(text).unwrap().as_ptr());
                        actual.push(text.to_owned());
                        ControlFlow::Continue(())
                    }),
                    ControlFlow::Continue(())
                );
                assert_eq!(actual, ["a", "é", "𐐀"]);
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
        });
        assert!(matches!(projected, Ok(crate::Projection::Completed)));
        let empty = BTreeSet::<u8>::new();
        let empty_result = project(&empty, &mut |node| {
            let WireNode::Sequence(sequence) = node else {
                panic!("set is a sequence")
            };
            assert_eq!(
                sequence.visit_elements(&mut |_| panic!("empty set has no element")),
                ControlFlow::Continue(())
            );
            ControlFlow::Continue(())
        });
        assert!(empty_result.is_ok());
    }
}
