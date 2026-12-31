//! The long operations as tasks of the MCP tasks extension, for a client that declares it.

use std::path::Path;
use std::time::Duration;

use precision_api::RawCall;
use precision_transport::LocalTransport;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, CancelTaskParams, GetTaskParams, Task,
    TaskStatus,
};
use serde_json::json;

use crate::support::{DISASSEMBLE_LINEAR_PATH, Harness, human, object, text_of};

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

/// How long a test waits for something that must happen.
const PATIENCE: Duration = Duration::from_secs(10);

/// Time given to work that nothing stopped to make its change.
const SETTLING: Duration = Duration::from_millis(500);

const GET_TASK_PATH: &str = "/precision.operation.v1.TaskService/GetTask";

/// Starts the load of `path` as a task and returns its identifier.
async fn start_load(harness: &Harness, path: &Path) -> String {
    let request = CallToolRequestParams::new("load")
        .with_arguments(object(json!({ "path": path.to_str().unwrap() })));
    let response = harness.client.call_tool_once(request).await.unwrap();
    let CallToolResponse::Task(created) = response else {
        panic!("a task is expected, got {response:?}");
    };
    created.task.task_id
}

async fn cancel(harness: &Harness, task_id: &str) {
    harness
        .client
        .peer()
        .cancel_task(CancelTaskParams::new(task_id))
        .await
        .unwrap();
}

async fn state_of(harness: &Harness, task_id: &str) -> Task {
    harness
        .client
        .peer()
        .get_task(GetTaskParams::new(task_id))
        .await
        .unwrap()
        .task
        .task
}

async fn ended(harness: &Harness, task_id: &str) -> Task {
    tokio::time::timeout(PATIENCE, async {
        loop {
            let task = state_of(harness, task_id).await;
            if task.status.is_terminal() {
                return task;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the task must end")
}

/// Waits, a bounded time, until the daemon holds the cancellation of the call of the task.
async fn cancellation_reached_the_daemon(harness: &Harness, task_id: &str) {
    let transport = LocalTransport::in_process(harness.api.service());
    let body = json!({ "taskId": task_id }).to_string();
    let who = human("cli", "alice");
    for _ in 0..300 {
        let answer = RawCall::send(&transport, &who, GET_TASK_PATH, &body).await;
        if answer.is_ok_and(|answer| answer.contains("cancellation requested")) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_load_works_until_it_stops_and_adds_nothing() {
    let (harness, gate) = Harness::with_gated_loader().await;
    let (path, identity) = harness.directory.write_small_image("cancelled.exe");
    let task_id = start_load(&harness, &path).await;
    gate.arrived.recv_timeout(PATIENCE).unwrap();

    cancel(&harness, &task_id).await;
    cancel(&harness, &task_id).await;
    let while_working = state_of(&harness, &task_id).await;
    cancellation_reached_the_daemon(&harness, &task_id).await;
    gate.release.send(()).unwrap();
    gate.left.recv_timeout(PATIENCE).unwrap();
    let task = ended(&harness, &task_id).await;
    tokio::time::sleep(SETTLING).await;

    assert!(
        !harness.entity_text().contains(&identity.to_string()),
        "the task answered {:?}, and the project holds its input",
        task.status
    );
    assert_eq!(task.status, TaskStatus::Cancelled, "{task:?}");
    assert_eq!(while_working.status, TaskStatus::Working);
    let message = while_working.status_message.unwrap();
    assert!(message.contains("cancellation requested"), "{message}");
    cancel(&harness, &task_id).await;
    assert_eq!(
        state_of(&harness, &task_id).await.status,
        TaskStatus::Cancelled
    );
}

#[tokio::test]
async fn a_cancellation_after_the_end_leaves_the_task_completed_with_its_result() {
    let harness = Harness::with_tasks().await;
    let (path, identity) = harness.directory.write_small_image("loaded.exe");
    let task_id = start_load(&harness, &path).await;
    let result = harness.completed_task(task_id.clone()).await;

    cancel(&harness, &task_id).await;

    let task = state_of(&harness, &task_id).await;
    assert_eq!(task.status, TaskStatus::Completed, "{task:?}");
    assert_eq!(result["isError"], json!(false));
    assert!(harness.entity_text().contains(&identity.to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_closes_while_a_load_works_stops_it_before_it_adds_anything() {
    let (harness, gate) = Harness::with_gated_loader().await;
    let (path, identity) = harness.directory.write_small_image("closed.exe");
    start_load(&harness, &path).await;
    gate.arrived.recv_timeout(PATIENCE).unwrap();
    let release = gate.release;
    // The load goes on only once the closing session had the time to ask for its cancellation.
    let opening = std::thread::spawn(move || {
        std::thread::sleep(SETTLING);
        release.send(()).ok();
    });
    let Harness {
        directory,
        api,
        client,
        server,
    } = harness;

    client.cancel().await.unwrap();
    server.await.unwrap();

    let ended_before_the_server = gate.left.try_recv().is_ok();
    opening.join().unwrap();
    tokio::time::sleep(SETTLING).await;
    assert!(
        !api.operations()
            .status()
            .unwrap()
            .inputs()
            .contains(&identity),
        "the project holds the input of a session that was closed"
    );
    assert!(
        ended_before_the_server,
        "the server ended while its task still worked"
    );
    drop(directory);
}
