//! Virtual address source validation: canonical decimal spelling only, one projected value.

use std::ops::ControlFlow;

use precision_binary_model::VirtualAddress;
use precision_wire_model::{Projection, SourceModel, SourceNode, WireText, WireValue, project};
#[path = "support/scratch_account.rs"]
mod scratch_account;
use scratch_account::Account;

#[test]
fn canonical_decimal_text_projects_one_virtual_address() {
    let account = Account::default();
    let mut delivered = None;
    let outcome = <VirtualAddress as SourceModel>::with_source(
        &precision_wire_model::ModelOperation::raw(
            &::precision_wire_model::SourceContext::charged(&account),
        ),
        SourceNode::Text(WireText::Utf8("4194304")),
        &mut |view: &dyn WireValue| {
            let mut count = 0;
            let completed = project(view, &mut |_| {
                count += 1;
                ControlFlow::Continue(())
            });
            delivered = Some((completed.unwrap(), count));
            ControlFlow::Continue(())
        },
    )
    .unwrap();
    assert_eq!(outcome, Projection::Completed);
    assert_eq!(delivered, Some((Projection::Completed, 1)));
    assert_eq!(account.retained(), 0);
}

#[test]
fn a_leading_zero_spelling_is_refused_before_any_consumer_sees_it() {
    let account = Account::default();
    let mut consumed = false;
    let outcome = <VirtualAddress as SourceModel>::with_source(
        &precision_wire_model::ModelOperation::raw(
            &::precision_wire_model::SourceContext::charged(&account),
        ),
        SourceNode::Text(WireText::Utf8("04194304")),
        &mut |_| {
            consumed = true;
            ControlFlow::Continue(())
        },
    );
    assert!(matches!(
        outcome,
        Err(precision_decimal_integer::DecimalSourceError::NotCanonical { decoded_bytes: 8 })
    ));
    assert!(!consumed, "a refused spelling reaches no consumer");
    assert_eq!(account.retained(), 0);
}

#[test]
fn a_non_text_source_is_a_shape_refusal() {
    let account = Account::default();
    let outcome = <VirtualAddress as SourceModel>::with_source(
        &precision_wire_model::ModelOperation::raw(
            &::precision_wire_model::SourceContext::charged(&account),
        ),
        SourceNode::Boolean(true),
        &mut |_| ControlFlow::Continue(()),
    );
    assert!(matches!(
        outcome,
        Err(precision_decimal_integer::DecimalSourceError::Shape(_))
    ));
    assert_eq!(account.retained(), 0);
}
