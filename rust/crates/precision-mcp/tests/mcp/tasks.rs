//! The long operations as tasks of the MCP tasks extension, for a client that declares it.

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, CancelTaskParams, GetTaskParams,
    TaskStatus,
};
use serde_json::json;

use crate::support::{DISASSEMBLE_LINEAR_PATH, Harness, object, text_of};

const SECTION: &str = ".text";

fn disassemble(input: &str) -> CallToolRequestParams {
    CallToolRequestParams::new("disassemble-linear")
        .with_arguments(object(json!({ "input": input, "section": SECTION })))
}

#[tokio::test]
async fn a_long_operation_is_a_task_for_a_client_that_declares_the_extension() {
    let harness = Harness::with_tasks().await;
    let input = harness.load_small_image().await;

    let response = harness
        .client
        .call_tool_once(disassemble(&input))
        .await
        .unwrap();

    let CallToolResponse::Task(created) = response else {
        panic!("a task is expected, got {response:?}");
    };
    assert_eq!(created.task.status, TaskStatus::Working);
    assert!(created.task.poll_interval_ms.is_some());
    let task_id = created.task.task_id;
    let result = harness.completed_task(task_id).await;
    let result: CallToolResult = serde_json::from_value(serde_json::Value::Object(result)).unwrap();
    let direct = harness
        .direct(
            DISASSEMBLE_LINEAR_PATH,
            &json!({ "input": input, "section": SECTION }),
        )
        .await;
    assert_eq!(text_of(&result), direct);
    assert_eq!(result.is_error, Some(false));
}

#[tokio::test]
async fn a_long_operation_answers_at_once_for_a_client_that_does_not_declare_the_extension() {
    let harness = Harness::new().await;
    let input = harness.load_small_image().await;

    let response = harness
        .client
        .call_tool_once(disassemble(&input))
        .await
        .unwrap();

    assert!(
        matches!(response, CallToolResponse::Complete(_)),
        "{response:?}"
    );
}

#[tokio::test]
async fn a_short_operation_answers_at_once_even_for_a_client_that_declares_the_extension() {
    let harness = Harness::with_tasks().await;

    let response = harness
        .client
        .call_tool_once(CallToolRequestParams::new("status").with_arguments(object(json!({}))))
        .await
        .unwrap();

    assert!(
        matches!(response, CallToolResponse::Complete(_)),
        "{response:?}"
    );
}

#[tokio::test]
async fn a_task_the_server_does_not_know_is_refused_by_get_and_by_cancel() {
    let harness = Harness::with_tasks().await;

    let got = harness
        .client
        .peer()
        .get_task(GetTaskParams::new("task-unknown"))
        .await;
    let cancelled = harness
        .client
        .peer()
        .cancel_task(CancelTaskParams::new("task-unknown"))
        .await;

    assert!(got.is_err());
    assert!(cancelled.is_err());
}

#[tokio::test]
async fn a_task_that_failed_to_run_the_operation_completes_with_an_error_result() {
    let harness = Harness::with_tasks().await;

    let response = harness
        .client
        .call_tool_once(
            CallToolRequestParams::new("disassemble-linear").with_arguments(object(
                json!({ "input": "0".repeat(64), "section": SECTION }),
            )),
        )
        .await
        .unwrap();

    let CallToolResponse::Task(created) = response else {
        panic!("a task is expected, got {response:?}");
    };
    let result = harness.completed_task(created.task.task_id).await;
    assert_eq!(result["isError"], json!(true));
}
