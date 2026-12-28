use std::ops::ControlFlow;

use nonempty::NonEmpty;

use super::sequence_visitation::visit_sequence;
use super::{NodeVisitor, WireNode, WireSequence, WireValue};

impl<T: WireValue> WireValue for NonEmpty<T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl<T: WireValue> WireSequence for NonEmpty<T> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visit_sequence(self.iter(), visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlFlow, NonEmpty, WireNode};
    use crate::{WireText, project};

    #[test]
    fn nonempty_values_borrow_head_and_tail_in_actual_sequence_order() {
        let values = NonEmpty {
            head: String::from("head-é"),
            tail: vec![String::from("tail-𐐀")],
        };
        let projected = project(&values, &mut |node| {
            let WireNode::Sequence(sequence) = node else {
                panic!("nonempty collection is a sequence")
            };
            for _ in 0..2 {
                let mut expected = values.iter();
                let mut visits = 0;
                assert_eq!(
                    sequence.visit_elements(&mut |node| {
                        let WireNode::Text(WireText::Utf8(text)) = node else {
                            panic!("fixture element is a string")
                        };
                        assert_eq!(text.as_ptr(), expected.next().unwrap().as_ptr());
                        visits += 1;
                        ControlFlow::Continue(())
                    }),
                    ControlFlow::Continue(())
                );
                assert_eq!(visits, values.len());
                assert!(expected.next().is_none());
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
        let singleton = NonEmpty::new(1u8);
        let single = project(&singleton, &mut |node| {
            let WireNode::Sequence(sequence) = node else {
                panic!("nonempty collection is a sequence")
            };
            let mut visits = 0;
            assert_eq!(
                sequence.visit_elements(&mut |_| {
                    visits += 1;
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(visits, 1);
            ControlFlow::Continue(())
        });
        assert!(single.is_ok());
    }
}
