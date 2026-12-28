use crate::DecimalText;
use precision_wire_model::{SourceDefault, WireValue};

macro_rules! decimal_defaults {
    ($($integer:ty),+ $(,)?) => {
        $(impl SourceDefault for DecimalText<$integer> {
            fn default_value() -> &'static dyn WireValue {
                const DEFAULT: DecimalText<$integer> = DecimalText::new(0);
                &DEFAULT
            }
        })+
    };
}
decimal_defaults!(u8, u16, u32, u64, u128, i8, i16, i32, i64, i128);

#[cfg(test)]
mod tests {
    use super::*;
    use precision_wire_model::{Projection, WireNode, project};
    use std::fmt::{Debug, Display};
    use std::ops::ControlFlow;

    fn assert_default<T: itoa::Integer + Copy + Debug + Display + Default>()
    where
        DecimalText<T>: SourceDefault,
    {
        let expected = T::default().to_string();
        assert_eq!(
            project(DecimalText::<T>::default_value(), &mut |node| {
                let WireNode::Text(text) = node else {
                    panic!("decimal default is text")
                };
                assert_eq!(
                    text.try_equals(&expected).unwrap(),
                    std::ops::ControlFlow::Continue(true)
                );
                ControlFlow::Continue(())
            }),
            Ok(Projection::Completed)
        );
    }

    #[test]
    fn primitive_decimal_defaults_match_actual_owned_defaults() {
        assert_default::<u8>();
        assert_default::<u16>();
        assert_default::<u32>();
        assert_default::<u64>();
        assert_default::<u128>();
        assert_default::<i8>();
        assert_default::<i16>();
        assert_default::<i32>();
        assert_default::<i64>();
        assert_default::<i128>();
    }
}
