use std::ops::ControlFlow;

use super::{NodeVisitor, WireNode, WireSequence, WireValue, visit_child};

impl<A: WireValue, B: WireValue> WireValue for (A, B) {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl<A: WireValue, B: WireValue> WireSequence for (A, B) {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visit_child(&self.0, visitor)?;
        visit_child(&self.1, visitor)
    }
}

impl<A: WireValue, B: WireValue, C: WireValue> WireValue for (A, B, C) {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl<A: WireValue, B: WireValue, C: WireValue> WireSequence for (A, B, C) {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visit_child(&self.0, visitor)?;
        visit_child(&self.1, visitor)?;
        visit_child(&self.2, visitor)
    }
}

impl<A: WireValue, B: WireValue, C: WireValue, D: WireValue> WireValue for (A, B, C, D) {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl<A: WireValue, B: WireValue, C: WireValue, D: WireValue> WireSequence for (A, B, C, D) {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visit_child(&self.0, visitor)?;
        visit_child(&self.1, visitor)?;
        visit_child(&self.2, visitor)?;
        visit_child(&self.3, visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Projection, WireText, project};

    #[test]
    fn tuples_preserve_member_order_and_stop() {
        for value in [
            &(1_u8, 2_u8, 3_u8) as &dyn WireValue,
            &(1_u8, 2_u8, 3_u8, 4_u8) as &dyn WireValue,
        ] {
            assert_eq!(
                project(value, &mut |node| {
                    let WireNode::Sequence(sequence) = node else {
                        panic!("tuple must be a sequence")
                    };
                    let mut seen = Vec::new();
                    let stopped = sequence.visit_elements(&mut |node| {
                        let WireNode::Unsigned(value) = node else {
                            panic!("tuple element must be unsigned")
                        };
                        seen.push(value);
                        if value == 2 {
                            ControlFlow::Break(())
                        } else {
                            ControlFlow::Continue(())
                        }
                    });
                    assert_eq!(seen, [1, 2]);
                    assert_eq!(stopped, ControlFlow::Break(()));
                    ControlFlow::Break(())
                }),
                Ok(Projection::Stopped)
            );
        }
    }

    #[test]
    fn heterogeneous_pairs_replay_borrowed_members_in_order_and_honor_the_first_stop() {
        let pair = (7_u8, String::from("é"));
        assert_eq!(
            project(&pair, &mut |node| {
                let WireNode::Sequence(sequence) = node else {
                    panic!("pair must be a sequence")
                };
                for _ in 0..2 {
                    let mut index = 0;
                    assert_eq!(
                        sequence.visit_elements(&mut |node| {
                            match index {
                                0 => assert!(matches!(node, WireNode::Unsigned(7))),
                                1 => {
                                    let WireNode::Text(WireText::Utf8(text)) = node else {
                                        panic!("second item must be text")
                                    };
                                    assert_eq!(text, "é");
                                    assert_eq!(text.as_ptr(), pair.1.as_ptr());
                                }
                                _ => panic!("pair delivered an extra member"),
                            }
                            index += 1;
                            ControlFlow::Continue(())
                        }),
                        ControlFlow::Continue(())
                    );
                    assert_eq!(index, 2);
                }
                let mut count = 0;
                assert_eq!(
                    sequence.visit_elements(&mut |_| {
                        count += 1;
                        ControlFlow::Break(())
                    }),
                    ControlFlow::Break(())
                );
                assert_eq!(count, 1);
                ControlFlow::Break(())
            }),
            Ok(Projection::Stopped)
        );
    }
}
