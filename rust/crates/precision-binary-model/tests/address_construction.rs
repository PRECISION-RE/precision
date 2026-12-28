//! Typed construction of addresses from their decimal text through the direct entrance.

#![forbid(unsafe_code)]

#[path = "support/text_root.rs"]
mod text_root;
use text_root::TextRoot;
#[path = "support/scratch_account.rs"]
mod scratch_account;
use scratch_account::Account;

use precision_binary_model::{AddressRange, FileOffset, VirtualAddress};
use precision_wire_model::{
    Buffered, SourceConstruction, SourceContext, SourceNode, construct_model_value,
};
use std::ops::ControlFlow;

fn text(spelling: &str) -> TextRoot {
    TextRoot(spelling.to_owned())
}

#[test]
fn a_decimal_text_constructs_its_virtual_address() {
    let account = Account::default();
    let address = construct_model_value::<VirtualAddress, _>(
        &SourceContext::charged(&account),
        &text("4096"),
    )
    .ok()
    .map(|flow| flow.map_continue(VirtualAddress::get));
    assert_eq!(address, Some(ControlFlow::Continue(4096)));
    assert_eq!(account.retained(), 0);
}

#[test]
fn a_decimal_text_constructs_its_file_offset() {
    let account = Account::default();
    let offset =
        construct_model_value::<FileOffset, _>(&SourceContext::charged(&account), &text("512"))
            .ok()
            .map(|flow| flow.map_continue(FileOffset::get));
    assert_eq!(offset, Some(ControlFlow::Continue(512)));
    assert_eq!(account.retained(), 0);
}

#[test]
fn a_hexadecimal_spelling_is_refused_by_the_decimal_model() {
    let account = Account::default();
    assert!(matches!(
        construct_model_value::<VirtualAddress, _>(
            &SourceContext::charged(&account),
            &text("0x10")
        ),
        Err(precision_wire_model::ModelProjectionError::Domain {
            source: precision_decimal_integer::DecimalSourceError::Integer { .. },
        })
    ));
    assert!(matches!(
        construct_model_value::<FileOffset, _>(&SourceContext::charged(&account), &text("0x10")),
        Err(precision_wire_model::ModelProjectionError::Domain {
            source: precision_decimal_integer::DecimalSourceError::Integer { .. },
        })
    ));
    assert_eq!(account.retained(), 0);
}

#[test]
fn a_buffered_decimal_text_constructs_its_addresses_through_the_wrapper() {
    let account = Account::default();
    let address = construct_model_value::<Buffered<VirtualAddress>, _>(
        &SourceContext::charged(&account),
        &text("4096"),
    )
    .ok()
    .map(|flow| flow.map_continue(VirtualAddress::get));
    assert_eq!(address, Some(ControlFlow::Continue(4096)));
    let offset = construct_model_value::<Buffered<FileOffset>, _>(
        &SourceContext::charged(&account),
        &text("512"),
    )
    .ok()
    .map(|flow| flow.map_continue(FileOffset::get));
    assert_eq!(offset, Some(ControlFlow::Continue(512)));
    assert_eq!(account.retained(), 0);
}

#[test]
fn prior_typed_stop_precedes_address_range_shape_validation() {
    let context = SourceContext::refusing();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            AddressRange::<VirtualAddress>::construct_direct(
                &precision_wire_model::ModelOperation::raw(&context),
                SourceNode::Null
            ),
            Ok(ControlFlow::Break(()))
        ));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}
