use std::ops::ControlFlow;

use precision_wire_model::{NodeVisitor, WireNode, WireSequence, WireValue};

use super::IntegerValue;

impl WireValue for IntegerValue {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl WireSequence for IntegerValue {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        for byte in self.signed_bytes_be_iter() {
            visitor(WireNode::Unsigned(u64::from(byte)))?;
        }
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlFlow, IntegerValue, WireNode};
    use precision_wire_model::project;

    #[test]
    fn signed_integer_wire_traversal_is_repeatable_and_stops_at_the_first_break() {
        for bytes in [
            vec![0],
            vec![0, 128],
            vec![128],
            vec![255, 127],
            vec![127; 8193],
        ] {
            let value = IntegerValue::from_signed_bytes_be(&bytes);
            let expected = num_bigint::BigInt::from_signed_bytes_be(&bytes).to_signed_bytes_be();
            let projected = project(&value, &mut |node| {
                let WireNode::Sequence(sequence) = node else {
                    panic!("integer wire representation is a byte sequence");
                };
                for _ in 0..2 {
                    let mut observed = Vec::new();
                    assert_eq!(
                        sequence.visit_elements(&mut |node| {
                            let WireNode::Unsigned(byte) = node else {
                                panic!("integer element is an unsigned byte")
                            };
                            observed.push(u8::try_from(byte).unwrap());
                            ControlFlow::Continue(())
                        }),
                        ControlFlow::Continue(())
                    );
                    assert_eq!(observed, expected);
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
            assert!(matches!(
                projected,
                Ok(precision_wire_model::Projection::Completed)
            ));
        }
    }
}
