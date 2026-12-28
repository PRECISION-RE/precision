use crate::support::{Harness, object, text_of};
use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult};
use serde_json::json;

#[tokio::test]
async fn response_budget_reaches_both_ordinary_and_task_dispatch() {
    for tasks in [false, true] {
        let harness = Harness::with_response_limit(tasks, 1).await;
        for (arguments, zero) in [
            (json!({}), false),
            (json!({"maxResponseBytes":null}), false),
            (json!({"max_response_bytes":"200", "futureField":1}), false),
            (json!({"maxResponseBytes":"1"}), false),
            (json!({"maxResponseBytes":"0"}), true),
            (json!({"max_response_bytes":0}), true),
        ] {
            let response = harness
                .client
                .call_tool_once(
                    CallToolRequestParams::new("recompute-selected-analysis")
                        .with_arguments(object(arguments)),
                )
                .await
                .unwrap();
            let result = match response {
                CallToolResponse::Complete(result) => {
                    assert!(!tasks);
                    result
                }
                CallToolResponse::Task(created) => {
                    assert!(tasks);
                    serde_json::from_value::<CallToolResult>(serde_json::Value::Object(
                        harness.completed_task(created.task.task_id).await,
                    ))
                    .unwrap()
                }
                other => {
                    panic!("the original tool must complete or create its declared task: {other:?}")
                }
            };
            assert_eq!(result.is_error, Some(true));
            let expected = if zero {
                // Structured refusals state the code once, outside the marked message.
                json!({
                    "code": "resource_exhausted",
                    "message": { "mixedText": "the response-byte offer for api-response-size is zero" }
                })
            } else {
                // The refusal body did not fit. The client cannot tell whether a write happened.
                json!({
                    "code": "unavailable",
                    "remedy": precision_api::constants::CHECK_BEFORE_RETRY
                })
            };
            let refused: serde_json::Value = serde_json::from_str(&text_of(&result)).unwrap();
            assert_eq!(refused, expected);
        }
    }
}
