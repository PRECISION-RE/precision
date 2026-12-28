use std::ops::ControlFlow;

use super::{NodeVisitor, WireNode, WireText, WireValue};

macro_rules! integer_values {
    ($variant:ident, $target:ty; $($source:ty),+ $(,)?) => {
        $(impl WireValue for $source {
            fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                visitor(WireNode::$variant(<$target>::from(*self)))
            }
        })+
    };
}

integer_values!(Signed, i64; i8, i16, i32, i64);
integer_values!(Unsigned, u64; u8, u16, u32, u64);
integer_values!(Signed128, i128; i128);
integer_values!(Unsigned128, u128; u128);

impl WireValue for usize {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Unsigned(*self as u64))
    }
}

impl WireValue for () {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Null)
    }
}

impl WireValue for bool {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Boolean(*self))
    }
}

impl WireValue for f32 {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Float32(*self))
    }
}

impl WireValue for f64 {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Float64(*self))
    }
}

impl WireValue for str {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Text(WireText::Utf8(self)))
    }
}

impl WireValue for String {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        self.as_str().visit_root(visitor)
    }
}

impl<T: WireValue> WireValue for Option<T> {
    fn is_absent_option(&self) -> bool {
        self.is_none()
    }

    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        match self {
            None => visitor(WireNode::Null),
            Some(value) => value.visit_root(visitor),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use super::{WireNode, WireText, WireValue};
    use crate::project;

    fn inspect_root<V: WireValue + ?Sized>(value: &V, mut inspect: impl FnMut(WireNode<'_>)) {
        let completed = project(value, &mut |node| {
            inspect(node);
            ControlFlow::Continue(())
        });
        assert!(completed.is_ok(), "scalar fixtures project completely");
    }

    #[test]
    fn pointer_sized_counts_use_the_serde_unsigned_scalar_class() {
        for value in [0_usize, 1, usize::MAX] {
            let expected = u64::try_from(value).unwrap();
            inspect_root(&value, |node| {
                assert!(matches!(node, WireNode::Unsigned(actual) if actual == expected));
            });
        }
    }

    #[test]
    fn scalar_nodes_preserve_precision_and_original_text_storage() {
        for value in [i128::MIN, -1, 0, i128::MAX] {
            inspect_root(&value, |node| {
                assert!(matches!(node, WireNode::Signed128(actual) if actual == value));
            });
        }
        for value in [0, 1, u128::MAX] {
            inspect_root(&value, |node| {
                assert!(matches!(node, WireNode::Unsigned128(actual) if actual == value));
            });
        }
        inspect_root(&true, |node| {
            assert!(matches!(node, WireNode::Boolean(true)));
        });
        inspect_root(&(-0.0_f32), |node| {
            assert!(
                matches!(node, WireNode::Float32(value) if value.to_bits() == (-0.0_f32).to_bits())
            );
        });
        inspect_root(&(-0.0_f64), |node| {
            assert!(
                matches!(node, WireNode::Float64(value) if value.to_bits() == (-0.0_f64).to_bits())
            );
        });
        let text = String::from("é\n𐐀");
        inspect_root(&text, |node| {
            let WireNode::Text(WireText::Utf8(borrowed)) = node else {
                panic!("text is a borrowed UTF-8 node")
            };
            assert!(std::ptr::eq(borrowed.as_ptr(), text.as_ptr()));
            assert_eq!(borrowed, text);
        });
        inspect_root(&None::<u8>, |node| assert!(matches!(node, WireNode::Null)));
        inspect_root(&Some(255u8), |node| {
            assert!(matches!(node, WireNode::Unsigned(255)));
        });
    }
}
