//! A tool call is a call of the handlers: the same bytes as the other surfaces, the attribution of the call
//! recorded with the change, the failure of an operation a result the model can read.

use serde_json::{Value, json};

use crate::support::{DISASSEMBLE_LINEAR_PATH, Harness, element, human, llm, text_of};

const SECTION: &str = ".text";

#[tokio::test]
async fn the_text_of_a_result_is_the_answer_of_the_handlers_byte_for_byte() {
    let harness = Harness::new().await;
    let input = harness.load_small_image().await;
    let arguments = json!({ "input": input, "section": SECTION });

    let result = harness.call("disassemble-linear", arguments.clone()).await;
    let direct = harness.direct(DISASSEMBLE_LINEAR_PATH, &arguments).await;

    assert_eq!(result.is_error, Some(false));
    assert_eq!(text_of(&result), direct);
    let parsed: Value = serde_json::from_str(&direct).unwrap();
    assert_eq!(result.structured_content, Some(parsed));
}

#[tokio::test]
async fn a_rename_through_a_tool_is_an_attributed_claim_line_that_undo_retracts() {
    let harness = Harness::attributed_to(human("mcp", "alice")).await;
    let input = harness.load_small_image().await;

    let renamed = harness
        .call(
            "rename-function",
            json!({ "element": element(&input), "newName": "entry_main" }),
        )
        .await;

    assert_eq!(renamed.is_error, Some(false), "{renamed:?}");
    let text = harness.entity_text();
    assert!(text.contains("\"author\":\"alice\""), "{text}");
    assert!(text.contains("\"client\":\"mcp\""), "{text}");
    assert!(text.contains("\"source\":\"human_decision\""), "{text}");
    assert!(text.contains("\"name\":\"entry_main\""), "{text}");
    let sequence = renamed.structured_content.unwrap()["receipt"]["sequence"]
        .as_str()
        .unwrap()
        .to_owned();

    let undone = harness.call("undo", json!({ "sequence": sequence })).await;

    assert_eq!(undone.is_error, Some(false), "{undone:?}");
    assert!(!harness.entity_text().contains("entry_main"));
}

#[tokio::test]
async fn a_receipt_larger_than_the_transport_limit_does_not_hide_a_completed_write() {
    let harness = Harness::with_response_limit(false, 1).await;
    let input = harness.load_small_image().await;
    let renamed = harness
        .call(
            "rename-function",
            json!({ "element": element(&input), "newName": "completed_once" }),
        )
        .await;
    assert_eq!(renamed.is_error, Some(true), "{renamed:?}");
    let answer: Value = serde_json::from_str(&text_of(&renamed)).unwrap();
    assert_eq!(answer["code"], "resource_exhausted");
    assert_eq!(
        answer["remedy"],
        precision_api::constants::OVER_BUDGET_REMEDY
    );
    let text = harness.entity_text();
    assert_eq!(
        text.matches("\"name\":\"completed_once\"").count(),
        1,
        "{text}"
    );

    let unknown = "0".repeat(64);
    let refused = harness
        .call(
            "rename-function",
            json!({ "element": element(&unknown), "newName": "never_written" }),
        )
        .await;
    assert_eq!(refused.is_error, Some(true), "{refused:?}");
    let answer: Value = serde_json::from_str(&text_of(&refused)).unwrap();
    assert_eq!(answer["code"], "resource_exhausted");
    assert_eq!(
        answer["remedy"],
        precision_api::constants::CHECK_BEFORE_RETRY
    );
    assert!(!text_of(&refused).contains("operation completed"));
    assert_eq!(harness.entity_text(), text);
}

#[tokio::test]
async fn a_comment_through_a_tool_carries_the_model_and_the_decision_origin_of_the_server() {
    let harness = Harness::attributed_to(llm("agent", "bob", "model-test")).await;
    let input = harness.load_small_image().await;

    let commented = harness
        .call(
            "comment-address",
            json!({ "element": element(&input), "text": "prologue of the entry" }),
        )
        .await;

    assert_eq!(commented.is_error, Some(false), "{commented:?}");
    let text = harness.entity_text();
    assert!(text.contains("\"source\":\"llm_decision\""), "{text}");
    assert!(text.contains("\"model\":\"model-test\""), "{text}");
    assert!(text.contains("\"client\":\"agent\""), "{text}");
}

#[tokio::test]
async fn the_meta_of_a_request_replaces_the_members_of_the_attribution_it_states() {
    let harness = Harness::new().await;
    let input = harness.load_small_image().await;

    let renamed = harness
        .call_with(
            "rename-function",
            json!({ "element": element(&input), "newName": "stated_name" }),
            Some(json!({
                "precision/attribution": {
                    "author": "carol",
                    "model": "model-request",
                    "decisionOrigin": "llm"
                }
            })),
        )
        .await;

    assert_eq!(renamed.is_error, Some(false), "{renamed:?}");
    let text = harness.entity_text();
    assert!(text.contains("\"author\":\"carol\""), "{text}");
    assert!(text.contains("\"client\":\"mcp\""), "{text}");
    assert!(text.contains("\"model\":\"model-request\""), "{text}");
    assert!(text.contains("\"source\":\"llm_decision\""), "{text}");
}

#[tokio::test]
async fn an_attribution_the_request_states_badly_is_a_protocol_error() {
    let harness = Harness::new().await;
    let input = harness.load_small_image().await;
    let params = rmcp::model::CallToolRequestParams::new("rename-function").with_arguments(
        crate::support::object(json!({ "element": element(&input), "newName": "x" })),
    );
    let mut params = params;
    params.meta = Some(rmcp::model::RequestMetaObject::from(
        crate::support::object(json!({ "precision/attribution": { "decisionOrigin": "robot" } })),
    ));

    let error = harness.client.call_tool(params).await.unwrap_err();

    assert!(error.to_string().contains("decision origin"), "{error}");
}

#[tokio::test]
async fn the_failure_of_an_operation_is_a_result_the_model_can_read() {
    let harness = Harness::new().await;
    let unknown = "0".repeat(64);

    let result = harness
        .call(
            "rename-function",
            json!({ "element": element(&unknown), "newName": "x" }),
        )
        .await;

    assert_eq!(result.is_error, Some(true), "{result:?}");
    assert!(
        text_of(&result).contains("failed_precondition"),
        "{}",
        text_of(&result)
    );
}

#[tokio::test]
async fn a_request_the_contract_refuses_is_a_result_with_the_reason() {
    let harness = Harness::new().await;

    let result = harness.call("rename-function", json!({})).await;

    assert_eq!(result.is_error, Some(true), "{result:?}");
    assert!(
        text_of(&result).contains("invalid_argument"),
        "{}",
        text_of(&result)
    );
}

#[tokio::test]
async fn a_tool_that_does_not_exist_is_a_protocol_error() {
    let harness = Harness::new().await;

    let error = harness
        .client
        .call_tool(rmcp::model::CallToolRequestParams::new("no-such-tool"))
        .await
        .unwrap_err();

    assert!(error.to_string().contains("no-such-tool"), "{error}");
}

#[tokio::test]
async fn a_query_address_without_its_number_is_refused_by_the_flag_it_lacks() {
    let harness = Harness::new().await;
    let input = harness.load_small_image().await;
    let arguments = json!({ "input": input, "address": { "stage": "IMAGE_STAGE_RUNTIME_IMAGE" } });

    let result = harness.call("references-to", arguments).await;

    assert_eq!(result.is_error, Some(true), "{result:?}");
    let message = text_of(&result);
    assert!(message.contains("--address-address"), "{message}");
}
