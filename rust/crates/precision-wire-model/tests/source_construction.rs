//! Typed construction of a bounded value through the direct entrance its model declares.

#![forbid(unsafe_code)]
#![cfg(test)]

use std::ops::ControlFlow;

use precision_wire_model::{
    Buffered, BufferedSourceError, ModelProjectionError, SourceConstruction, SourceContext,
    SourceNode, SourceValue, SourceVisitor, construct_model_value,
};

/// A format root holding one number spelling, as a direct entrance delivers it.
#[derive(Debug)]
struct NumberRoot(&'static str);

impl SourceValue for NumberRoot {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        visitor(SourceNode::Number(self.0))
    }

    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(visitor(SourceNode::Number(self.0)))
    }
}

#[test]
fn a_number_root_constructs_its_integer_through_the_direct_entrance() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    assert_eq!(
        construct_model_value::<u8, _>(&SourceContext::charged(&account), &NumberRoot("7")).ok(),
        Some(ControlFlow::Continue(7))
    );
}

#[test]
fn a_spelling_beyond_the_integer_range_is_a_domain_refusal() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let refusal =
        construct_model_value::<u8, _>(&SourceContext::charged(&account), &NumberRoot("300")).err();
    assert!(
        matches!(refusal, Some(ModelProjectionError::Domain { .. })),
        "a spelling beyond the range is refused by the integer model, got {refusal:?}"
    );
}

#[test]
fn a_negative_zero_is_refused_for_an_unsigned_integer() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let refusal =
        construct_model_value::<u64, _>(&SourceContext::charged(&account), &NumberRoot("-0")).err();
    assert!(
        matches!(refusal, Some(ModelProjectionError::Domain { .. })),
        "the ordinary integer model refuses a negative zero, got {refusal:?}"
    );
}

/// A format root holding the null node, as an absent optional value is delivered.
#[derive(Debug)]
struct NullRoot;

impl SourceValue for NullRoot {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        visitor(SourceNode::Null)
    }
}

#[test]
fn a_null_node_constructs_the_absent_optional_value() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    assert_eq!(
        construct_model_value::<Option<u8>, _>(&SourceContext::charged(&account), &NullRoot).ok(),
        Some(ControlFlow::Continue(None))
    );
}

#[test]
fn a_present_node_constructs_the_optional_value_it_holds() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    assert_eq!(
        construct_model_value::<Option<u8>, _>(&SourceContext::charged(&account), &NumberRoot("7"))
            .ok(),
        Some(ControlFlow::Continue(Some(7)))
    );
}

#[test]
fn a_missing_optional_field_is_the_absent_value() {
    assert_eq!(
        <Option<u8> as SourceConstruction>::construct_missing(),
        Some(None)
    );
}

#[test]
fn a_buffered_integer_constructs_through_the_wrapper() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let outcome = construct_model_value::<Buffered<u8>, _>(
        &SourceContext::charged(&account),
        &NumberRoot("7"),
    );
    assert!(
        matches!(outcome, Ok(ControlFlow::Continue(7))),
        "{outcome:?}, refusal {:?}",
        account.refusal()
    );
}
