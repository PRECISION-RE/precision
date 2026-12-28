//! Typed construction of an input identity from its hexadecimal digest spelling.

#![forbid(unsafe_code)]

#[path = "support/text_root.rs"]
mod text_root;
use text_root::TextRoot;
#[path = "support/scratch_account.rs"]
mod scratch_account;
use scratch_account::Account;

use precision_binary_model::InputIdentity;
use precision_wire_model::{Buffered, SourceContext, construct_model_value};
use std::ops::ControlFlow;

#[test]
fn a_complete_digest_spelling_constructs_its_input_identity() {
    let digest = TextRoot("0".repeat(64));
    let account = Account::default();
    assert!(matches!(
        construct_model_value::<InputIdentity, _>(&SourceContext::charged(&account), &digest),
        Ok(ControlFlow::Continue(_))
    ));
    assert_eq!(account.retained(), 0);
}

#[test]
fn a_digest_spelling_of_the_wrong_length_is_refused() {
    let short = TextRoot("0".repeat(63));
    let account = Account::default();
    assert!(matches!(
        construct_model_value::<InputIdentity, _>(&SourceContext::charged(&account), &short),
        Err(precision_wire_model::ModelProjectionError::Domain {
            source: precision_binary_model::InputIdentitySourceError::Parse(_),
        })
    ));
    assert_eq!(account.retained(), 0);
}

#[test]
fn a_buffered_digest_spelling_constructs_its_input_identity_through_the_wrapper() {
    let digest = TextRoot("0".repeat(64));
    let account = Account::default();
    assert!(matches!(
        construct_model_value::<Buffered<InputIdentity>, _>(
            &SourceContext::charged(&account),
            &digest
        ),
        Ok(ControlFlow::Continue(_))
    ));
    assert_eq!(account.retained(), 0);
}
