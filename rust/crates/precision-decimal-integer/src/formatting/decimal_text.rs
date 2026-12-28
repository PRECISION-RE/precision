use std::{fmt::Debug, ops::ControlFlow};

use precision_wire_model::{CharacterVisitor, WireCharacters, WireNode, WireText, WireValue};

use super::with_decimal_text;

/// Primitive integer projected as canonical decimal characters.
#[derive(Debug, Clone, Copy)]
pub struct DecimalText<T>(T);

impl<T: itoa::Integer + Copy> DecimalText<T> {
    /// Fixed scalar value for repeatable decimal traversal.
    #[must_use]
    pub const fn new(value: T) -> Self {
        Self(value)
    }
}

impl<T: itoa::Integer + Copy + Debug> WireValue for DecimalText<T> {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        visitor(WireNode::Text(WireText::Characters(self)))
    }
}

impl<T: itoa::Integer + Copy + Debug> WireCharacters for DecimalText<T> {
    fn utf8_len(&self) -> usize {
        with_decimal_text(self.0, str::len)
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        with_decimal_text(self.0, |text| text.visit_characters(visitor))
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::{Debug, Display};

    use super::{ControlFlow, DecimalText, WireCharacters, WireNode, WireText};
    use precision_wire_model::project;

    fn assert_decimal<T: itoa::Integer + Copy + Debug + Display>(value: T) {
        let view = DecimalText::new(value);
        let expected = value.to_string();
        let projected = project(&view, &mut |node| {
            let WireNode::Text(WireText::Characters(characters)) = node else {
                panic!("decimal value is a character node")
            };
            assert!(std::ptr::addr_eq(characters, &raw const view));
            assert_eq!(view.utf8_len(), expected.len());
            for _ in 0..2 {
                let mut text = String::new();
                assert_eq!(
                    characters.visit_characters(&mut |character| {
                        text.push(character);
                        ControlFlow::Continue(())
                    }),
                    ControlFlow::Continue(())
                );
                assert_eq!(text, expected);
            }
            let mut visits = 0;
            assert_eq!(
                characters.visit_characters(&mut |_| {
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

    #[test]
    fn primitive_decimal_views_preserve_signedness_width_and_exact_text() {
        for value in [
            i128::MIN,
            i128::from(i64::MIN),
            -1,
            0,
            1,
            i128::from(i64::MAX),
            i128::MAX,
        ] {
            assert_decimal(value);
        }
        for value in [0, 1, 9_007_199_254_740_992, u128::from(u64::MAX), u128::MAX] {
            assert_decimal(value);
        }
        assert_decimal(i8::MIN);
        assert_decimal(u8::MAX);
        assert_decimal(i16::MIN);
        assert_decimal(u16::MAX);
        assert_decimal(i32::MIN);
        assert_decimal(u32::MAX);
        assert_decimal(isize::MIN);
        assert_decimal(usize::MAX);
    }
}
