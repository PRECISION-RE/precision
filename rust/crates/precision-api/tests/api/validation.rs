//! A request is validated at the entry of the handler with the rules the contract declares, and a change names its
//! author in the headers.

use connectrpc::ErrorCode;
use precision_contract::precision::analysis::v1::{
    DisassembleLinearRequest, InputRequest, LoadInputRequest,
};
use precision_contract::precision::annotation::v1::RenameFunctionRequest;

use crate::support::{Harness, code_of, code_reference, human};

#[tokio::test]
async fn an_identity_that_is_not_lowercase_hexadecimal_is_refused_by_the_rule_of_the_contract() {
    let harness = Harness::new();

    for identity in ["", "abc", &"G".repeat(64), &"A".repeat(64), &"0".repeat(65)] {
        let result = harness
            .analysis(&human("cli", "alice"))
            .list_sections(InputRequest {
                input: identity.to_owned(),
                ..InputRequest::default()
            })
            .await;

        assert_eq!(code_of(result), ErrorCode::InvalidArgument, "{identity:?}");
    }
}

#[tokio::test]
async fn the_message_names_the_field_that_breaks_the_rule() {
    let harness = Harness::new();

    let error = harness
        .analysis(&human("cli", "alice"))
        .list_sections(InputRequest {
            input: "abc".to_owned(),
            ..InputRequest::default()
        })
        .await
        .err()
        .unwrap();

    assert!(
        error
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("input"),
        "{error:?}"
    );
}

#[tokio::test]
async fn an_empty_path_and_a_path_above_the_bound_are_refused() {
    let harness = Harness::new();
    let client = harness.analysis(&human("cli", "alice"));

    let empty = client.load_input(LoadInputRequest::default()).await;
    let long = client
        .load_input(LoadInputRequest {
            path: "x".repeat(4097),
            ..LoadInputRequest::default()
        })
        .await;

    assert_eq!(code_of(empty), ErrorCode::InvalidArgument);
    assert_eq!(code_of(long), ErrorCode::InvalidArgument);
}

#[tokio::test]
async fn an_empty_section_name_and_one_above_the_bound_are_refused() {
    let harness = Harness::new();
    let client = harness.analysis(&human("cli", "alice"));
    let input = "0".repeat(64);

    for section in [String::new(), "s".repeat(65)] {
        let result = client
            .disassemble_linear(DisassembleLinearRequest {
                input: input.clone(),
                section,
                ..DisassembleLinearRequest::default()
            })
            .await;

        assert_eq!(code_of(result), ErrorCode::InvalidArgument);
    }
}

#[tokio::test]
async fn an_empty_name_and_a_name_above_the_bound_are_refused_before_anything_is_recorded() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let client = harness.annotation(&who);
    let before = harness
        .api
        .operations()
        .status()
        .unwrap()
        .journal_sequence();

    for new_name in [String::new(), "n".repeat(4097)] {
        let result = client
            .rename_function(RenameFunctionRequest {
                element: code_reference(&input).into(),
                new_name,
                ..RenameFunctionRequest::default()
            })
            .await;

        assert_eq!(code_of(result), ErrorCode::InvalidArgument);
    }
    assert_eq!(
        harness
            .api
            .operations()
            .status()
            .unwrap()
            .journal_sequence(),
        before
    );
}

#[tokio::test]
async fn a_change_without_a_client_or_an_author_in_the_headers_is_refused() {
    let harness = Harness::new();
    let input = harness.load_small_image(&human("cli", "alice")).await;
    let anonymous = precision_contract::precision::annotation::v1::AnnotationServiceClient::new(
        harness.transport.clone(),
        Harness::anonymous_config(),
    );

    let error = anonymous
        .rename_function(RenameFunctionRequest {
            element: code_reference(&input).into(),
            new_name: "name".to_owned(),
            ..RenameFunctionRequest::default()
        })
        .await
        .err()
        .unwrap();

    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(
        error
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("precision-client"),
        "{error:?}"
    );
}

#[tokio::test]
async fn an_element_without_a_stage_is_refused() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let mut element = code_reference(&input);
    element.stage =
        precision_contract::precision::location::v1::ImageStage::IMAGE_STAGE_UNSPECIFIED.into();

    let result = harness
        .annotation(&who)
        .rename_function(RenameFunctionRequest {
            element: element.into(),
            new_name: "name".to_owned(),
            ..RenameFunctionRequest::default()
        })
        .await;

    assert_eq!(code_of(result), ErrorCode::InvalidArgument);
}
