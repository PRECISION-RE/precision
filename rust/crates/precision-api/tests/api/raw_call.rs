//! A call in `ProtoJSON` by path: the answer as the server wrote it, the error as the server coded it, and the
//! attribution in the headers.

use precision_api::RawCall;

use crate::support::{Harness, human};

const STATUS_PATH: &str = "/precision.project.v1.ProjectService/GetStatus";
const RENAME_PATH: &str = "/precision.annotation.v1.AnnotationService/RenameFunction";

#[tokio::test]
async fn the_answer_is_the_text_the_server_wrote() {
    let harness = Harness::new();

    let answer = RawCall::send(
        &harness.transport,
        &human("cli", "alice"),
        STATUS_PATH,
        "{}",
    )
    .await
    .unwrap();

    let parsed: serde_json::Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(parsed["versioningEnabled"], true, "{answer}");
}

#[tokio::test]
async fn a_method_the_server_does_not_have_fails_with_the_code_of_the_server() {
    let harness = Harness::new();

    let failure = RawCall::send(
        &harness.transport,
        &human("cli", "alice"),
        "/precision.project.v1.ProjectService/NoSuchMethod",
        "{}",
    )
    .await
    .unwrap_err();

    assert_eq!(failure.code(), "unimplemented", "{failure}");
}

#[tokio::test]
async fn a_request_the_server_refuses_fails_with_its_message() {
    let harness = Harness::new();

    let failure = RawCall::send(
        &harness.transport,
        &human("cli", "alice"),
        RENAME_PATH,
        "{}",
    )
    .await
    .unwrap_err();

    assert_eq!(failure.code(), "invalid_argument", "{failure}");
    assert!(failure.message().is_some(), "{failure}");
}

#[tokio::test]
async fn the_attribution_of_the_call_is_recorded_with_the_change() {
    let harness = Harness::new();
    let input = harness.load_small_image(&human("cli", "alice")).await;
    let body = format!(
        r#"{{"element":{{"input":"{input}","stage":"IMAGE_STAGE_RUNTIME_IMAGE","address":"4198400"}},"newName":"raw_named"}}"#
    );

    RawCall::send(
        &harness.transport,
        &human("console", "bob"),
        RENAME_PATH,
        &body,
    )
    .await
    .unwrap();

    let text = entity_files_text(&harness.directory.root().join("precision"));
    assert!(text.contains("\"author\":\"bob\""), "{text}");
    assert!(text.contains("\"client\":\"console\""), "{text}");
}

/// The text of every file under `directory`.
fn entity_files_text(directory: &std::path::Path) -> String {
    let mut text = String::new();
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            text.push_str(&entity_files_text(&path));
        } else {
            text.push_str(&std::fs::read_to_string(&path).unwrap());
        }
    }
    text
}

#[tokio::test]
async fn a_response_above_the_client_bound_is_refused_unread_with_its_bound_named() {
    let harness = Harness::new();
    let bounds = precision_resource_bounds::ResourceBounds::builder()
        .api_response_size_bytes(1)
        .build();

    let failure = RawCall::send_bounded(
        &harness.transport,
        &human("cli", "alice"),
        STATUS_PATH,
        "{}",
        &bounds,
    )
    .await
    .unwrap_err();

    assert!(
        matches!(
            failure,
            precision_api::CallFailure::ResponseTooLarge {
                status: http::StatusCode::OK,
                bound: precision_resource_bounds::ResourceBound::ApiResponseSize,
                limit: 1,
                received,
            } if received > 1
        ),
        "{failure}"
    );
    assert_eq!(failure.code(), "resource_exhausted");
}

#[tokio::test]
async fn a_response_of_exactly_the_client_bound_is_admitted_and_one_byte_less_is_refused() {
    let harness = Harness::new();
    let answer = RawCall::send(
        &harness.transport,
        &human("cli", "alice"),
        STATUS_PATH,
        "{}",
    )
    .await
    .unwrap();
    let length = u64::try_from(answer.len()).unwrap();
    let at_bound = precision_resource_bounds::ResourceBounds::builder()
        .api_response_size_bytes(length)
        .build();
    let below_bound = precision_resource_bounds::ResourceBounds::builder()
        .api_response_size_bytes(length - 1)
        .build();

    let admitted = RawCall::send_bounded(
        &harness.transport,
        &human("cli", "alice"),
        STATUS_PATH,
        "{}",
        &at_bound,
    )
    .await
    .unwrap();
    assert_eq!(admitted, answer);
    assert!(matches!(
        RawCall::send_bounded(
            &harness.transport,
            &human("cli", "alice"),
            STATUS_PATH,
            "{}",
            &below_bound,
        )
        .await,
        Err(precision_api::CallFailure::ResponseTooLarge {
            status: http::StatusCode::OK,
            bound: precision_resource_bounds::ResourceBound::ApiResponseSize,
            limit,
            received,
        }) if received == u128::from(length) && limit == length - 1
    ));
}
