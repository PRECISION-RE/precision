//! Typed construction of a decimal integer from its decimal text through the direct entrance.

#![forbid(unsafe_code)]

use std::ops::ControlFlow;

use precision_decimal_integer::{DecimalSourceError, DecimalText};
use precision_wire_model::{
    ModelProjectionError, SourceNode, SourceValue, SourceVisitor, WireText, construct_model_value,
};

#[path = "support/source_account.rs"]
mod source_account;

use source_account::SourceAccount;

/// A format root holding one text spelling, as a direct entrance delivers it.
#[derive(Debug)]
struct TextRoot(String);

impl SourceValue for TextRoot {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        visitor(SourceNode::Text(WireText::Utf8(&self.0)))
    }
}

#[test]
fn a_decimal_text_constructs_its_integer_value() {
    let account = SourceAccount::default();
    let value = construct_model_value::<DecimalText<u64>, _>(
        &::precision_wire_model::SourceContext::charged(&account),
        &TextRoot("4096".to_owned()),
    )
    .ok();
    assert_eq!(value, Some(ControlFlow::Continue(4096)));
    assert_eq!(account.retained(), 0);
}

#[test]
fn a_hexadecimal_spelling_is_refused_by_the_decimal_model() {
    let account = SourceAccount::default();
    assert!(matches!(
        construct_model_value::<DecimalText<u64>, _>(
            &::precision_wire_model::SourceContext::charged(&account),
            &TextRoot("0x10".to_owned())
        ),
        Err(ModelProjectionError::Domain {
            source: DecimalSourceError::Integer { .. }
        })
    ));
    assert_eq!(account.retained(), 0);
}
