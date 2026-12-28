use std::ops::ControlFlow;

use precision_types::IntegerValue;
use precision_wire_model::{WireNode, WireValue, project};
use serde::Serialize;

use crate::codec::{RecordError, encode_identity, encode_record};

#[derive(Debug)]
struct NumericNode(WireNode<'static>);

impl NumericNode {
    fn from_node(node: WireNode<'_>) -> Self {
        Self(match node {
            WireNode::Signed(value) => WireNode::Signed(value),
            WireNode::Unsigned(value) => WireNode::Unsigned(value),
            WireNode::Signed128(value) => WireNode::Signed128(value),
            WireNode::Unsigned128(value) => WireNode::Unsigned128(value),
            _ => panic!("numeric fixture contains only integer nodes"),
        })
    }
}

fn numeric_node<V: WireValue + ?Sized>(value: &V) -> NumericNode {
    let mut numeric = None;
    let projected = project(value, &mut |node| {
        numeric = Some(NumericNode::from_node(node));
        ControlFlow::Continue(())
    });
    assert!(
        matches!(projected, Ok(precision_wire_model::Projection::Completed)),
        "numeric fixtures project completely"
    );
    numeric.expect("a complete projection delivers its numeric node")
}

impl Serialize for NumericNode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            WireNode::Signed(value) => value.serialize(serializer),
            WireNode::Unsigned(value) => value.serialize(serializer),
            WireNode::Signed128(value) => value.serialize(serializer),
            WireNode::Unsigned128(value) => value.serialize(serializer),
            _ => panic!("numeric fixture contains only integer nodes"),
        }
    }
}

#[test]
fn wire_integer_source_kind_preserves_record_and_identity_numeric_policy() {
    for integer in [0u64, 1, 127] {
        let narrow = numeric_node(&integer);
        let wide = numeric_node(&u128::from(integer));
        let signed = numeric_node(&i128::from(integer));
        let numeric = integer.to_string().into_bytes();
        let decimal_text = format!("\"{integer}\"").into_bytes();
        assert_eq!(encode_record(&narrow).unwrap(), numeric);
        assert_eq!(encode_identity(&narrow).unwrap(), numeric);
        assert_eq!(encode_record(&wide).unwrap(), decimal_text);
        assert_eq!(encode_identity(&wide).unwrap(), decimal_text);
        assert_eq!(encode_record(&signed).unwrap(), decimal_text);
        assert_eq!(encode_identity(&signed).unwrap(), decimal_text);
    }
    for integer in [9_007_199_254_740_992u64, u64::MAX] {
        let narrow = numeric_node(&integer);
        let wide = numeric_node(&u128::from(integer));
        assert!(matches!(
            encode_record(&narrow),
            Err(RecordError::UnsafeInteger { .. })
        ));
        assert!(matches!(
            encode_identity(&narrow),
            Err(RecordError::UnsafeInteger { .. })
        ));
        let expected = format!("\"{integer}\"").into_bytes();
        assert_eq!(encode_record(&wide).unwrap(), expected);
        assert_eq!(encode_identity(&wide).unwrap(), expected);
    }
    for integer in [-1i64, -9_007_199_254_740_992, i64::MIN] {
        let narrow = numeric_node(&integer);
        let wide = numeric_node(&i128::from(integer));
        assert_eq!(
            encode_record(&narrow).is_err(),
            integer < -9_007_199_254_740_991
        );
        assert_eq!(
            encode_identity(&narrow).is_err(),
            integer < -9_007_199_254_740_991
        );
        let expected = format!("\"{integer}\"").into_bytes();
        assert_eq!(encode_record(&wide).unwrap(), expected);
        assert_eq!(encode_identity(&wide).unwrap(), expected);
    }
}

#[test]
fn actual_integer_value_bytes_keep_narrow_numeric_spelling_in_both_modes() {
    for bytes in [
        vec![0],
        vec![0, 128],
        vec![128],
        vec![255, 127],
        vec![127; 1025],
    ] {
        let integer = IntegerValue::from_signed_bytes_be(&bytes);
        let projected = project(&integer, &mut |node| {
            let WireNode::Sequence(sequence) = node else {
                panic!("integer value is a byte sequence")
            };
            let mut projected = Vec::new();
            assert_eq!(
                sequence.visit_elements(&mut |node| {
                    assert!(matches!(node, WireNode::Unsigned(0..=255)));
                    projected.push(NumericNode::from_node(node));
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(
                encode_record(&projected).unwrap(),
                encode_record(&integer).unwrap()
            );
            assert_eq!(
                encode_identity(&projected).unwrap(),
                encode_identity(&integer).unwrap()
            );
            ControlFlow::Continue(())
        });
        assert!(matches!(
            projected,
            Ok(precision_wire_model::Projection::Completed)
        ));
    }
}
