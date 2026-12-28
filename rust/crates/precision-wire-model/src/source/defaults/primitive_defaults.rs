use super::super::SourceModel;
use super::SourceDefault;
use crate::WireValue;

static EMPTY_TEXT: String = String::new();

impl SourceDefault for bool {
    fn default_value() -> &'static dyn WireValue {
        &false
    }
}

macro_rules! integer_defaults {
    ($($integer:ty),+ $(,)?) => {
        $(impl SourceDefault for $integer {
            fn default_value() -> &'static dyn WireValue {
                const DEFAULT: $integer = 0;
                &DEFAULT
            }
        })+
    };
}
integer_defaults!(u8, u16, u32, u64, u128, i8, i16, i32, i64, i128);

impl SourceDefault for String {
    fn default_value() -> &'static dyn WireValue {
        &EMPTY_TEXT
    }
}
impl<T: SourceModel> SourceDefault for Option<T> {
    fn default_value() -> &'static dyn WireValue {
        &None::<u8>
    }
}
impl<T: SourceModel> SourceDefault for Vec<T> {
    fn default_value() -> &'static dyn WireValue {
        &[] as &[u8; 0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Projection, WireNode, project};
    use std::ops::ControlFlow;

    macro_rules! check_integer_defaults {
        ($kind:ident; $($integer:ty),+ $(,)?) => {
            $(assert_eq!(project(<$integer as SourceDefault>::default_value(), &mut |node| {
                assert!(matches!(node, WireNode::$kind(0)));
                ControlFlow::Continue(())
            }), Ok(Projection::Completed));)+
        };
    }

    #[test]
    fn scalar_defaults_preserve_original_width_kind_and_spelling() {
        check_integer_defaults!(Unsigned; u8, u16, u32, u64);
        check_integer_defaults!(Signed; i8, i16, i32, i64);
        check_integer_defaults!(Unsigned128; u128);
        check_integer_defaults!(Signed128; i128);
        assert_eq!(
            project(bool::default_value(), &mut |node| {
                assert!(matches!(node, WireNode::Boolean(false)));
                ControlFlow::Continue(())
            }),
            Ok(Projection::Completed)
        );
        assert_eq!(
            project(String::default_value(), &mut |node| {
                let WireNode::Text(text) = node else {
                    panic!("String default is text")
                };
                assert_eq!(text.try_equals("").unwrap(), ControlFlow::Continue(true));
                ControlFlow::Continue(())
            }),
            Ok(Projection::Completed)
        );
    }

    #[test]
    fn container_defaults_have_no_retained_element_or_value() {
        assert_eq!(
            project(Option::<String>::default_value(), &mut |node| {
                assert!(matches!(node, WireNode::Null));
                ControlFlow::Continue(())
            }),
            Ok(Projection::Completed)
        );
        assert_eq!(
            project(Vec::<String>::default_value(), &mut |node| {
                let WireNode::Sequence(sequence) = node else {
                    panic!("Vec default is a sequence")
                };
                assert_eq!(
                    sequence.visit_elements(&mut |_| panic!("default Vec has no element")),
                    ControlFlow::Continue(())
                );
                ControlFlow::Continue(())
            }),
            Ok(Projection::Completed)
        );
    }
}
